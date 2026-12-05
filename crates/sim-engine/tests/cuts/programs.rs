//! What the flag and carry tests (flags.rs, carry.rs) share: the fields of a draw's bits, the start values, the ISA at a
//! cycle a class, and the property, that a program stops at each boundary, goes on from each, and faults as the run at
//! block cap 1 does.

use core::num::NonZeroUsize;

use sim::time::{CycleAt, Cycles1};
use sim::{Core, RunEnd};
use sim_engine::Translator;
use sim_isa_armv8m::__private::with_block_cap;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};
use sim_model_cortex_m::unpredictable::m33;
use sim_vectors::rng::Rng;

use crate::cases::{difference, translator};

/// The bytes of the RAM and of the region beside it.
pub(crate) const SIZE: u32 = 0x80;

/// An address outside every region.
pub(crate) const UNMAPPED: u32 = 0x4000_0000;

/// `B .` (T2, §C2.4.19), which ends a program.
pub(crate) const B_SELF: u16 = 0xE7FE;

/// `MOV r0, r0` (T1, §C2.4.120): the filler that completes an IT block.
pub(crate) const FILLER: u16 = 0x4600;

/// The bits of a draw from `at` on, `width` of them, at most 8.
pub(crate) fn field(bits: u32, at: u32, width: u32) -> u16 {
    u16::from((bits >> at).to_le_bytes()[0] & (u8::MAX >> (8 - width)))
}

/// A data register, R0 to R5, from the bits at `at`.
pub(crate) fn low(bits: u32, at: u32) -> u16 {
    field(bits, at, 3) % 6
}

/// The values that tell the cases of the flags and the carry apart.
const EDGES: [u32; 7] = [0, 1, 2, 31, 0x7FFF_FFFF, 0x8000_0000, u32::MAX];

/// A value drawn from `rng`: one of [`EDGES`] or any, each in half the draws.
pub(crate) fn value(rng: &mut Rng) -> u32 {
    if rng.chance(50) {
        rng.pick(&EDGES)
    } else {
        rng.next_u32()
    }
}

/// The flags N, Z, C, V of `state` as the bits of `flags`.
pub(crate) fn set_flags(state: &mut Armv8mState, flags: u32) {
    let fields = [&mut state.n, &mut state.z, &mut state.c, &mut state.v];
    for (field, i) in fields.into_iter().zip(0..) {
        *field = flags >> i & 1;
    }
}

/// The ISA with blocks of at most `cap` instructions and a cost of one cycle for every class.
pub(crate) fn isa(cap: usize) -> Armv8m {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let isa = Armv8m::new(config, |_| Cycles1::ONE)
        .unwrap()
        .with_unpredictable(m33);
    with_block_cap(isa, NonZeroUsize::new(cap).unwrap()).unwrap()
}

/// A run of `start` to `deadline`.
fn run(
    translator: &mut Translator<Armv8m>,
    start: &Core<Armv8m>,
    deadline: u64,
) -> (Core<Armv8m>, RunEnd) {
    let mut core = start.clone();
    core.budget.set_deadline(CycleAt::new(deadline));
    let end = translator.run(&mut core);
    (core, end)
}

/// Runs `start` on the first of the translators and `reference`, the same core at cap 1, on the other to `deadline`, and
/// compares them.
fn compare(
    [ours, theirs]: &mut [Translator<Armv8m>; 2],
    [start, reference]: [&Core<Armv8m>; 2],
    deadline: u64,
) -> Result<(Core<Armv8m>, RunEnd), String> {
    let (core, end) = run(ours, start, deadline);
    let (expected, expected_end) = run(theirs, reference, deadline);
    if end != expected_end {
        return Err(format!(
            "to {deadline}: end {end:?}, at cap 1 {expected_end:?}"
        ));
    }
    difference(&core, &expected).map_or(Ok((core, end)), |d| Err(format!("to {deadline}: {d}")))
}

/// Each stop of `start`, a program of `halfwords` halfwords at block cap 48, and each stop after a resume at each stop,
/// the flags there as they were or the bits of `altered`, as the run at block cap 1 stops.
pub(crate) fn stops_and_resumes(
    start: &Core<Armv8m>,
    halfwords: usize,
    altered: Option<u32>,
) -> Result<(), String> {
    // Each instruction costs a cycle, and so does each refill.
    let last = u64::try_from(halfwords).unwrap() + 2;
    let mut translators = [translator(), translator()];
    let at_cap_1 = |core: &Core<Armv8m>| Core {
        isa: isa(1),
        ..core.clone()
    };
    for first in 0..=last {
        let reference = at_cap_1(start);
        let (mut stopped, end) = compare(&mut translators, [start, &reference], first)?;
        if end != RunEnd::BudgetSpent {
            break;
        }
        if let Some(flags) = altered {
            set_flags(&mut stopped.state, flags);
        }
        let reference = at_cap_1(&stopped);
        for deadline in first + 1..=last {
            compare(&mut translators, [&stopped, &reference], deadline)?;
        }
    }
    Ok(())
}
