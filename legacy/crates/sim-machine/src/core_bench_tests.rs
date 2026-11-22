//! The bench's test seams on the Cortex-M core: a lend with the machine's bus, and a push into a stream input.

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_periph::{Attrs, SimDuration, Size};
use sim_types::{Addr, CoreAccess, CoreEvent, CoreModel, RunMode, WaitFor};

use super::CoreBench;

const VTOR: u32 = 0x0800_0000;

/// A core after its reset sequence, from the vector table at `VTOR`.
fn bench() -> CoreBench<CortexM> {
    let mut bench = CoreBench::new(CortexM::builder().spec(CortexMSpec::CORTEX_M33).build())
        .expect("the bench builds");
    bench.memory().preload(VTOR, &[0x2000_8000, 0x0800_1001]);
    assert_eq!(bench.event(CoreEvent::Pending), RunMode::Running);
    bench
}

/// The bench is the machine of the core's description and its own parts: a processor clock wired from a clock
/// outside it is unreachable, and the bench's build fails with that error.
#[test]
fn a_core_wired_to_a_clock_outside_the_bench_builds_no_bench() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = sim_periph_generic::FixedClock::builder()
        .freq(sim_periph::Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let error = CoreBench::new(cpu).err();
    assert_eq!(
        error,
        Some(crate::BuildError::Unreachable {
            from: "cpu".to_owned(),
            part: std::any::type_name::<sim_periph_generic::FixedClock>(),
        })
    );
}

/// A lend hands the core the machine's bus: a read and a write of the bench memory through it.
#[test]
fn a_lend_reaches_the_bench_memory_through_the_machines_bus() {
    let mut bench = bench();
    bench.memory().preload(0x2000_0000, &[0x1234_5678]);
    let at = |addr: u32| CoreAccess {
        addr: Addr::new(addr),
        size: Size::Word,
        attrs: Attrs::PRIVILEGED,
    };
    let (read, mode) = bench.lend(|core, _, _, bus| {
        let read = bus.read(at(0x2000_0000));
        (
            read.and_then(|v| bus.write(at(0x2000_0004), v + 1)),
            core.run_mode(),
        )
    });
    assert_eq!((read, mode), (Ok(()), RunMode::Running));
    assert_eq!(
        bench.memory().word(0x2000_0004),
        0x1234_5679,
        "written through the bus"
    );
}

/// A push into `rxev` sets the core's event register at its sampling, 1 ps later: a WFE then consumes it and the core
/// runs on; without the push it sleeps.
#[test]
fn a_pushed_event_reaches_the_core_at_its_sampling() {
    let wfe = CoreEvent::Wait(WaitFor::Event);
    let mut quiet = bench();
    quiet.advance(SimDuration::from_ps(1));
    assert_eq!(quiet.event(wfe), RunMode::Sleeping(WaitFor::Event));
    let mut pushed = bench();
    let rxev = pushed.description().rxev();
    pushed.push(&rxev, ());
    pushed.advance(SimDuration::from_ps(1));
    assert_eq!(
        pushed.event(wfe),
        RunMode::Running,
        "the event register was set"
    );
}

/// The bench memory's two parts sit at two outputs of the bench's interconnect, whose inputs are every master port of
/// the core: a read below the core's window (S-AHB), a read in the external PPB (`CorePort::Eppb`), and a write above
/// the PPB (S-AHB) answer through the chain of the port the core's port rule names, and the bench memory logs each.
#[test]
fn the_core_bench_memory_answers_through_its_outputs() {
    let mut bench = bench();
    bench.memory().clear_log();
    bench.memory().preload(0x2000_0000, &[0x1234_5678]);
    bench.memory().preload(0xE004_4000, &[0x9ABC]);
    assert_eq!(bench.read(0x2000_0000), Ok(0x1234_5678), "below the window");
    assert_eq!(bench.read(0xE004_4000), Ok(0x9ABC), "in the external PPB");
    assert_eq!(bench.write(0xE010_0000, 7), Ok(()), "above the PPB");
    assert_eq!(bench.memory().word(0xE010_0000), 7);
    let addrs: Vec<u32> = bench.memory().log().iter().map(|l| l.1).collect();
    assert_eq!(addrs, [0x2000_0000, 0xE004_4000, 0xE010_0000]);
}
