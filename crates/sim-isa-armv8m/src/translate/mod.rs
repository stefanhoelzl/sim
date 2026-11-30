//! The translator's side of Armv8-M (specs/planned/handler-tier/translator.md): the block code, which decodes a block
//! through the descriptions' tables and writes it with the [`Emitter`], the static register map, and each
//! instruction's effects.
//!
//! ```text
//!  BlockKey ──► form: fetch, decode, effects, cost, ITSTATE ──► liveness (backward) ──► emit, in order ──► exit
//! ```
//!
//! A block runs from its key up to and including a branch or a pc write, at most the cap; an IT block stays inside
//! it, and a cut inside one carries ITSTATE in the next block's key. An instruction whose fetch faults ends the block
//! before it (or faults the block, if it is the first). The liveness pass gives each instruction the flags it writes
//! that a later one reads: all of them before a memory access, an exit, or inside an IT block, where an instruction
//! may leave the block.

/// The displacement from the state register (r14) of the field `$name` of [`Armv8mState`]: how the translator's code
/// names a field.
macro_rules! field {
    ($name:ident) => {
        ::sim::BlockOut::field(::core::mem::offset_of!($crate::Armv8mState, $name))
    };
}
pub(crate) use field;

mod effects;
mod emitter;
mod flags;
mod memory;
#[cfg(test)]
mod runs;
#[cfg(test)]
mod tests;

pub(crate) use effects::{Effects, Flags, Mark, Writes};
pub(crate) use emitter::{Emitter, FlagScope, Interworking, Offset, Rd};
pub(crate) use flags::{Carry, FlagKind, cond_reads};
pub(crate) use memory::{Base, Extend};

use core::mem::offset_of;

use sim::desc::__private::Translation;
use sim::desc::{Decode, Decoded, Isa as _};
use sim::memory::{Code, Fault, Width};
use sim::{BlockKey, BlockOut, Layout, MapReg, Translate};

use crate::descriptions::{DESCRIBED, TABLES};
use crate::it::ItState;
use crate::{Armv8m, Armv8mState, CostClass, Resolution, Unpredictable};

/// A decoded instance as the block code sees it.
pub(crate) type Instance = Box<dyn Translation<Emitter, Effects, CostClass>>;

/// The lowering of one encoding.
pub(crate) type Lowering = sim::desc::__private::Lowering<Emitter, Effects, CostClass>;

/// The most instructions of a block.
pub(crate) const BLOCK_CAP: usize = 48;

/// EPSR.T in a key word: bit 8, above ITSTATE.
pub(crate) const T_BIT: u32 = 1 << 8;

/// Where an instance stands in its block.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Site {
    /// The instruction's address.
    pub(crate) pc: u32,
    /// The address of the next instruction.
    pub(crate) next: u32,
    /// The flags it writes that a later instruction reads: the liveness pass's.
    pub(crate) live: Flags,
    /// The block's cycles before it.
    pub(crate) cycles: u32,
    /// Its own cycles.
    pub(crate) cost: u32,
    /// The cycles of the refill after a taken branch or a pc write.
    pub(crate) refill: u32,
    /// The cycles of an instruction that raises (the class `Exception`).
    pub(crate) exception: u32,
}

/// The static register map: R0 to R7, SP, and LR in host registers across blocks (R76 point 6).
pub(super) const MAP: [MapReg; 10] = [
    MapReg::RSI,
    MapReg::RDI,
    MapReg::R8,
    MapReg::R9,
    MapReg::R10,
    MapReg::R11,
    MapReg::RBX,
    MapReg::RBP,
    MapReg::R12,
    MapReg::R13,
];

/// The byte offset in the state of R`n`, `n` below 13.
const fn r_offset(n: usize) -> usize {
    offset_of!(Armv8mState, r) + n * size_of::<u32>()
}

/// The displacement from the state register (r14) of R`n`, one the map doesn't hold: R8 to R12.
pub(crate) const fn reg_field(n: u32) -> i32 {
    BlockOut::field(r_offset(n as usize))
}

/// The byte offset in the state of each register of [`MAP`].
const MAP_FIELDS: [usize; 10] = [
    r_offset(0),
    r_offset(1),
    r_offset(2),
    r_offset(3),
    r_offset(4),
    r_offset(5),
    r_offset(6),
    r_offset(7),
    offset_of!(Armv8mState, sp),
    offset_of!(Armv8mState, lr),
];

/// The instance of the 16-bit instruction `hw1` or of the 32-bit `hw1:hw2`, by the first halfword's length, decoded
/// through the tables; [`Decode::Undefined`] where no encoding matches.
pub(crate) fn decode(hw1: u16, hw2: u16) -> Decoded<Instance> {
    let (found, insn) = match Armv8m::length(hw1) {
        Width::W16 => (TABLES.find16(hw1), u32::from(hw1)),
        _ => (
            TABLES.find32(hw1, hw2),
            u32::from(hw1) << 16 | u32::from(hw2),
        ),
    };
    let (i, e) = found.ok_or(Decode::Undefined)?;
    DESCRIBED[i].1[e](insn)
}

/// What the block code writes for an instruction.
enum Plan {
    /// The instance's code.
    Emit(Instance),
    /// A resolution of its UNPREDICTABLE case other than to execute it, or the raise of an UNDEFINED encoding.
    Resolved(Resolution),
}

/// One instruction of a block, as formation finds it.
struct Item {
    pc: u32,
    next: u32,
    plan: Plan,
    effects: Effects,
    cost: u32,
    itstate: ItState,
}

/// The instructions of a block and the address after its last one.
struct Formed {
    items: Vec<Item>,
    next: u32,
}

/// Whether a resolution raises UNDEFINSTR.
const fn raises(resolution: Resolution) -> bool {
    matches!(
        resolution,
        Resolution::UndefinedFirst | Resolution::UndefinedAfterCondition
    )
}

/// The UNPREDICTABLE case of an instance with `effects` at `itstate`: the case of its place first (its case anywhere
/// in an IT block, or a write of the pc in an IT block but as its last instruction), which the M33 raises whatever
/// the condition [100230 r1p0-08 §C.7 p.123-124], else its own.
fn case(effects: &Effects, itstate: ItState) -> Option<Unpredictable> {
    let in_it = itstate.in_block();
    let misplaced_pc_write = in_it && !itstate.last() && effects.writes_pc;
    effects
        .in_it_block
        .filter(|_| in_it)
        .or(misplaced_pc_write.then_some(Unpredictable::PcWriteInItBlock))
        .or(effects.case)
}

impl Armv8m {
    /// The cycles of `class`, as an exit charges them.
    fn cycles(&self, class: CostClass) -> u32 {
        u32::try_from(self.costs.of(class).get()).unwrap_or(u32::MAX)
    }

    /// What the block code writes for `decoded` at `pc` and `itstate`, its effects, and its cycles: an UNDEFINED
    /// encoding
    /// raises after the condition test, as does an instruction of the DSP extension without it [DDI0553 rB.z §C1.3.3
    /// p.463]; an UNPREDICTABLE one (no instance) as the core's table says, unless that is to execute it, which it
    /// can't; an instance in an UNPREDICTABLE case, also one of its address or of the absent DSP
    /// extension (MSR writing GE), as the table says.
    fn plan(&self, decoded: Decoded<Instance>, pc: u32, itstate: ItState) -> (Plan, Effects, u32) {
        let (plan, effects, cost) = match decoded {
            Err(Decode::Undefined) => (
                Plan::Resolved(Resolution::UndefinedAfterCondition),
                Effects::default(),
                0,
            ),
            Err(Decode::Unpredictable) => {
                let resolution = match (self.resolutions)(Unpredictable::Encoding) {
                    Resolution::Execute => Resolution::UndefinedAfterCondition,
                    resolution => resolution,
                };
                (Plan::Resolved(resolution), Effects::default(), 0)
            }
            Ok(instance) => {
                let (effects, cost) = (instance.effects(), self.cycles(instance.cost()));
                if effects.dsp() && !self.dsp {
                    return (
                        Plan::Resolved(Resolution::UndefinedAfterCondition),
                        effects,
                        self.cycles(CostClass::Exception),
                    );
                }
                let unaligned = effects.unaligned.filter(|_| pc & 3 != 0);
                let ge = (effects.mark == Some(Mark::Ge) && !self.dsp)
                    .then_some(Unpredictable::GeWithoutDsp);
                match case(&effects, itstate)
                    .or(unaligned)
                    .or(ge)
                    .map(self.resolutions)
                {
                    Some(resolution) if resolution != Resolution::Execute => {
                        (Plan::Resolved(resolution), effects, cost)
                    }
                    _ => (Plan::Emit(instance), effects, cost),
                }
            }
        };
        match plan {
            Plan::Resolved(r) if raises(r) || cost == 0 => {
                (plan, effects, self.cycles(CostClass::Exception))
            }
            plan => (plan, effects, cost),
        }
    }

    /// The instructions from `key` on: up to and including a pc write or a raise, before a fetch that faults, at
    /// most the cap.
    fn form(&self, code: &impl Code, key: BlockKey) -> Result<Formed, Fault> {
        let mut items = Vec::new();
        let (mut pc, mut itstate) = (key.pc, ItState::new(key.word.to_le_bytes()[0]));
        while items.len() < self.cap {
            let (hw1, hw2, len) = match fetch(code, pc) {
                Ok(halfwords) => halfwords,
                Err(fault) if items.is_empty() => return Err(fault),
                Err(_) => break,
            };
            let (plan, effects, cost) = self.plan(decode(hw1, hw2), pc, itstate);
            let ends = effects.writes_pc
                || effects.ends_block()
                || matches!(plan, Plan::Resolved(r) if raises(r));
            let next = pc.wrapping_add(len);
            items.push(Item {
                pc,
                next,
                plan,
                effects,
                cost,
                itstate,
            });
            pc = next;
            itstate = match effects.sets_itstate {
                Some(set) => ItState::new(set),
                None if itstate.in_block() => itstate.advance(),
                None => ItState::new(0),
            };
            if ends {
                break;
            }
        }
        Ok(Formed { items, next: pc })
    }
}

/// The halfwords of the instruction at `pc` and its length in bytes; the second halfword 0 for a 16-bit one.
fn fetch(code: &impl Code, pc: u32) -> Result<(u16, u16, u32), Fault> {
    let halfword = |addr: u32| {
        code.fetch(addr, Width::W16)
            .map(|h| u16::from_le_bytes([h.to_le_bytes()[0], h.to_le_bytes()[1]]))
    };
    let hw1 = halfword(pc)?;
    match Armv8m::length(hw1) {
        Width::W16 => Ok((hw1, 0, 2)),
        _ => Ok((hw1, halfword(pc.wrapping_add(2))?, 4)),
    }
}

/// The flags each instruction writes that a later one reads, the block's end reading all of them: all of them
/// before an instruction that can leave the block (an access, a pc write, a raise, any in an IT block); a NOP passes
/// them on.
fn liveness(items: &[Item]) -> Vec<Flags> {
    let mut live = Flags::ALL;
    let mut after = vec![Flags::NONE; items.len()];
    for (k, item) in items.iter().enumerate().rev() {
        after[k] = live;
        let e = item.effects;
        live = match item.plan {
            Plan::Resolved(Resolution::Nop) => live,
            Plan::Resolved(_) => Flags::ALL,
            Plan::Emit(_)
                if item.itstate.in_block() || e.memory || e.writes_pc || e.ends_block() =>
            {
                Flags::ALL
            }
            Plan::Emit(_) => (live & !e.kills()) | e.reads,
        };
    }
    after
}

/// A block the emitter writes while it owns the engine's: its layout is never read.
fn placeholder() -> BlockOut {
    BlockOut::new(
        0,
        Layout {
            budget: 0,
            pc: 0,
            reason: 0,
            patch: 0,
            table: 0,
            table_mask: 0,
            exit: 0,
            slow_load: 0,
            slow_store: 0,
            saved: Vec::new(),
            regions: Vec::new(),
        },
    )
}

#[expect(
    unsafe_code,
    reason = "the one implementation of the translator's unsafe trait (coding-guidelines.md, \"unsafe\")"
)]
// SAFETY: the code the emitter writes keeps `Translate`'s ABI: it computes in the scratch registers (rax, rcx, rdx),
// the map's registers, the xmm registers (caller-saved in System V, none holding a value across an access or an
// exit), and the stack frame of a load multiple, which it releases before every exit (and which the exit stub's
// restore of rsp drops on a fault); it reads and writes the state only at the offsets of its fields (`field!`,
// `reg_field`, `MAP_FIELDS`, all from `offset_of!`), within `size_of::<Armv8mState>()`, the RAM and the flash only
// within their layout's bounds (the fast paths check them), and everything else through `slow_load` and
// `slow_store`; it leaves only through `BlockOut`'s exits; and every label it jumps to it defines, the emitter's cold
// paths written before `BlockOut::finish`.
unsafe impl Translate for Armv8m {
    type State = Armv8mState;

    fn set_pc(state: &mut Armv8mState, pc: u32) {
        state.pc = pc;
    }

    /// The instructions from the key's pc on, up to and including a branch or a write of the pc, at most the cap; an
    /// IT block stays inside it. With EPSR.T 0 the block is the INVSTATE of its first instruction.
    fn translate(
        &self,
        code: &impl Code,
        entry: BlockKey,
        out: &mut BlockOut,
    ) -> Result<(), Fault> {
        let mut x = Emitter::new(
            core::mem::replace(out, placeholder()),
            entry,
            self.resolutions,
            self.dsp,
            self.basepri_mask,
        );
        let mut site = Site {
            pc: entry.pc,
            refill: self.costs.refill(),
            exception: self.cycles(CostClass::Exception),
            ..Site::default()
        };
        if entry.word & T_BIT == 0 {
            site.cost = site.exception;
            x.invalid_state(&site);
            *out = x.into_out();
            return Ok(());
        }
        let formed = self.form(code, entry)?;
        for (item, live) in formed.items.iter().zip(liveness(&formed.items)) {
            site = Site {
                pc: item.pc,
                next: item.next,
                live,
                cost: item.cost,
                ..site
            };
            match &item.plan {
                Plan::Emit(instance) => x.instruction(instance, &site),
                Plan::Resolved(resolution) => x.resolved(*resolution, &site),
            }
            site.cycles = site.cycles.saturating_add(item.cost);
        }
        x.end(formed.next, site.cycles);
        *out = x.into_out();
        Ok(())
    }

    fn key(&self, state: &Armv8mState) -> BlockKey {
        BlockKey {
            pc: state.pc,
            word: state.itstate & 0xFF | (state.t & 1) << 8,
        }
    }

    fn save_map(&self) -> &'static [MapReg] {
        &MAP
    }

    fn load_map(&self) -> &'static [usize] {
        &MAP_FIELDS
    }
}
