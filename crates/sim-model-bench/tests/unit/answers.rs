//! The bench machine's answers to a write (specs/planned/memory-access/code-tracking.md at 53b89502d, "Tests that
//! decide done"): a bench block accepts every word write it takes, as a register that changes with it.

use sim::memory::{Access, Bus, Chip, Transfer, View, Width};
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::TestMachine;

use crate::{AT, BLOCKS};

/// The bases of the slots 0 to 4, whose peripherals have no model: a write schedules nothing.
const WITHOUT_MODEL: &[u32] = BLOCKS.split_at(5).0;

/// A word write at each block's base answers `Ok(())`.
#[test]
fn a_bench_block_accepts_a_write() {
    let mut machine = BenchMachine::reset(crate::CLOCK);
    for &base in WITHOUT_MODEL {
        let target = BenchMachine::TARGETS
            .iter()
            .find(|t| t.base == base)
            .expect("each block is a target of the bench machine");
        let access = Access::new(0, Width::W32, AT);
        let written = (target.write)(&mut machine, &mut View::of(&mut []), access, 1);
        assert_eq!(written, Ok(()), "{base:#x}");
    }
}

/// Through the bus, a word write at each block's base answers `None`, as at df1c8ae8a, where a target without `peek`
/// answered `None`: a block backs no byte and stores none, so nothing translated changed; a read answers no change.
#[test]
fn a_bench_block_s_write_through_the_bus_answers_none() {
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(crate::CLOCK));
    for &base in WITHOUT_MODEL {
        let transfer = Transfer::new(base, Width::W32).expect("the block's base is word-aligned");
        assert_eq!(bus.write(transfer, 1, || AT), Ok(None), "{base:#x}");
        let (_, change) = bus.read(transfer, || AT).expect("the block answers a read");
        assert_eq!(change, None, "{base:#x}");
    }
}
