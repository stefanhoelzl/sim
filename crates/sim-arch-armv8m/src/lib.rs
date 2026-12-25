//! The Armv8-M architecture (DDI0553 rB.z), Mainline without the Security Extension: its instruction set, the T32
//! instructions with the DSP extension and, with an FPU ([`Fpu`]), its FP instructions of
//! single precision; its registers, the
//! fields of [`Armv8mState`]; and its exception
//! model, with those of its registers that are built. Its instructions are described once each (`sim::desc`) and
//! translate straight into x86-64: [`Armv8m`] implements `sim::Translate` for the translator of `sim-engine`
//! (specs/architecture/translator.md).
//!
//! ```
//! use sim::memory::{Bus, Chip, Shape, Target};
//! use sim_model_bench::memory::Flash;
//! use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Cycles1, Freq, Instant};
//! use sim::{Budget, CoreState, Progress};
//! use sim_engine::{Core, TrackedBus, Translator};
//! use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits, Stop};
//!
//! let priority_bits = PriorityBits::Four;
//! let mut arch = Armv8m::new(Armv8mConfig { priority_bits, dsp: true }, |_| Cycles1::ONE)?;
//! // The vector table: the stack, then the reset handler at 8, Thumb; MOVS r0, #42; ADDS r0, #1; BKPT.
//! let mut flash: Vec<u8> = [0x100_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
//! flash.extend([0x202A_u16, 0x3001, 0xBE00, 0].iter().flat_map(|h| h.to_le_bytes()));
//! // A chip of one flash at 0 that holds them.
//! struct OneFlash;
//! impl Chip for OneFlash {
//!     type State = Flash<16>;
//!     const TARGETS: &'static [Target<Flash<16>>] = &[Target {
//!         base: 0,
//!         shape: Shape::of::<Flash<16>>(),
//!         read: |flash, view, access| sim::memory::read(flash, view, access),
//!         write: |flash, view, access, value| sim::memory::write(flash, view, access, value),
//!     }];
//! }
//! let mut bus = Bus::<OneFlash>::new(Flash);
//! bus.view_mut(0).expect("the flash has a view").copy_from_slice(&flash);
//! arch.reset(&bus, 0, true);
//! let mut core = Core::new(arch);
//! let mut bus = TrackedBus::new(bus);
//! let clock = Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0));
//! let budget = Budget { clock: CoreClock::new(clock), first: CycleAt::ZERO, cycles: CycleCount::new(100) };
//! let halted = CoreState::Stopped { stop: Stop::Halted, pc: 12 };
//! let progress = Translator::new()?.run(&mut core, &mut bus, budget);
//! assert_eq!(progress, Progress { cycles: CycleCount::new(3), core: halted });
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![deny(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

/// The item given, a `const fn`, an enum, or a struct written without its visibility: crate-private, but public behind
/// the `testing` seam (specs/architecture/exceptions.md, "Concepts").
macro_rules! seam_or_crate {
    ($(#[$attr:meta])* $kind:ident $($rest:tt)*) => {
        #[cfg(feature = "testing")]
        $(#[$attr])*
        pub $kind $($rest)*

        #[cfg(not(feature = "testing"))]
        $(#[$attr])*
        pub(crate) $kind $($rest)*
    };
}

mod costs;
pub mod descriptions;
mod exceptions;
pub mod facts;
pub mod fields;
mod fpu;
mod interrupts;
mod it;
mod memory_map;
mod reset;
mod scs;
mod softfloat;
mod state;
mod systick;
mod translate;
mod unpredictable;

pub use costs::{CostClass, RefillTooLarge};
#[cfg(feature = "testing")]
pub use fpu::FpState;
pub use fpu::Fpu;
#[cfg(feature = "testing")]
pub use interrupts::Interrupts;
#[cfg(not(feature = "testing"))]
use state::Exception;
pub use state::{Armv8mState, ExecutionState, InvalidStateValue, Stop};
#[cfg(feature = "testing")]
pub use state::{Exception, StackLimits, StatusRegister, Syndrome};
#[cfg(feature = "testing")]
pub use systick::SysTick;
pub use unpredictable::{Resolution, Resolutions, Unpredictable};

use sim::time::Cycles1;

use costs::Costs;
#[cfg(not(feature = "testing"))]
use fpu::FpState;

/// The number of implemented priority bits, 3 to 8.
///
/// With the Main Extension, 8 to 256 priority numbers [DDI0553 rB.z §B3.9 p.82 RGGCP]; the low bits of BASEPRI beyond them are RAZ/WI [DDI0553 rB.z §B3.13 p.94].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PriorityBits {
    /// 3 bits, 8 priority numbers.
    Three = 3,
    /// 4 bits, 16 priority numbers.
    Four = 4,
    /// 5 bits, 32 priority numbers.
    Five = 5,
    /// 6 bits, 64 priority numbers.
    Six = 6,
    /// 7 bits, 128 priority numbers.
    Seven = 7,
    /// 8 bits, 256 priority numbers.
    Eight = 8,
}

impl PriorityBits {
    /// `bits` implemented priority bits, if `bits` is 3 to 8.
    #[must_use]
    pub const fn new(bits: u8) -> Option<Self> {
        Some(match bits {
            3 => Self::Three,
            4 => Self::Four,
            5 => Self::Five,
            6 => Self::Six,
            7 => Self::Seven,
            8 => Self::Eight,
            _ => return None,
        })
    }

    /// The number of bits.
    #[must_use]
    pub const fn get(self) -> u8 {
        self as u8
    }
}

impl From<PriorityBits> for u8 {
    fn from(bits: PriorityBits) -> Self {
        bits.get()
    }
}

/// The options of Armv8-M that this crate implements, but the FPU, [`Armv8m::with_fpu`]'s. The Security Extension and
/// the MPU come with their features.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Armv8mConfig {
    /// The implemented priority bits, which BASEPRI and the priority fields of the SHPRs keep.
    pub priority_bits: PriorityBits,
    /// Whether the DSP extension is present: without it, its encodings are UNDEFINED, each one's decode beginning
    /// `if !HaveDSPExt() then UNDEFINED;` [DDI0553 rB.z §C2.4.138 p.785 to §C2.4.293 p.1010]. The translator reads it.
    pub dsp: bool,
}

/// The Armv8-M architecture with its options and the cycles of its cost classes.
#[derive(Clone, Debug)]
pub struct Armv8m {
    costs: Costs,
    /// The implemented bits of BASEPRI: its top `priority_bits` bits.
    basepri_mask: u32,
    /// The most instructions of a translated block.
    cap: usize,
    /// What the core does in each UNPREDICTABLE case, which the translator writes.
    resolutions: Resolutions,
    /// Whether the DSP extension is present, which the translator reads.
    dsp: bool,
    /// How many interrupts the core has.
    interrupts: u16,
    /// The core's state, which the translated code reads and writes in place.
    state: Armv8mState,
}

impl Armv8m {
    /// The architecture of `config`; `cost` gives the cycles of each class, tabulated once here. Until
    /// [`Armv8m::with_unpredictable`], every UNPREDICTABLE case raises UNDEFINSTR after its condition test.
    ///
    /// # Errors
    /// [`RefillTooLarge`] if the refill's cycles don't fit one charge of a block, at most 2^23 - 1
    /// (`sim::BlockCycles::MAX`).
    pub fn new(
        config: Armv8mConfig,
        cost: impl Fn(CostClass) -> Cycles1,
    ) -> Result<Self, RefillTooLarge> {
        let unimplemented = 8 - u32::from(config.priority_bits.get());
        Ok(Self {
            costs: Costs::new(cost)?,
            basepri_mask: (0xFF >> unimplemented) << unimplemented,
            cap: translate::BLOCK_CAP,
            resolutions: unpredictable::undefined,
            dsp: config.dsp,
            interrupts: 0,
            state: Armv8mState::ZERO,
        })
    }

    /// The state: the tests' seam, until the debug interface (specs/architecture/exceptions.md, "Concepts").
    #[cfg(feature = "testing")]
    #[must_use]
    pub const fn state(&self) -> &Armv8mState {
        &self.state
    }

    /// The state, to set it: the tests' seam, as [`Armv8m::state`]; in place of `Translate::state_mut`, which only the
    /// engine calls.
    #[cfg(feature = "testing")]
    pub const fn state_mut(&mut self) -> &mut Armv8mState {
        &mut self.state
    }

    /// The architecture whose translated instructions resolve their UNPREDICTABLE cases by `resolutions`: the core
    /// model's table.
    #[must_use]
    pub const fn with_unpredictable(mut self, resolutions: Resolutions) -> Self {
        self.resolutions = resolutions;
        self
    }

    /// The architecture with `fpu` as its FPU, its registers at their reset values; none without this call.
    #[must_use]
    pub const fn with_fpu(mut self, fpu: Fpu) -> Self {
        self.state.fp = FpState::new(fpu);
        self
    }

    /// The architecture with `count` interrupts, the exception numbers from 16 on, from the next reset
    /// ([`Armv8m::reset`]); none without this call. `None` above 496, the architecture's most [DDI0553 rB.z §B12.1
    /// p.293].
    #[must_use]
    pub fn with_interrupts(self, count: u16) -> Option<Self> {
        (count <= 496).then_some(Self {
            interrupts: count,
            ..self
        })
    }
}

/// What only the tests and the vector generator use: sim-vectors decides by `verdict` which words its plan
/// lets stand. Not for a core model.
#[doc(hidden)]
pub mod __private {
    use core::num::NonZeroUsize;

    pub use crate::translate::Verdict;

    use crate::Armv8m;
    use crate::it::ItState;
    use crate::translate::BLOCK_CAP;

    /// `arch` with translated blocks of at most `cap` instructions: the test seam that runs an instruction as a block
    /// of its own (the ISA vectors) and cuts blocks inside IT blocks.
    ///
    /// None for a cap above the default, 48: a block's lists are fixed arrays of that bound.
    #[must_use]
    pub fn with_block_cap(arch: Armv8m, cap: NonZeroUsize) -> Option<Armv8m> {
        let cap = cap.get();
        (cap <= BLOCK_CAP).then_some(Armv8m { cap, ..arch })
    }

    /// The translator's verdict on the word `halfwords` at `pc` and ITSTATE `itstate`, the second halfword ignored
    /// for a 16-bit encoding: the read-only seam of the decision by which the block code plans the word.
    #[must_use]
    pub fn verdict(arch: &Armv8m, halfwords: [u16; 2], pc: u32, itstate: u8) -> Verdict {
        arch.verdict(halfwords, pc, ItState::new(itstate))
    }
}
