//! The binary of the vector generator's native steps (`./x vectors inputs|expect|list`).

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

use std::io::Write as _;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::io::stdout().lock();
    let code = sim_vectors::cli::run(&args, &mut out);
    let _ = out.flush();
    std::process::exit(code);
}
