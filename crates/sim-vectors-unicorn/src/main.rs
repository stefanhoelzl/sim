//! `sim-vectors`, which `./x vectors` runs: the commands of `sim_vectors::cli` on Unicorn and QEMU.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = sim_vectors::cli::run(
        &args,
        &mut sim_vectors_unicorn::oracles,
        &mut std::io::stdout(),
    );
    std::process::exit(code);
}
