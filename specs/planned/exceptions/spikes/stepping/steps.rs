//! Study: `steps <ELF> <N> <stops>`.
use sim::time::Instant;
use sim_engine::__private::stats;
use sim_model_cortex_m::CortexM;
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::testing::{CpuOnly, machine};

#[path = "shared/halt.rs"]
mod halt;
use halt::halted_at;

#[inline(never)]
fn window(core: &mut CortexM, n: u64, stops: u64) -> u64 {
    let end = core.cycles().get() + n * stops;
    let mut k = 0;
    let check = std::env::var_os("SIM_CHECK").is_some();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    while core.cycles().get() < end && core.stop().is_none() {
        core.run_until(Instant::from_ps((core.cycles().get() + n) * 6250));
        k += 1;
        if check {
            for b in format!("{:?} {:?}", core.cycles(), core.state()).bytes() {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    if check {
        println!("hash {hash:x}");
    }
    k
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (n, stops): (u64, u64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let bytes = std::fs::read(&a[1]).unwrap();
    let (mut core, _) = machine::<CpuOnly>(&bytes).unwrap();
    core.run_until(Instant::from_ps(u64::MAX / 2));
    assert_eq!(halted_at(&core), Some(1));
    core.resume(core.state().pc + 2).unwrap();
    // warm-up: unstopped, then stopped, so that code is compiled
    core.run_until(Instant::from_ps((core.cycles().get() + 2_000_000) * 6250));
    window(&mut core, n, stops.min(1000));
    let s0 = format!("{:?}", stats(translator(&core)));
    let c0 = core.cycles().get();
    let t = std::time::Instant::now();
    let k = measured(&mut core, n, stops);
    println!("ns {}", t.elapsed().as_nanos() as u64 / k);
    let y = translator(&core).step_blocks;
    let c = sim_engine::__private::code_range(translator(&core));
    println!("step {y:?} code {}", c.end - c.start);
    println!("stops {k} cycles {} before {s0} after {:?}", core.cycles().get() - c0, stats(translator(&core)));
}

#[inline(never)]
fn measured(core: &mut CortexM, n: u64, stops: u64) -> u64 {
    window(core, n, stops)
}
