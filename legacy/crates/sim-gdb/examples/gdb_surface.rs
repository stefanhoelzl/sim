//! Prints [`sim_gdb::surface`]: the `qSupported` reply on the first line, then the target description. A review
//! compares this output between two trees. An example, so `cargo build` does not build it.

fn main() {
    print!("{}", sim_gdb::surface());
}
