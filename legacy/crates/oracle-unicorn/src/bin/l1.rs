//! `l1`: L1 vector generator and oracle regression check (see `sim_harness::l1::cli`).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = sim_harness::l1::cli::run(
        &args,
        &mut oracle_unicorn::l1::oracles,
        &mut std::io::stdout(),
    );
    std::process::exit(code);
}
