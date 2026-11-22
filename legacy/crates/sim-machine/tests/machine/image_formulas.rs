//! The counter formulas of the register image (mmio.md "Register image"): after a routed word read of a register
//! whose `&self` read method returns an anchored counter and whose memo is green and settled, the image computes each
//! read from the counter's formula record at the access's instant, without a model call, at a constant address
//! inline and at a run-time address in the slow path's handler, until a cell the memo read or the place's walk read
//! changes: a load of the count, an update event, a prescaler taken at the wrap, the counter's enable, its kernel
//! clock, the Watch. A walk that read an attribute and formulas turned off make none, and a
//! debugger's step reaches the model. A counter read method of a field narrower than the word is a formula too, its
//! count in the field beside the register's other bits. Every read gives what the model gives with formulas off.

use std::cell::Cell;

use sim_machine::{EngineConfig, ImageKind, Interest, Machine, Memory, Recorder, Tap};
use sim_profile::Counter;

use crate::counts::FLASH;
use crate::desc::TestBoard;
use crate::image_kinds::{Asm, SRAM, modes, run, word};
use crate::image_views::{flips_and_mmio, times};
use crate::models::clock_gate::ClockGate;
use crate::models::copier::Copier;
use crate::models::secure::Secure;
use crate::models::{Access, DEBUG, DHCSR, FP_COMP0, FP_CTRL, Script, Scripted};
use counted::Counted;

/// The [`Counted`] model's window and its kernel-clock gate.
const COUNTED: u32 = 0x4000_3000;
const KERNEL_GATE: u32 = 0x4000_0C00;
/// The window of a [`Counted`] model behind a [`Secure`] front.
const SECURE: u32 = 0x4000_5000;

/// The registers' offsets.
const CNT: u16 = 0x0;
const CR1: u16 = 0x4;
const PSC: u16 = 0x8;
const EGR: u16 = 0xC;
const ATTRS: u16 = 0x10;

thread_local! {
    /// The calls of `CNT`'s read method of every [`Counted`] model on this thread since the last [`machine`].
    static CALLS: Cell<u32> = const { Cell::new(0) };
}

/// The registers of [`Counted`]: `CNT` (0x0) reads the counter and loads it, `CR1` (0x4) bit 0 enables it (set at
/// reset), `PSC` (0x8) is the prescaler's preload value, taken at the wrap or at an update event, a write of 1 to
/// `EGR` (0xC); `ATTRS` (0x10) reads the counter after the access's privilege, so its memo is direct.
macro_rules! count_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 rw; }
            CR1 @ 0x4 reset 0x1 { CEN @ 0 rw; }
            PSC @ 0x8 reset 0x0 { PSC @ 0:16 rw; }
            EGR @ 0xC reset 0x0 { UG @ 0 rw; }
            ATTRS @ 0x10 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A TIM-shaped counter: its kernel clock gated by `CEN` and divided by the active prescaler + 1, wrapping after 99;
/// `CNT`'s read method counts its calls in [`CALLS`].
#[sim_regs_macro::model(regs = count_regs)]
pub mod counted {
    use sim_periph::time::{Anchored, Clock, ClockEnable, Counter};
    use sim_periph::{FieldWrite, Polled, State};

    use super::CALLS;

    /// The counter's description.
    pub struct Counted {}

    struct Model {
        pub kernel: Polled<Clock>,
        psc_active: State<u32>,
    }

    impl Model {
        #[continuous]
        fn ck(&self) -> Clock {
            (*self.kernel)
                .gate(ClockEnable::from(*self.cr1.cen))
                .divide(*self.psc_active + 1)
        }

        #[continuous]
        fn counter(&self) -> Counter {
            Counter::on(self.ck()).wrap(99)
        }

        /// The prescaler's preload value is taken at the wrap.
        #[on(self.counter().wraps(), when = u32::from(*self.psc.psc) != *self.psc_active)]
        fn take_psc(&mut self) {
            *self.psc_active = (*self.psc.psc).into();
        }

        #[read(CNT)]
        fn cnt_value(&self) -> Anchored<Counter> {
            CALLS.with(|calls| calls.set(calls.get() + 1));
            self.counter()
        }

        #[read(ATTRS)]
        fn attrs(&self, req: CountedAttrsRequest) -> Anchored<Counter> {
            let _ = req.attrs();
            self.counter()
        }

        #[write(CNT.V)]
        fn load(&mut self, req: FieldWrite<CountedCnt, u32>) {
            self.counter_mut().load(req.written());
        }

        /// Stores the preload value; a write method, so a write of `PSC` reaches the model and the register takes
        /// no store kind: the kind flips the tests count are the counter's formulas alone.
        #[write(PSC.PSC)]
        fn prescale(&mut self, req: FieldWrite<CountedPsc, u16>) {
            *self.psc.psc = req.written();
        }

        #[write(EGR.UG)]
        fn update(&mut self, req: FieldWrite<CountedEgr, bool>) {
            if req.written() {
                *self.psc_active = (*self.psc.psc).into();
                self.counter_mut().load(0);
            }
        }
    }
}

/// The test machine in `mode`, counting, with a [`Counted`] model at [`COUNTED`], its kernel clock the processor
/// clock (100 MHz) behind the kernel-clock gate, `extra` declaring more parts, and `code` in flash. It sets [`CALLS`]
/// to 0.
fn machine(mode: EngineConfig, extra: impl FnOnce(&mut TestBoard), code: &Asm) -> Machine {
    machine_with(mode, Recorder::counting(), extra, code)
}

/// [`machine`] with the recorder `recorder`.
fn machine_with(
    mode: EngineConfig,
    recorder: Recorder,
    extra: impl FnOnce(&mut TestBoard),
    code: &Asm,
) -> Machine {
    CALLS.with(|calls| calls.set(0));
    let (mut d, hclk) = TestBoard::clocked(100_000_000);
    d.jit(mode);
    d.profiler(recorder);
    d.memory("flash", FLASH, 0x2000, Memory::flash);
    d.memory("sram", SRAM, 0x2000, Memory::ram);
    let kernel = d.mapped("kernel_gate", ClockGate::default(), KERNEL_GATE, 0x400);
    hclk.clock().to(kernel.input());
    let counted = d.mapped("counted", Counted::default(), COUNTED, 0x400);
    kernel.out().to(counted.kernel());
    extra(&mut d);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &code.image()));
    m
}

/// Code that turns the kernel gate's clock on (`r6` the kernel gate, `r0` [`COUNTED`], `r5` [`SRAM`], `r4` the sum of
/// the reads, 0).
fn start() -> Asm {
    let mut code = Asm::default();
    code.mov32(6, KERNEL_GATE).mov32(0, COUNTED).mov32(5, SRAM);
    code.movs(1, 1).str(1, 6, 0).movs(4, 0);
    code
}

/// `n` word reads of `CNT` of the window in `r0`, each added to `r4`, the last into `r1`.
fn reads(code: &mut Asm, n: u32) {
    times(code, n, |c| {
        c.ldr(1, 0, CNT).add(4, 4, 1);
    });
}

/// A write of `value` to the register at `offset` of the window in `r0`.
fn write(code: &mut Asm, offset: u16, value: u16) {
    code.movs(2, value).str(2, 0, offset);
}

/// The calls of `CNT`'s read method since the last [`machine`] (of the one [`Counted`] model the code reads).
fn calls() -> u32 {
    CALLS.with(Cell::get)
}

/// Every change of what the counter reads ends its formula, and the reads after it give the model's values: a load
/// of `CNT`, an update event, a prescaler taken at the wrap, `CEN` off and on, the kernel clock stopped and started.
/// Each phase reads `CNT` 200 times (the sum and the last into SRAM); the run equals the run with formulas off, the
/// formulas came and went (15 kind flips: a formula set in each of the 8 phases, and the 7 clears between them; the
/// prescaler of phase 3 is taken at a wrap inside the phase, which ends phase 2's formula there), and most reads
/// reached no model.
#[test]
fn a_formula_ends_at_every_change_of_the_counter_and_reads_what_the_model_reads() {
    let mut code = start();
    let phase = |code: &mut Asm, k: u16| {
        reads(code, 200);
        code.str(4, 5, 8 * k).str(1, 5, 8 * k + 4);
    };
    phase(&mut code, 0);
    write(&mut code, CNT, 40);
    phase(&mut code, 1);
    write(&mut code, PSC, 1);
    write(&mut code, EGR, 1);
    phase(&mut code, 2);
    write(&mut code, PSC, 3);
    phase(&mut code, 3);
    write(&mut code, CR1, 0);
    phase(&mut code, 4);
    write(&mut code, CR1, 1);
    phase(&mut code, 5);
    code.movs(1, 0).str(1, 6, 0); // the kernel clock off
    phase(&mut code, 6);
    code.movs(1, 1).str(1, 6, 0); // on again
    phase(&mut code, 7);
    for mode in modes() {
        let mut computed = machine(mode, |_| {}, &code);
        run(&mut computed, 200_000);
        let computed_calls = calls();
        let mut called = machine(mode, |d| d.image_off(ImageKind::Formula), &code);
        run(&mut called, 200_000);
        let sums = |m: &Machine| (0..16).map(|k| word(m, SRAM + 4 * k)).collect::<Vec<_>>();
        assert_eq!(sums(&computed), sums(&called), "{mode:?}");
        let (flips, mmio) = flips_and_mmio(&mut computed);
        assert_eq!(flips, 8 + 7, "{mode:?}: 8 sets, 7 clears");
        let (called_flips, called_mmio) = flips_and_mmio(&mut called);
        assert_eq!(called_flips, 0, "{mode:?}: formulas off");
        assert!(
            mmio * 3 < called_mmio,
            "{mode:?}: {mmio} against {called_mmio}"
        );
        assert_eq!(computed_calls, calls(), "{mode:?}");
    }
}

/// The register image off for formulas: no record is written (no kind flip), and every read of the counter reaches
/// the model: `mmio` is the reads and the kernel gate's write.
#[test]
fn with_formulas_off_every_read_of_a_counter_reaches_the_model() {
    let mut code = start();
    reads(&mut code, 300);
    for mode in modes() {
        let mut m = machine(mode, |d| d.image_off(ImageKind::Formula), &code);
        run(&mut m, 100_000);
        assert_eq!(flips_and_mmio(&mut m), (0, 301), "{mode:?}");
        assert_eq!(calls(), 1, "{mode:?}: the memo still answers");
    }
}

/// A tap added after a block baked a formula's image path (a constant address in the JIT) sees every read after
/// it: the Watch, which the place's walk read, lists the formula's entry too, so the baked kind test fails.
#[test]
fn a_tap_added_after_a_block_baked_a_formulas_image_path_sees_every_read() {
    let mut code = start();
    code.movs(2, 0);
    times(&mut code, 400, |c| {
        c.mov32(0, COUNTED).ldr(1, 0, CNT).inc(2).str(2, 5, 0);
    });
    let mut m = machine(EngineConfig::compile_first(), |_| {}, &code);
    run(&mut m, 8_000);
    let before = word(&m, SRAM);
    let flips = flips_and_mmio(&mut m).0;
    assert!(
        before > 40 && flips == 1,
        "a formula serves the reads by now: {before} {flips}"
    );
    m.add_tap(Tap {
        range: COUNTED..COUNTED + 4,
        interest: Interest::Accesses,
        master: None,
    });
    run(&mut m, 100_000);
    let after = word(&m, SRAM);
    assert_eq!(after, 400, "every pass ran");
    let hits = m.take_tap_hits();
    // The first run may end between a pass's read and its record: then that read came before the tap.
    let passes = usize::try_from(after - before).unwrap();
    assert!(
        hits.len() == passes || hits.len() + 1 == passes,
        "{} hits of {passes} passes",
        hits.len()
    );
}

/// The parts of a [`machine`]: a [`Copier`] at `at`, and the image off for `off`, if any.
fn with_copier(at: u32, off: Option<ImageKind>) -> impl FnOnce(&mut TestBoard) {
    move |d| {
        let copier = d.mapped("copier", Copier::default(), at, 0x400);
        d.bus.input(copier.port(()));
        if let Some(kind) = off {
            d.image_off(kind);
        }
    }
}

/// A deferred writer's grant change while a formula is live. The register image lists a formula's entry as a
/// reader of every cell its place's walk read, a grant among them, so that a grant taken on the place ends it (the
/// cache-level test `a_grant_change_clears_the_kind_of_an_entry_that_read_its_cell` shows that flip). At machine
/// level no window's place reads a grant: only a memory target's Reconcile step reads the deferred writers' grant
/// cells (`route_in`, `memory_walk` in `sim-machine`'s `system.rs`), and a window has no Reconcile step, so no grant
/// change can end a window's formula. The closest reachable case, this test: a copier's grant change (its start
/// covers a source and a destination) during the formula's reads flips the readers of its grant cell (`cache_flips`)
/// but ends no formula (the kind flips of a run whose copier starts with nothing to copy), and every read gives what
/// the model gives with formulas off.
#[test]
fn a_grant_change_ends_no_formula_of_a_window_route_and_the_reads_stay_the_models() {
    const COPIER: u32 = 0x4000_2000;
    let code = |len: u16| {
        let mut code = start();
        reads(&mut code, 100);
        code.str(4, 5, 0);
        code.mov32(7, COPIER).mov32(2, SRAM + 0x100).str(2, 7, 0);
        code.mov32(2, SRAM + 0x200).str(2, 7, 4);
        code.movs(2, len).str(2, 7, 8);
        reads(&mut code, 400);
        code.str(4, 5, 4).str(1, 5, 8);
        code
    };
    for mode in modes() {
        let build = |len, off: Option<ImageKind>| {
            let mut m = machine(mode, with_copier(COPIER, off), &code(len));
            run(&mut m, 100_000);
            m
        };
        let mut moving = build(8, None);
        let mut idle = build(0, None);
        let oracle = build(8, Some(ImageKind::Formula));
        let sums = |m: &Machine| [0, 4, 8].map(|k| word(m, SRAM + k));
        assert_eq!(sums(&moving), sums(&oracle), "{mode:?}");
        let counts = |m: &mut Machine| {
            let counts = m.profiler().counts();
            (counts[Counter::KindFlips], counts[Counter::CacheFlips])
        };
        let ((flips, grant_flips), (idle_flips, idle_grant_flips)) =
            (counts(&mut moving), counts(&mut idle));
        assert!(
            grant_flips > idle_grant_flips,
            "{mode:?}: the grants changed, {grant_flips} against {idle_grant_flips} flips"
        );
        assert_eq!(flips, idle_flips, "{mode:?}: no formula ended at a grant");
        assert!(flips >= 1, "{mode:?}: a formula served the reads");
    }
}

/// A formula only from a place whose walk read no attribute: reads of `CNT` through a front that reads the security
/// domain make none, each reaching the model.
#[test]
fn a_route_that_read_the_security_domain_makes_no_formula() {
    let mut code = Asm::default();
    code.mov32(0, SECURE).movs(4, 0);
    reads(&mut code, 200);
    let secure = |d: &mut TestBoard| {
        let front = d.part("front", Secure::default());
        let counted = ("secure", Counted::default());
        let counted = d.behind(counted, SECURE, 0x400, front.middleware());
        d.clock("secure_clk", 1_000_000)
            .clock()
            .to(counted.kernel());
    };
    for mode in modes() {
        let mut m = machine(mode, secure, &code);
        run(&mut m, 20_000);
        assert_eq!(flips_and_mmio(&mut m), (0, 200), "{mode:?}");
    }
}

/// A formula's creation, a try on a hit, and a clear allocate nothing in steady state: every pass reads `CNT` until
/// its formula comes, then loads it, so the formula is cleared and made again. The warm-up translates every block: its
/// short runs end at many places of the loop, and each block that starts there is translated before the window.
#[test]
fn formulas_their_tries_and_clears_allocate_nothing() {
    let mut code = start();
    let pass = code.here();
    reads(&mut code, 100);
    write(&mut code, CNT, 5);
    code.movs(1, 1).bne(pass);
    let mut m = machine(EngineConfig::compile_first(), |_| {}, &code);
    run(&mut m, 1_000_000);
    for _ in 0..60 {
        run(&mut m, 310);
    }
    let (flips, blocks) = (flips_and_mmio(&mut m).0, m.jit_cache_size());
    let info = allocation_counter::measure(|| run(&mut m, 100_000));
    assert_eq!(info.count_total, 0);
    assert_eq!(m.jit_cache_size(), blocks, "the window translated no block");
    assert!(
        flips_and_mmio(&mut m).0 > flips + 20,
        "formulas come and go"
    );
}

/// `SysTick`'s `CVR` and `DWT_CYCCNT` read anchored counters too, but the core's window has no mapping
/// (the core is no `#[model]`): no record is made, and every read reaches the core.
#[test]
fn the_cores_counters_get_no_formula_and_every_read_reaches_the_core() {
    const SYST_CSR: u32 = 0xE000_E010;
    const DWT_CTRL: u32 = 0xE000_1000;
    let mut code = Asm::default();
    code.mov32(0, SYST_CSR).mov32(1, 0xFF_FFFF).str(1, 0, 4); // RVR
    code.movs(1, 5).str(1, 0, 0); // CSR: ENABLE, CLKSOURCE
    code.mov32(6, DWT_CTRL).movs(1, 1).str(1, 6, 0); // CYCCNTENA
    times(&mut code, 300, |c| {
        c.ldr(1, 0, 8).ldr(2, 6, 4);
    });
    for mode in modes() {
        let mut m = machine(mode, |_| {}, &code);
        run(&mut m, 100_000);
        assert_eq!(
            flips_and_mmio(&mut m),
            (0, 603),
            "{mode:?}: the three writes and every read"
        );
    }
}

/// The PCs of the samples of `m`'s profile `guest:<pc> ◄ mmio ◄ reg:<register> ...` and their calls.
fn pcs(m: &mut Machine, register: &str) -> std::collections::BTreeMap<u64, i64> {
    let mut pcs = std::collections::BTreeMap::new();
    for (stack, values) in m.profiler().collect().samples() {
        if let [root, mmio, reg, ..] = stack.frames.as_slice()
            && mmio.name == "mmio"
            && reg.name.strip_prefix("reg:") == Some(register)
        {
            *pcs.entry(root.address.unwrap()).or_insert(0) += values[1];
        }
    }
    pcs
}

/// profiling.md "Image-served accesses": under a full recorder every read of `CNT` counts for the register at its own
/// PC, the ones the image's formula served (through the handler: a full recorder plans no inline image path) as well
/// as those that reached the model, though each follows an ordinary slow call at another PC in the same run (a read
/// of `SysTick`'s `CVR`, which ends no block); at a run-time and at a constant address. A counting recorder on the
/// same code counts every run counter the same.
#[test]
fn a_full_recorder_books_every_counter_read_at_its_own_pc() {
    for constant in [false, true] {
        let mut code = start();
        code.mov32(2, 0xE000_E018).mov32(7, 300); // SYST_CVR
        let pass = code.here();
        if constant {
            code.mov32(0, COUNTED);
        }
        let before = code.here();
        code.ldr(1, 2, 0);
        let read = code.here();
        code.ldr(1, 0, CNT).dec(7).bne(pass);
        // The code follows the vector table, 0x40 bytes.
        let pc = |at: usize| u64::from(FLASH) + 0x40 + 2 * u64::try_from(at).unwrap();
        for mode in modes() {
            let mut full = machine_with(mode, Recorder::full(), |_| {}, &code);
            let mut counting = machine(mode, |_| {}, &code);
            run(&mut full, 100_000);
            run(&mut counting, 100_000);
            let expected = |at| [(pc(at), 300)].into();
            let (reads, values) = (pcs(&mut full, "counted.CNT r"), pcs(&mut full, "cpu.#17 r"));
            assert_eq!(
                (reads, values),
                (expected(read), expected(before)),
                "{mode:?} {constant}"
            );
            let (flips, mmio) = flips_and_mmio(&mut full);
            assert!(
                flips > 0 && mmio < 400,
                "{mode:?} {constant}: formulas served"
            );
            assert_eq!(
                full.profiler().counts(),
                counting.profiler().counts(),
                "{mode:?} {constant}: the run counters"
            );
        }
    }
}

/// A counter read whose memo is direct (the read method reads the access's privilege) makes no formula: every
/// read reaches the model.
#[test]
fn a_direct_counter_memo_makes_no_formula() {
    let mut code = start();
    times(&mut code, 300, |c| {
        c.ldr(1, 0, ATTRS);
    });
    for mode in modes() {
        let mut m = machine(mode, |_| {}, &code);
        run(&mut m, 100_000);
        assert_eq!(flips_and_mmio(&mut m), (0, 301), "{mode:?}");
    }
}

/// `DFSR`, written one to clear [DDI0553 rB.z §D1.2.38 p.1529-1530]: `BKPT` and `HALTED`.
const DFSR: u32 = 0xE000_ED30;

/// [`machine`]'s parts with a probe that sets an FPB breakpoint at the instruction at `at` (its index in the code)
/// and, halted there, steps that one instruction, then resumes.
fn stepped_at(at: usize) -> impl FnOnce(&mut TestBoard) {
    // The code follows the vector table, 0x40 bytes.
    let pc = FLASH + 0x40 + 2 * u32::try_from(at).unwrap();
    move |d| {
        d.probe(Scripted::new(Script {
            writes: vec![(DHCSR, DEBUG), (FP_COMP0, pc | 1), (FP_CTRL, 0b11)],
            halted: vec![Access::Write(DFSR, 0b11)],
            steps: 1,
            resume: true,
            ..Script::default()
        }));
    }
}

/// A debugger's step of a load of `CNT` while its formula is live reaches the model, because a step writes no run
/// times (its one instruction may access past its budget), and reads what the model reads with formulas off; the
/// run after it serves the formula again. The step of the load and the step of the store after it (the control)
/// differ by that one call; each machine sets one formula. At a run-time and at a constant address.
///
/// The control's MMIO accesses are the kernel gate's write, the probe's 7 writes (`DHCSR`, `FP_COMP0`, and `FP_CTRL`
/// at the attach, then `DFSR` and `DHCSR` at each of the two halts), and the 31 reads up to the formula: the first
/// (whose walk keeps the place, and which tries too: `learn_place_kind`) to the 31st, whose tries at 1, 3, 7, and 15
/// find the memo not settled (16 green answers after its recording) and whose try at 31 makes the formula. None of
/// the 369 reads after it
/// reaches the model, so the run after the resume serves the formula again.
#[test]
fn a_step_of_a_counter_load_reaches_the_model_and_the_next_run_serves_the_formula_again() {
    for constant in [false, true] {
        let mut code = start();
        reads(&mut code, 200);
        if constant {
            code.mov32(0, COUNTED);
        }
        let load = code.here();
        code.ldr(1, 0, CNT);
        let store = code.here();
        code.str(1, 5, 0);
        reads(&mut code, 200);
        code.str(4, 5, 4);
        for mode in modes() {
            let mut stepped = machine(mode, stepped_at(load), &code);
            let mut control = machine(mode, stepped_at(store), &code);
            let off = |d: &mut TestBoard| {
                stepped_at(load)(d);
                d.image_off(ImageKind::Formula);
            };
            let mut called = machine(mode, off, &code);
            for m in [&mut stepped, &mut control, &mut called] {
                run(m, 100_000);
            }
            let words = |m: &Machine| [0, 4].map(|k| word(m, SRAM + k));
            let what = format!("{mode:?} constant {constant}");
            assert_eq!(
                words(&stepped),
                words(&called),
                "{what}: the model's values"
            );
            let (flips, mmio) = flips_and_mmio(&mut stepped);
            let (control_flips, control_mmio) = flips_and_mmio(&mut control);
            assert_eq!((flips, control_flips), (1, 1), "{what}: one formula each");
            assert_eq!(
                control_mmio,
                1 + 31 + 7,
                "{what}: the learning reads and the probe's writes"
            );
            assert_eq!(mmio, control_mmio + 1, "{what}: the stepped load");
        }
    }
}

/// The window of a [`basic::Basic`] model.
const BASIC: u32 = 0x4000_4000;

/// The offsets of [`basic::Basic`]'s registers beside `CNT` (0x0) with a write-only key.
const KEYED: u16 = 0x4;
const LEVEL: u16 = 0x8;
const RAWV: u16 = 0xC;
const RAWC: u16 = 0x10;

/// The registers of [`basic::Basic`]: `CNT` (0x0) in the shape of the basic timer's (the guide's `CNT.CNT` beside
/// `UIFCPY`), the count in bits 0 to 15 and `UIFCPY` in bit 31, read-write here so that a word write changes it;
/// `KEYED` (0x4) the same count beside the write-only `KEY` in bit 31, and `LEVEL` (0x8) a constant level beside
/// the write-only `KEY` in bit 31: a read gives 0 in each `KEY`. `RAWV` (0xC) and `RAWC` (0x10) have the register's
/// own read method: `RAWV` answers `0x8000_0105`, of which a read gives the 8 bits of `LVL`, and `RAWC` the 32-bit
/// count, of which a read gives the 16 bits of `CNT`.
macro_rules! basic_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { CNT @ 0:16 ro; UIFCPY @ 31 rw; }
            KEYED @ 0x4 reset 0x0 { CNT @ 0:16 ro; KEY @ 31 wo; }
            LEVEL @ 0x8 reset 0x0 { LVL @ 0:8 ro; KEY @ 31 wo; }
            RAWV @ 0xC reset 0x0 { LVL @ 0:8 ro; KEY @ 31 wo; }
            RAWC @ 0x10 reset 0x0 { CNT @ 0:16 ro; KEY @ 31 wo; }
        } }
    };
}

/// A free-running 32-bit counter of 100 ps edges, read through the 16-bit fields `CNT.CNT` and `KEYED.CNT`: the
/// field shows the count's low 16 bits, which roll over every 6.5536 us; `LEVEL.LVL` reads 5.
#[sim_regs_macro::model(regs = basic_regs)]
pub mod basic {
    use sim_periph::time::{Anchored, Clock, Counter};

    /// The counter's description.
    pub struct Basic {}

    struct Model {}

    impl Model {
        #[continuous]
        fn counter(&self) -> Counter {
            Counter::on(Clock::root().divide(100))
        }

        #[read(CNT.CNT)]
        fn cnt(&self) -> Anchored<Counter> {
            self.counter()
        }

        #[read(KEYED.CNT)]
        fn keyed(&self) -> Anchored<Counter> {
            self.counter()
        }

        #[read(LEVEL.LVL)]
        fn level(&self) -> u8 {
            5
        }

        #[read(RAWV)]
        fn raw_level(&self) -> u32 {
            0x8000_0105
        }

        #[read(RAWC)]
        fn raw_count(&self) -> Anchored<Counter> {
            self.counter()
        }
    }
}

/// [`machine`]'s parts with a [`basic::Basic`] model at [`BASIC`].
fn basic(d: &mut TestBoard) {
    d.mapped("basic", basic::Basic::default(), BASIC, 0x400);
}

/// Code that sets `KEY` of the register at `offset` of a [`basic::Basic`] model, then reads it 100 times at a
/// constant address, each read stored in SRAM.
fn keyed_reads(offset: u16) -> Asm {
    let mut code = Asm::default();
    code.mov32(0, BASIC).mov32(5, SRAM).movs(6, 4);
    code.mov32(2, 1 << 31).str(2, 0, offset);
    times(&mut code, 100, |c| {
        c.mov32(0, BASIC)
            .ldr(1, 0, offset)
            .str(1, 5, 0)
            .add(5, 5, 6);
    });
    code
}

/// The 100 reads of [`keyed_reads`] of `offset` with the image kind `kind` on and off: both, each with `KEY` 0,
/// and the kind flips with `kind` on (`kind` served the reads).
fn keyed_on_and_off(offset: u16, kind: ImageKind) {
    let code = keyed_reads(offset);
    for mode in modes() {
        let mut on = machine(mode, basic, &code);
        run(&mut on, 100_000);
        let off = |d: &mut TestBoard| {
            basic(d);
            d.image_off(kind);
        };
        let mut called = machine(mode, off, &code);
        run(&mut called, 100_000);
        let reads = |m: &Machine| (0..100).map(|k| word(m, SRAM + 4 * k)).collect::<Vec<_>>();
        let values = reads(&on);
        assert_eq!(values, reads(&called), "{mode:?}: the model's values");
        assert!(values.iter().all(|v| v >> 31 == 0), "{mode:?}: {values:x?}");
        let (flips, _) = flips_and_mmio(&mut on);
        assert!(flips > 0, "{mode:?}: {kind:?} served");
    }
}

/// A formula of a narrow counter field beside a write-only bit (`KEYED.KEY`, written 1) reads it 0, as the model's
/// read does: the record's other bits are the word a read gives.
#[test]
fn a_formula_beside_a_write_only_bit_reads_it_zero() {
    keyed_on_and_off(KEYED, ImageKind::Formula);
}

/// A view of a field beside a write-only bit (`LEVEL.KEY`, written 1) reads it 0, as the model's read does: the
/// view's answer is the word a read gives.
#[test]
fn a_view_beside_a_write_only_bit_reads_it_zero() {
    keyed_on_and_off(LEVEL, ImageKind::View);
}

/// A view of a register's own read method (`RAWV`, `0x8000_0105`) reads the bits a read gives, 5, as the model's
/// read does: the view answers in the descriptor's readable bits.
#[test]
fn a_register_methods_view_reads_only_its_readable_bits() {
    keyed_on_and_off(RAWV, ImageKind::View);
}

/// A formula of a register's own counter read method (`RAWC`, a 32-bit count) reads the 16 bits a read gives, as the
/// model's read does: the formula is placed in the descriptor's readable bits, as the count passes 16 bits.
#[test]
fn a_register_methods_formula_reads_only_its_readable_bits() {
    keyed_on_and_off(RAWC, ImageKind::Formula);
}

/// A counter read method of a field narrower than the word is a formula: 200 reads of `CNT` at a constant address
/// with `UIFCPY` set, a word write that clears it, and 200 reads more, each read stored in SRAM, read what the
/// model reads with formulas off. Each half sees the field roll over (the count passes 16 bits, which the field
/// cuts), the first with bit 31, the second without; each half has its formula (3 kind flips: a set in each, the
/// write's clear between them), and most reads reach no model.
#[test]
fn a_narrow_counter_field_is_served_as_a_formula() {
    let mut code = Asm::default();
    code.mov32(0, BASIC).mov32(5, SRAM).movs(6, 4);
    code.mov32(2, 1 << 31).str(2, 0, 0);
    let sweep = |code: &mut Asm| {
        times(code, 200, |c| {
            c.mov32(0, BASIC).ldr(1, 0, 0).str(1, 5, 0).add(5, 5, 6);
        });
    };
    sweep(&mut code);
    code.movs(2, 0).str(2, 0, 0);
    sweep(&mut code);
    for mode in modes() {
        let mut computed = machine(mode, basic, &code);
        run(&mut computed, 100_000);
        let mut called = machine(
            mode,
            |d| {
                basic(d);
                d.image_off(ImageKind::Formula);
            },
            &code,
        );
        run(&mut called, 100_000);
        let reads = |m: &Machine| (0..400).map(|k| word(m, SRAM + 4 * k)).collect::<Vec<_>>();
        let values = reads(&computed);
        assert_eq!(values, reads(&called), "{mode:?}: the model's values");
        for (half, uifcpy) in [(&values[..200], 1 << 31), (&values[200..], 0)] {
            assert!(
                half.iter().all(|v| v & !0xFFFF == uifcpy),
                "{mode:?}: {half:x?}"
            );
            let rolled = half.windows(2).any(|w| w[1] < w[0]);
            assert!(rolled, "{mode:?}: the field rolls over in each half");
        }
        let (flips, mmio) = flips_and_mmio(&mut computed);
        assert_eq!(flips, 3, "{mode:?}: a set in each half, the write's clear");
        let (_, called_mmio) = flips_and_mmio(&mut called);
        assert!(
            mmio * 3 < called_mmio,
            "{mode:?}: {mmio} against {called_mmio}"
        );
    }
}
