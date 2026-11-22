//! The CPU position of a sleeping core: `Machine::cpu_cycles` is never behind `now` and does not depend on how a
//! run is split into `run_for` calls, at a processor clock with a fractional period (48 MHz: 20 833.3.. ps per
//! cycle) and a whole one (4 MHz). The wake-up (its instant and cycle) does not depend on the split either.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::num::{NonZeroU16, NonZeroU32};

use sim_cortex_m::CortexM;
use sim_machine::{Compiler, EngineConfig, Execution, Exit, Lockstep, Machine, Memory, Warmup};
use sim_periph::SimDuration;
use sim_types::{CoreModel, RunMode, WaitFor};

use crate::desc::TestBoard;
use crate::firmware::IMAGE;
use crate::models::device::Device;
use crate::support::{A, DEV, FLASH, MODE, SRAM, SRAM_SIZE, WFI};

/// Picoseconds per second.
const PS_PER_S: u128 = 1_000_000_000_000;

/// While the WFI program sleeps (it arms an alarm 20 us ahead soon after boot) and after it has woken.
const ASLEEP_PS: u64 = 15_000_007;
const AWAKE_PS: u64 = 40_000_000;

/// The WFI program on a Cortex-M33 clocked at `hz` from time 0, with the test device on IRQ 0.
fn machine(hz: u64) -> Machine {
    machine_with(hz, EngineConfig::default())
}

/// [`machine`] with the JIT in `jit`.
fn machine_with(hz: u64, jit: EngineConfig) -> Machine {
    let (mut d, _) = TestBoard::clocked(hz);
    d.jit(jit);
    d.memory("flash", FLASH, 0x4_0000, Memory::flash);
    d.memory("sram", SRAM, SRAM_SIZE, Memory::ram);
    let dev = d.mapped("dev", Device::default(), DEV, 0x400);
    d.bus.input(dev.port(()));
    dev.irq().to(d.cpu.irq(0));
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, IMAGE));
    assert!(m.write_memory(SRAM + MODE, &WFI.to_le_bytes()));
    m
}

/// The first cycle of a clock at `hz` started at time 0 that starts at or after `ps`.
fn first_cycle_at_or_after(hz: u64, ps: u64) -> u64 {
    u64::try_from((u128::from(ps) * u128::from(hz)).div_ceil(PS_PER_S)).unwrap()
}

/// Runs `m` to `to` ps in calls ending at every multiple of `slice` ps (plus the end).
fn run_to(m: &mut Machine, from: u64, to: u64, slice: u64) {
    let mut at = from;
    while at < to {
        let end = (at + slice).min(to);
        assert_eq!(
            m.run_for(SimDuration::from_ps(end - at)).unwrap(),
            Exit::TimeReached
        );
        at = end;
    }
}

/// (cycles, wake-up stamp in ns, hash of the core state) at `ASLEEP_PS` and at `AWAKE_PS`, with runs split into
/// `slice` ps.
fn observe(hz: u64, slice: u64) -> [(u64, u32, u64); 2] {
    let mut m = machine(hz);
    let mut at = 0;
    [ASLEEP_PS, AWAKE_PS].map(|to| {
        run_to(&mut m, at, to, slice);
        at = to;
        let mut stamp = [0; 4];
        assert!(m.read_memory(SRAM + A, &mut stamp));
        let mut core = DefaultHasher::new();
        serde_json::to_string(m.core::<CortexM>().unwrap())
            .unwrap()
            .hash(&mut core);
        (
            m.cpu_cycles().get(),
            u32::from_le_bytes(stamp),
            core.finish(),
        )
    })
}

#[test]
fn a_sleeping_core_counts_up_to_the_end_of_the_run_however_it_is_split() {
    for hz in [48_000_000, 4_000_000] {
        let mut m = machine(hz);
        run_to(&mut m, 0, ASLEEP_PS, ASLEEP_PS);
        assert_eq!(
            m.core::<CortexM>().unwrap().model().run_mode(),
            RunMode::Sleeping(WaitFor::Interrupt),
            "{hz} Hz: asleep at the end of the run"
        );
        assert_eq!(
            m.cpu_cycles().get(),
            first_cycle_at_or_after(hz, ASLEEP_PS),
            "{hz} Hz: the cycle count is at the end of the run, not where the core fell asleep"
        );

        let whole = observe(hz, AWAKE_PS);
        assert!(
            (20_000..40_000).contains(&whole[1].1),
            "{hz} Hz: woken by the alarm 20 us after it was armed: {} ns",
            whole[1].1
        );
        for slice in [1_000_003, 20_833, 249_999, 250_001, 3_333_331] {
            assert_eq!(
                observe(hz, slice),
                whole,
                "{hz} Hz: runs split into slices of {slice} ps"
            );
        }
    }
}

/// Lockstep's clock is the core's cycles, sleep included (execution.md "Lockstep"): the virtual compile worker works
/// while the core sleeps, and the jobs of the blocks that run after the wake-up are scheduled from its cycle on.
#[test]
fn the_lockstep_worker_counts_the_cycles_the_core_sleeps() {
    const HZ: u64 = 48_000_000;
    // Asleep, late in the sleep (19 us), and just after the wake-up (about 21 us, 20 us after the alarm was armed).
    const LATE_ASLEEP_PS: u64 = 19_000_000;
    const WOKEN_PS: u64 = 22_000_000;
    let lockstep = |latency| {
        EngineConfig::production().with_execution(Execution::Compile {
            warmup: Some(Warmup {
                threshold: NonZeroU32::MIN,
                compiler: Compiler::Workers {
                    count: NonZeroU16::MIN,
                    lockstep: Some(Lockstep { latency }),
                },
            }),
        })
    };
    // The backlog and the jobs begun while asleep; the cycle from which the worker is idle after the wake-up.
    let observe = |latency: u32| {
        let mut m = machine_with(HZ, lockstep(latency));
        run_to(&mut m, 0, LATE_ASLEEP_PS, LATE_ASLEEP_PS);
        let asleep = (m.jit_lockstep_backlog(), m.jit_compile_jobs());
        run_to(&mut m, LATE_ASLEEP_PS, WOKEN_PS, WOKEN_PS);
        let backlog = m.jit_lockstep_backlog();
        assert!(
            backlog > 0,
            "L = {latency}: the wake-up's jobs are on the worker"
        );
        (asleep, m.cpu_cycles().get() + backlog, m.cpu_cycles().get())
    };
    let [(asleep_short, idle_short, now), (asleep_long, idle_long, _)] = [100, 200].map(observe);
    // The boot's jobs (scheduled from cycle 0, four of them: 800 cycles at L = 200, the alarm's write ends its
    // block) are finished while the core sleeps, though it ran for less than 50 cycles and none of their blocks ran
    // again.
    assert_eq!([asleep_short, asleep_long], [(0, 0); 2]);
    // The n jobs of the blocks run after the wake-up start at its cycle T, for both latencies: idle = T + n L. T is
    // after the 20 us of sleep (an engine clock without the sleep would put it near the boot's backlog).
    let n = (idle_long - idle_short) / 100;
    assert_eq!((idle_long - idle_short) % 100, 0);
    let woke = idle_short - n * 100;
    assert!(
        (first_cycle_at_or_after(HZ, 20_000_000)..now).contains(&woke),
        "woken at cycle {woke}, {n} jobs since"
    );
}
