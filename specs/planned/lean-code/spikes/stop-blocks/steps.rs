//! `steps <ELF> <N> [stops]`: runs to BKPT #0, stopping every N cycles (0: never); at most `stops` stops, then on
//! without a stop. With SIM_GUEST, writes the guest addresses of each block to that file.
//! Prints the counts and the thread's CPU time.
use std::process::ExitCode;

use sim::time::Instant;
use sim_engine::__private::{code_range, guest, stats, study};
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::testing::cpu_only;

#[path = "shared/halt.rs"]
mod halt;
use halt::halted_at;

const BOUND: Instant = Instant::from_ps(u64::MAX / 2);

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().collect();
    let (n, limit): (u64, u64) = (
        a[2].parse().unwrap(),
        a.get(3).map_or(u64::MAX, |s| s.parse().unwrap()),
    );
    let bytes = std::fs::read(&a[1]).unwrap();
    let (mut core, _) = cpu_only(&bytes).unwrap();
    let mut stops = 0_u64;
    let wall = std::time::Instant::now();
    loop {
        match halted_at(&core) {
            Some(1 | 2) => core.resume(core.state().pc + 2).unwrap(),
            Some(_) => break,
            None => {}
        }
        if n == 0 || stops >= limit {
            core.run_until(BOUND);
        } else {
            core.run_until(Instant::from_ps((core.cycles().get() + n) * 6250));
            stops += 1;
        }
    }
    let t = wall.elapsed().as_nanos();
    let s = stats(translator(&core));
    let y = study(translator(&core));
    let code = code_range(translator(&core));
    println!(
        "n {n} cycles {} stops {stops} blocks {} entries {} patches {} flushes {} code {} instructions {} tries {} once {} resumes {} lost {} pairs {} pairbytes {} pairaligned {} pairmax {} ns {t}",
        core.cycles().get(),
        s.blocks,
        s.entries,
        s.patches,
        s.flushes,
        code.end - code.start,
        y.instructions,
        y.tries,
        y.once,
        y.resumes,
        y.lost,
        y.pairs.len(),
        y.pairs.values().sum::<usize>(),
        y.pairs.values().map(|b| b.next_multiple_of(16)).sum::<usize>(),
        y.pairs.values().max().copied().unwrap_or(0)
    );
    if let Some(path) = std::env::var_os("SIM_GUEST") {
        let lines: Vec<String> = guest(translator(&core))
            .iter()
            .map(|pcs| pcs.iter().map(|pc| format!("{pc:x}")).collect::<Vec<_>>().join(" "))
            .collect();
        std::fs::write(path, lines.join("\n")).unwrap();
    }
    ExitCode::SUCCESS
}
