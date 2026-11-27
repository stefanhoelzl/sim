//! The Armv8-M instruction set: the T32 instructions of Armv8-M Mainline with the DSP extension, integer only,
//! without the Security Extension (DDI0553 rB.z), decoded and lowered to the IR of `sim`, with the architecture's
//! registers as the slots of a `CoreState` (specs/planned/cortex-m-core/armv8m-isa.md). Its described instructions
//! also translate straight into x86-64: [`Armv8m`] implements `sim::Translate` for the translator of `sim-engine`
//! (specs/planned/handler-tier/translator.md).
//!
//! ```
//! use sim::memory::{Access, AddressSpaceBuilder};
//! use sim::time::{CycleAt, Cycles1};
//! use sim::{Core, CoreState, CycleBudget, Executor, RunEnd};
//! use sim_engine_interpreter::Interpreter;
//! use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mSlot, PriorityBits};
//!
//! let priority_bits = PriorityBits::Four;
//! let isa = Armv8m::new(Armv8mConfig { priority_bits, dsp: true }, |_| Cycles1::ONE)?;
//! // MOVS r0, #42; ADDS r0, #1
//! let code = [0x202A_u16, 0x3001].iter().flat_map(|h| h.to_le_bytes()).collect();
//! let mut builder = AddressSpaceBuilder::new();
//! builder.region(0, Access::ReadOnly, code)?;
//! let address_space = builder.build();
//! let mut state = CoreState::new();
//! state[Armv8mSlot::T] = 1;
//! let mut core = Core { isa, state, address_space, budget: CycleBudget::new(CycleAt::new(2)) };
//! assert_eq!(Interpreter::new().run(&mut core), RunEnd::BudgetSpent);
//! assert_eq!((core.state.pc(), core.state[Armv8mSlot::R0]), (4, 43));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![deny(unsafe_code)]

mod costs;
mod decode;
pub mod descriptions;
mod instr;
mod it;
mod lower;
mod reset;
mod slots;
mod translate;
mod unpredictable;

pub use costs::{CostClass, RefillTooLarge};
pub use slots::{
    Armv8mSlot, Exception, ExecutionState, InvalidSlotValue, StatusRegister, Syndrome,
};
pub use unpredictable::{Resolution, Resolutions, Unpredictable};

use core::convert::Infallible;

use sim::ir::{Header, Label, Unit, UnitBuilder};
use sim::memory::{Code, Fault, Width};
use sim::time::Cycles1;
use sim::{CoreState, Isa};

use costs::Costs;
use instr::Instr;
use it::ItState;
use lower::{Ctx, Flow};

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

/// The options of the architecture this ISA implements. The FPU, the Security Extension, and the MPU come with their
/// features.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Armv8mConfig {
    /// The implemented priority bits, which BASEPRI keeps.
    pub priority_bits: PriorityBits,
    /// Whether the DSP extension is present: without it, its encodings are UNDEFINED [DDI0553 rB.z §C1.3.3 p.463
    /// RPCJZ]. The translator reads it; the interpreter runs the extension whatever it says.
    pub dsp: bool,
}

/// The Armv8-M instruction set with its options and the cycles of its cost classes.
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
}

impl Armv8m {
    /// The ISA of `config`; `cost` gives the cycles of each class, tabulated once here. Until
    /// [`Armv8m::with_unpredictable`], every UNPREDICTABLE case raises UNDEFINSTR after its condition test.
    ///
    /// # Errors
    /// [`RefillTooLarge`] if the refill's cycles don't fit one charge of the IR, a `u32`.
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
        })
    }

    /// The ISA whose translated instructions resolve their UNPREDICTABLE cases by `resolutions`: the core model's
    /// table.
    #[must_use]
    pub const fn with_unpredictable(mut self, resolutions: Resolutions) -> Self {
        self.resolutions = resolutions;
        self
    }

    fn header(&self, addr: u32, decoded: Decoded) -> Header {
        Header {
            addr,
            len: decoded.len,
            cost: self.costs.of(lower::class(decoded.instr)),
        }
    }

    fn ctx<'c, 'u>(
        &'c self,
        addr: u32,
        len: u32,
        itstate: ItState,
        labels: &'c [(u32, Label<'u>)],
    ) -> Ctx<'c, 'u> {
        Ctx {
            addr,
            len,
            itstate,
            costs: &self.costs,
            basepri_mask: self.basepri_mask,
            labels,
        }
    }

    /// Lowers the unit's first instruction, `first` at `start` (its address and ITSTATE), then the ones that follow
    /// while the unit goes on.
    fn fill<'u>(
        &self,
        u: &mut UnitBuilder<'u, Armv8mSlot>,
        code: &impl Code,
        (start, itstate): (u32, ItState),
        (label, first): (Label<'u>, Decoded),
    ) {
        let mut labels = vec![(start, label)];
        let (mut label, mut addr, mut decoded) = (label, start, first);
        loop {
            let ctx = self.ctx(addr, decoded.len, itstate, &labels);
            let flow = u.define(label, |i| lower::lower(i, &ctx, decoded.instr));
            let it = matches!(decoded.instr, Instr::It { .. });
            if flow == Flow::Leaves || it || itstate.in_block() {
                return;
            }
            addr = addr.wrapping_add(decoded.len);
            let Some(next) = self.declare(u, code, addr, itstate) else {
                return;
            };
            (label, decoded) = next;
            labels.push((addr, label));
        }
    }

    /// Fetches, decodes, and declares the instruction at `addr`; `None` if its fetch faults or the unit is full.
    fn declare<'u>(
        &self,
        u: &mut UnitBuilder<'u, Armv8mSlot>,
        code: &impl Code,
        addr: u32,
        itstate: ItState,
    ) -> Option<(Label<'u>, Decoded)> {
        let decoded = fetch(code, addr, itstate).ok()?;
        let label = u.declare(self.header(addr, decoded)).ok()?;
        Some((label, decoded))
    }

    /// The unit of one instruction that raises INVSTATE: what any instruction does under EPSR.T 0.
    fn invalid_state(&self, key: TranslationKey) -> Unit<Armv8mSlot> {
        let header = Header {
            addr: key.pc,
            len: 2,
            cost: self.costs.of(CostClass::Exception),
        };
        let Ok(unit) = Unit::build(header, |u, label| {
            let ctx = self.ctx(key.pc, 2, ItState::new(key.itstate), &[]);
            u.define(label, |i| lower::invalid_state(i, &ctx));
            Ok::<(), Infallible>(())
        });
        unit
    }
}

/// An instruction and its length in bytes.
#[derive(Clone, Copy, Debug)]
struct Decoded {
    instr: Instr,
    len: u32,
}

/// Fetches and decodes the instruction at `pc`.
fn fetch(code: &impl Code, pc: u32, itstate: ItState) -> Result<Decoded, Fault> {
    let halfword = |addr| {
        code.fetch(addr, Width::W16).map(|h| {
            let [low, high, ..] = h.to_le_bytes();
            u16::from_le_bytes([low, high])
        })
    };
    let hw1 = halfword(pc)?;
    if decode::is_wide(hw1) {
        let hw2 = halfword(pc.wrapping_add(2))?;
        Ok(Decoded {
            instr: decode::decode(hw1, Some(hw2), itstate),
            len: 4,
        })
    } else {
        Ok(Decoded {
            instr: decode::decode(hw1, None, itstate),
            len: 2,
        })
    }
}

/// The DDI0553 name of the instruction today's decoder decodes `hw1` (and `hw2`, for a 32-bit instruction) to, if
/// [`descriptions`] describes it: the L1 runner's choice of the vectors the descriptions run, so that a vector of an
/// undescribed instruction that the new tables decode as a described one stays out. It goes with the decoder.
#[doc(hidden)]
#[must_use]
pub fn described_by_todays_decoder(hw1: u16, hw2: Option<u16>) -> Option<&'static str> {
    match (decode::decode(hw1, hw2, ItState::new(0)), hw2) {
        // The hints today's decoder runs as NOPs, told apart by their words: NOP, YIELD, CSDB, and the reserved
        // ones [DDI0553 rB.z §C2.2.9.4 p.486, §C2.3.4.1 p.511].
        (Instr::Hint(instr::Hint::Nop), None) => Some(match (hw1 >> 4) & 0xF {
            0 => "NOP",
            1 => "YIELD",
            _ => "Reserved hint",
        }),
        (Instr::Hint(instr::Hint::Nop), Some(hw2)) if hw1 & 0xFFF0 == 0xF3A0 => {
            Some(match hw2 & 0xFF {
                0 => "NOP",
                1 => "YIELD",
                0x14 => "CSDB",
                _ => "Reserved hint",
            })
        }
        // The barriers, by `opc` and `option` [DDI0553 rB.z §C2.3.4.2 p.512].
        (Instr::Barrier, Some(hw2)) => Some(match ((hw2 >> 4) & 0xF, hw2 & 0xF) {
            (0b0100, 0b0000) => "SSBB",
            (0b0100, 0b0100) => "PSSBB",
            (0b0100, _) => "DSB",
            (0b0101, _) => "DMB",
            _ => "ISB",
        }),
        // UDF T1 and T2 [DDI0553 rB.z §C2.4.259 p.971]; an UNDEFINED or UNPREDICTABLE encoding is `Undefined` too.
        (Instr::Undefined, None) if hw1 & 0xFF00 == 0xDE00 => Some("UDF"),
        (Instr::Undefined, Some(hw2)) if hw1 & 0xFFF0 == 0xF7F0 && hw2 & 0xF000 == 0xA000 => {
            Some("UDF")
        }
        // The memory hints: byte and halfword loads into the pc [DDI0553 rB.z §C2.3.7 p.516-522].
        (Instr::Hint(instr::Hint::Nop), Some(hw2)) if hw1 >> 9 == 0b111_1100 => {
            Some(memory_hint(hw1, hw2))
        }
        // BKPT [DDI0553 rB.z §C2.4.25 p.579], which has no L1 vector either.
        (Instr::Bkpt, _) => Some("BKPT"),
        (instr, _) => instr.described(),
    }
}

/// The name of the memory hint `hw1:hw2` [DDI0553 rB.z §C2.3.7 p.516-522]: an unsigned load's shape is PLD, a
/// signed byte's PLI, a signed halfword's a reserved hint; `Rn` 15 the literal form, `hw1[7]` 0 with `hw2[11:6]` 0
/// the register one.
const fn memory_hint(hw1: u16, hw2: u16) -> &'static str {
    let literal = hw1 & 0xF == 0xF;
    let register = !literal && hw1 & 0x80 == 0 && hw2 & 0x0FC0 == 0;
    match (hw1 & 0x100 != 0, hw1 & 0x20 != 0) {
        (true, true) => "Reserved hint",
        (true, false) if register => "PLI (register)",
        (true, false) => "PLI (immediate, literal)",
        (false, _) if literal => "PLD (literal)",
        (false, _) if register => "PLD, PLDW (register)",
        (false, _) => "PLD, PLDW (immediate)",
    }
}

/// What decoding depends on: the pc, ITSTATE, and EPSR.T.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TranslationKey {
    pc: u32,
    itstate: u8,
    thumb: bool,
}

impl Isa for Armv8m {
    type Slot = Armv8mSlot;
    type TranslationKey = TranslationKey;
    type CostClass = CostClass;

    fn translation_key(state: &CoreState<Armv8mSlot>) -> TranslationKey {
        TranslationKey {
            pc: state.pc(),
            itstate: state[Armv8mSlot::ItState].to_le_bytes()[0],
            thumb: state[Armv8mSlot::T] & 1 == 1,
        }
    }

    /// The instructions from the key's pc on, until one that leaves the unit, one that changes ITSTATE (IT and every
    /// instruction of an IT block: ITSTATE is part of the key), one whose fetch faults, or a full unit. A direct
    /// branch to an instruction of the unit stays inside it.
    fn translate(&self, code: &impl Code, key: TranslationKey) -> Result<Unit<Armv8mSlot>, Fault> {
        if !key.thumb {
            return Ok(self.invalid_state(key));
        }
        let itstate = ItState::new(key.itstate);
        let first = fetch(code, key.pc, itstate)?;
        let Ok(unit) = Unit::build(self.header(key.pc, first), |u, label| {
            self.fill(u, code, (key.pc, itstate), (label, first));
            Ok::<(), Infallible>(())
        });
        Ok(unit)
    }
}

/// What only the tests use. Not for a core model.
#[doc(hidden)]
pub mod __private {
    use core::num::NonZeroUsize;

    use crate::Armv8m;

    /// `isa` with translated blocks of at most `cap` instructions: the test seam that runs an instruction as a block
    /// of its own (the L1 vectors) and cuts blocks inside IT blocks.
    #[must_use]
    pub const fn with_block_cap(mut isa: Armv8m, cap: NonZeroUsize) -> Armv8m {
        isa.cap = cap.get();
        isa
    }
}
