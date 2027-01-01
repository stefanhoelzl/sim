//! The harness of the benchmark tests, generic over the test machine: the ELFs of `SIM_BENCH`, a run through the
//! benchmark's triggers to its end with its stored cycles, and its output. The pattern (`pattern.rs`) and the tests of
//! a mechanism run it on the bench machine, `u585p.rs` on a chip of its own.

use std::path::PathBuf;

use sim::memory::Width;
use sim::time::Instant;

use sim_arch_armv8m::{Armv8m, Stop as Reason};
use sim_engine::Translator;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::{SRAM, TestMachine, machine_on};
use sim_model_cortex_m::CortexM;

/// The picoseconds of a cycle at 160 MHz, the test machines' clock: 10^12 / (160 * 10^6) = 6 250, exact.
pub(crate) const PS_PER_CYCLE: u64 = 6_250;

/// `BKPT #imm8` [DDI0553 rB.z §C2.4.25 p.579]: 0xBE00 | imm8.
const BKPT: u32 = 0xBE00;

/// The directory of the benchmark ELFs, `SIM_BENCH`.
pub(crate) fn elf_dir() -> PathBuf {
    std::env::var_os("SIM_BENCH")
        .map(PathBuf::from)
        .expect("SIM_BENCH is unset: the benchmark tests run in the gate (gate.yml), which builds their ELFs")
}

/// Runs to the next stop within `end`, which must be a halt at `BKPT #imm`; returns its cycle count.
pub(crate) fn halt_at<M: TestMachine>(
    core: &mut CortexM<M>,
    end: Instant,
    imm: u32,
    name: &str,
) -> u64 {
    core.run_until(end);
    let stop = core
        .stop()
        .unwrap_or_else(|| panic!("{name}: no stop within {end:?}, waiting for BKPT #{imm}"));
    let pc = core.state().pc;
    assert_eq!(
        stop.reason,
        Reason::Halted,
        "{name}: stopped at {pc:#010x}, waiting for BKPT #{imm}"
    );
    let insn = core
        .bus()
        .fetch(pc, Width::W16)
        .expect("a halfword at the halt's pc");
    assert_eq!(
        insn,
        BKPT | imm,
        "{name}: halted at {pc:#010x}, waiting for BKPT #{imm}"
    );
    core.cycles().get()
}

/// The output buffer `bench_out` of the image's symbols `base` and `len_at`, read from the SRAM's bytes of the
/// machine `M`: no access, no time.
pub(crate) fn output<M: TestMachine>(core: &CortexM<M>, base: u32, len_at: u32) -> String {
    let sram = core.bus().view(SRAM).expect("SRAM has a view");
    let at = |addr: u32| (addr - SRAM) as usize;
    let len = u32::from_le_bytes(
        sram[at(len_at)..at(len_at) + 4]
            .try_into()
            .expect("the length is 4 bytes"),
    );
    let bytes = sram[at(base)..at(base) + len as usize].to_vec();
    String::from_utf8(bytes).expect("the output is UTF-8")
}

/// Runs the benchmark `name` on the bench machine and `translator` to its end within twice its stored cycles at the
/// end, through its two triggers, and returns its output; checks `r0` = 1 and the cycles at each trigger and at the end
/// against `stored`. With the fast path off (`sim_engine::__private::without_fast_path`), the milestone's oracle runs
/// (specs/architecture/access-site.md, "Guarantees").
pub(crate) fn run_on(
    name: &str,
    stored: [u64; 3],
    translator: std::io::Result<Translator<Armv8m, BenchMachine>>,
) -> String {
    let elf =
        std::fs::read(elf_dir().join(format!("{name}.elf"))).expect("the benchmark ELF exists");
    let (mut core, image) =
        machine_on::<BenchMachine>(&elf, translator).expect("the benchmark ELF builds a machine");
    let end = Instant::from_ps(2 * stored[2] * PS_PER_CYCLE);
    let start = halt_at(&mut core, end, 1, name);
    core.resume(core.state().pc + 2)
        .expect("the core resumes past BKPT #1");
    let stop = halt_at(&mut core, end, 2, name);
    crate::events::check_dma(name, core.bus().state(), stop);
    core.resume(core.state().pc + 2)
        .expect("the core resumes past BKPT #2");
    let last = halt_at(&mut core, end, 0, name);
    let base = image
        .symbol("bench_out")
        .expect("the image has the symbol bench_out");
    let out = output::<BenchMachine>(
        &core,
        base,
        image
            .symbol("bench_out_len")
            .expect("the image has the symbol bench_out_len"),
    );
    assert_eq!(
        core.state().r[0],
        1,
        "{name}: r0, its verdict; its output:\n{out}"
    );
    assert_eq!(
        [start, stop, last],
        stored,
        "{name}: the cycles at the triggers and the end, and the stored ones"
    );
    crate::events::check(name, core.bus().state().events());
    out
}
