//! Study (specs/planned/exceptions/spikes/stepping.md): `steps <ELF> <N> <stops>`. Runs to `BKPT #1`, warms up, then
//! runs `stops` runs of `N` cycles each, in `measured`, which callgrind's `--toggle-collect` counts alone. With
//! `SIM_CHECK` set it runs from `BKPT #1` to the core's next stop in runs of `N` cycles, no warm-up, and prints the
//! FNV-1a hash of the cycles and the state after each run. `SIM_STEP` chooses the engine's mode.

use sim::time::Instant;
use sim_engine::__private::{code_range, stats, step_blocks};
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::{CpuOnly, TestMachine, machine};
use sim_model_cortex_m::CortexM;
use sim_model_cortex_m::__private::translator;

#[path = "shared/halt.rs"]
mod halt;
use halt::{halted_at, resume_past};

/// The period of the test machines' 160 MHz clock.
const PS: u64 = 6250;

/// Runs of `n` cycles until `stops` of them ran or the core stopped; the runs, and the hash of the state after each.
#[inline(never)]
fn window<M: TestMachine>(core: &mut CortexM<M>, n: u64, stops: u64, check: bool) -> (u64, u64) {
    let end = core.cycles().get().saturating_add(n.saturating_mul(stops));
    let (mut k, mut hash) = (0, 0xcbf2_9ce4_8422_2325_u64);
    while core.cycles().get() < end && core.stop().is_none() {
        core.run_until(Instant::from_ps((core.cycles().get() + n) * PS));
        k += 1;
        if check {
            for b in format!("{:?} {:?}", core.cycles(), core.state()).bytes() {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    (k, hash)
}

#[inline(never)]
fn measured<M: TestMachine>(core: &mut CortexM<M>, n: u64, stops: u64) -> u64 {
    window(core, n, stops, false).0
}

fn main() {
    if std::env::var("SIM_MACHINE").is_ok_and(|m| m == "bench") {
        steps::<BenchMachine>();
    } else {
        steps::<CpuOnly>();
    }
}

fn steps<M: TestMachine>() {
    let a: Vec<String> = std::env::args().collect();
    let (n, stops): (u64, u64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let bytes = std::fs::read(&a[1]).unwrap();
    let (mut core, _) = machine::<M>(&bytes).unwrap();
    core.run_until(Instant::from_ps(u64::MAX / 2));
    assert_eq!(halted_at(&core), Some(1));
    resume_past(&mut core).unwrap();
    if std::env::var_os("SIM_CHECK").is_some() {
        let (k, hash) = window(&mut core, n, u64::MAX, true);
        println!("stops {k} cycles {} halted {:?} hash {hash:x}", core.cycles().get(), halted_at(&core));
        return;
    }
    // The warm-up: unstopped, then stopped, so that the code is compiled.
    core.run_until(Instant::from_ps((core.cycles().get() + 2_000_000) * PS));
    window(&mut core, n, stops.min(1000), false);
    let s0 = format!("{:?}", stats(translator(&core)));
    let c0 = core.cycles().get();
    let t = std::time::Instant::now();
    let k = measured(&mut core, n, stops);
    println!("ns {}", t.elapsed().as_nanos() as u64 / k.max(1));
    let c = code_range(translator(&core));
    println!("step {:?} code {}", step_blocks(translator(&core)), c.end - c.start);
    println!("stops {k} cycles {} before {s0} after {:?}", core.cycles().get() - c0, stats(translator(&core)));
}
