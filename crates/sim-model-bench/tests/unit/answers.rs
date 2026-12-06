//! The bench machine's answers to a write (specs/planned/memory-access/code-tracking.md, "Tests that decide done"): a
//! bench block accepts every word write it takes, as a register that changes with it.

use sim::memory::{Access, Chip, Width, WriteResponse};
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::TestMachine;

use crate::{AT, BLOCKS};

/// A word write at each block's base answers `Accepted`.
#[test]
fn a_bench_block_accepts_a_write() {
    let mut machine = BenchMachine::reset();
    for base in BLOCKS {
        let target = BenchMachine::TARGETS
            .iter()
            .find(|t| t.base == base)
            .unwrap();
        let written = (target.write)(&mut machine, Access::new(0, Width::W32, AT), 1);
        assert_eq!(written, Ok(WriteResponse::Accepted), "{base:#x}");
    }
}
