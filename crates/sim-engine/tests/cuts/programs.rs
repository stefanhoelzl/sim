//! What the flag and carry tests (flags.rs, carry.rs) share: the fields of a draw's bits, the start values, the
//! architecture at a cycle a class, and the property, that a program stops at each boundary, goes on from each, and
//! faults as the run at block cap 1 does.

use core::num::NonZeroUsize;

use sim::CoreState;
use sim::memory::{Bus, BusFault, Chip, Transfer, Width};
use sim::time::{CycleAt, Cycles1, Instant};
use sim_arch_armv8m::__private::with_block_cap;
use sim_arch_armv8m::Stop;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};
use sim_engine::__private::{stats, write};
use sim_engine::Translator;
use sim_model_cortex_m::unpredictable::m33;
use sim_vectors::rng::Rng;

use crate::cases::{Clocked, difference, translator};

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

/// The architecture with blocks of at most `cap` instructions and a cost of one cycle for every class.
pub(crate) fn arch(cap: usize) -> Armv8m {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let arch = Armv8m::new(config, |_| Cycles1::ONE)
        .expect("the Armv8m configuration is valid")
        .with_unpredictable(m33);
    with_block_cap(
        arch,
        NonZeroUsize::new(cap).expect("a block cap of at least 1"),
    )
    .expect("the block cap is valid")
}

/// The base and the bytes of each window of a chip that a program may write.
pub(crate) type Windows<C> = fn(&Bus<C>) -> Vec<(u32, &[u8])>;

/// What the programs' sides do to a core beside a run.
impl<C: Chip> Clocked<C> {
    /// Puts `arch` in the place of the architecture's value in the core, with the core's state.
    fn set_arch(&mut self, mut arch: Armv8m) {
        *arch.state_mut() = *self.state();
        *self.arch_mut() = arch;
    }

    /// The core's write of `value` in `transfer` from Rust, at the instant of the cycles it ran.
    fn write(&mut self, transfer: Transfer, value: u32) -> Result<(), BusFault> {
        let at = self.instant();
        write(&mut self.bus, transfer, value, at)
    }

    /// The instant of the cycles the core ran; past the instants' range, the last instant.
    fn instant(&self) -> Instant {
        self.clock.edge(self.now).unwrap_or(Instant::MAX)
    }
}

/// A translator and the core it runs every run on, whose chip keeps the key of its code over them: a clone of a start's
/// chip would take a fresh key and flush the translator's blocks (specs/architecture/memory.md, "Code tracking").
struct Side<C: Chip> {
    translator: Translator<Armv8m, C>,
    core: Clocked<C>,
    windows: Windows<C>,
}

impl<C: Chip> Side<C> {
    /// The side whose core is `start` with the architecture `arch`.
    fn new(start: &Clocked<C>, arch: Armv8m, windows: Windows<C>) -> Self {
        let mut core = start.clone();
        core.set_arch(arch);
        Self {
            translator: translator(),
            core,
            windows,
        }
    }

    /// Writes the bytes of the chip's windows that differ from `start`'s, byte by byte, which no mark covers, so that its
    /// key stays; the chip's memory is then `start`'s.
    fn write_back(&mut self, start: &Bus<C>) {
        let writes: Vec<(u32, u8)> = (self.windows)(self.core.bus())
            .into_iter()
            .zip((self.windows)(start))
            .filter(|((_, ours), (_, theirs))| ours != theirs)
            .flat_map(|((base, ours), (_, theirs))| (base..).zip(ours.iter().zip(theirs)))
            .filter(|(_, (a, b))| a != b)
            .map(|(addr, (_, &byte))| (addr, byte))
            .collect();
        for (addr, byte) in writes {
            let transfer = Transfer::new(addr, Width::W8).expect("a byte transfer is aligned");
            self.core
                .write(transfer, u32::from(byte))
                .expect("the byte of a window writes back");
        }
        assert!(self.core.bus() == start, "the chip's memory is the start's");
    }

    /// A run of `start` to `deadline`, at this side's architecture and on its chip.
    fn run(&mut self, start: &Clocked<C>, deadline: u64) -> CoreState<Stop> {
        self.write_back(start.bus());
        *self.core.state_mut() = *start.state();
        (self.core.clock, self.core.now) = (start.clock, start.now);
        self.core.run(&mut self.translator, CycleAt::new(deadline))
    }
}

/// Runs `start` on the first of the sides and, at cap 1, on the other to `deadline`, and compares their cores.
fn compare<C: Chip>(
    [ours, theirs]: &mut [Side<C>; 2],
    start: &Clocked<C>,
    deadline: u64,
) -> Result<CoreState<Stop>, String> {
    let end = ours.run(start, deadline);
    let expected_end = theirs.run(start, deadline);
    if end != expected_end {
        return Err(format!(
            "to {deadline}: end {end:?}, at cap 1 {expected_end:?}"
        ));
    }
    difference(&ours.core, &theirs.core).map_or(Ok(end), |d| Err(format!("to {deadline}: {d}")))
}

/// Each stop of `start`, a program of `halfwords` halfwords at block cap 48 whose chip's writable windows are `windows`,
/// and each stop after a resume at each stop, the flags there as they were or the bits of `altered`, as the run at
/// block cap 1 stops; every run's blocks stay compiled for the next.
pub(crate) fn stops_and_resumes<C: Chip>(
    start: &Clocked<C>,
    halfwords: usize,
    altered: Option<u32>,
    windows: Windows<C>,
) -> Result<(), String> {
    // Each instruction costs a cycle, and so does each refill.
    let last = u64::try_from(halfwords).expect("the count of halfwords fits a u64") + 2;
    let mut sides = [start.arch().clone(), arch(1)].map(|arch| Side::new(start, arch, windows));
    for first in 0..=last {
        if compare(&mut sides, start, first)? != CoreState::Running {
            break;
        }
        let mut stopped = sides[0].core.clone();
        if let Some(flags) = altered {
            set_flags(stopped.state_mut(), flags);
        }
        for deadline in first + 1..=last {
            compare(&mut sides, &stopped, deadline)?;
        }
    }
    let flushes = sides.each_ref().map(|side| stats(&side.translator).flushes);
    assert_eq!(flushes, [0; 2]);
    Ok(())
}
