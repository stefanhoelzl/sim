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
//! may leave the block. The code keeps no other flag: one that only EFLAGS hold is dropped where they change.
//!
//! Each boundary between two instructions is recorded with where the flags are and ITSTATE, from which
//! [`Translate::stopped`] completes the state of a run that stops there
//! (specs/planned/vectors-and-speed/early-exits.md), and with the instructions since the last boundary whose flags the code
//! computed and dropped none of.

/// The displacement from the state register (r14) of the field `$name` of [`Armv8mState`]: how the translator's code
/// names a field other than a flag word.
macro_rules! field {
    (@flag_word) => {
        compile_error!("a flag word is accessed as a byte, by `FlagWord`")
    };
    (n) => {
        $crate::translate::field!(@flag_word)
    };
    (z) => {
        $crate::translate::field!(@flag_word)
    };
    (c) => {
        $crate::translate::field!(@flag_word)
    };
    (v) => {
        $crate::translate::field!(@flag_word)
    };
    (q) => {
        $crate::translate::field!(@flag_word)
    };
    (ge) => {
        $crate::translate::field!(@flag_word)
    };
    ($name:ident) => {
        ::sim::BlockOut::field(::core::mem::offset_of!($crate::Armv8mState, $name))
    };
}
pub(crate) use field;

mod effects;
mod emitter;
mod flag_word;
mod flags;
mod memory;
#[cfg(test)]
mod runs;
#[cfg(test)]
mod tests;

pub(crate) use effects::{Effects, Flags, Mark, Writes};
pub(crate) use emitter::{
    Emitter, FlagScope, Interworking, Offset, Options, Rd, lea_index, mov, mov_imm,
};
pub(crate) use flag_word::{FlagWord, HostFlag};
use flags::Keep;
pub(crate) use flags::{Carry, FlagKind, cond_reads};
use memory::Cold;
pub(crate) use memory::{Base, Extend, PC_LOAD_ALIGNMENT};

use core::mem::offset_of;
use core::num::NonZeroUsize;

use arrayvec::ArrayVec;
use sim::Fetch;
use sim::desc::{Decode, Decoded, Isa as _};
use sim::memory::Width;
use sim::{AccessKind, Align, Alignment, Fault, FaultKind};
use sim::{BlockCycles, BlockKey, BlockOut, Execution, HostFlags, MapReg, Translate};

use crate::descriptions::{DESCRIBED, TABLES};
use crate::it::ItState;
use crate::memory_map::{self, execute_never};
use crate::{
    Armv8m, Armv8mState, CostClass, Exception, ExecutionState, Resolution, Stop, Unpredictable,
};

/// The function that writes an instance's code: its encoding's, which decodes the word again.
pub(crate) type Emit = fn(u32, &mut Emitter<'_>);

/// A decoded instance as the block code sees it: its word, effects, cost, and [`Emit`], without an allocation.
pub(crate) type Instance = sim::desc::__private::Instance<Emit, Effects, CostClass>;

/// The lowering of one encoding.
pub(crate) type Lowering = sim::desc::__private::Lowering<Emit, Effects, CostClass>;

/// The most instructions of a block.
pub(crate) const BLOCK_CAP: usize = 48;

/// The bytes from a block's start to its last instruction at most: a block of the cap of 32-bit instructions.
#[expect(clippy::cast_possible_truncation, reason = "the cap is 48")]
const LONGEST: u32 = 4 * (BLOCK_CAP as u32 - 1);

/// The most cold paths one instruction writes: one per access, a load of 14 registers the most; a load of the pc from an
/// unaligned address writes one more, beside one access; the faults of its accesses are the block's exits (the
/// invariant `cold-paths-bounded`).
const COLDS_PER_INSTRUCTION: usize = 14;

/// The most cold paths of a block.
pub(crate) const COLDS: usize = BLOCK_CAP * COLDS_PER_INSTRUCTION;

/// The cold paths of a block, on the block code's stack: no allocation, and the emitter borrows them, so nothing
/// copies them (specs/planned/vectors-and-speed/compile-buffers.md).
pub(crate) type Colds = ArrayVec<Cold, COLDS>;

/// The instructions of a block, at most the cap.
type Items = ArrayVec<Item, BLOCK_CAP>;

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
pub(super) const fn r_offset(n: usize) -> usize {
    offset_of!(Armv8mState, r) + n * size_of::<u32>()
}

/// The displacement from the state register (r14) of the field at byte `offset` of the state, as 8 bits: a flag word's
/// or one of R0 to R12, whose offsets fit (the assertion of `flag_word`).
pub(super) const fn short_field(offset: usize) -> i8 {
    offset.to_le_bytes()[0].cast_signed()
}

/// The displacement from the state register (r14) of R`n`, one the map doesn't hold: R8 to R12.
pub(crate) const fn reg_field(n: u32) -> i8 {
    short_field(r_offset(n as usize))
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

/// The translator's verdict on a word at its pc and IT position, by which the block code plans it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// UNDEFINED: by its encoding, or an instruction of the absent DSP extension.
    Undefined,
    /// In an UNPREDICTABLE case: of its encoding, which has no instance, or of the instance at its pc and IT
    /// position.
    Unpredictable(Unpredictable),
    /// An instruction that executes.
    Instruction,
}

impl From<Decode> for Verdict {
    fn from(decode: Decode) -> Self {
        match decode {
            Decode::Undefined => Self::Undefined,
            Decode::Unpredictable => Self::Unpredictable(Unpredictable::Encoding),
        }
    }
}

/// What the block code writes for an instruction.
#[derive(Clone, Copy)]
enum Plan {
    /// The code of the instance of a word, which the function writes.
    Emit(u32, Emit),
    /// A resolution of its UNPREDICTABLE case other than to execute it, or the raise of an UNDEFINED encoding.
    Resolved(Resolution),
}

/// One instruction of a block, as formation finds it, with the flags it writes that a later one reads (the
/// liveness pass's).
#[derive(Clone, Copy)]
struct Item {
    pc: u32,
    next: u32,
    plan: Plan,
    effects: Effects,
    cost: u32,
    itstate: ItState,
    live: Flags,
    /// Whether it may leave the block, or not run: every flag lives before it, and the code keeps every one at it.
    may_leave: bool,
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
    /// The cycles of `class`, as a block charges them.
    fn cycles(&self, class: CostClass) -> u32 {
        let cycles = u32::try_from(self.costs.of(class).get());
        cycles.map_or(BlockCycles::MAX, BlockCycles::new).get()
    }

    /// The verdict on an instance with `effects` at `pc` and `itstate`: UNDEFINED for an instruction of the DSP
    /// extension without it, whose decode tests the extension first [DDI0553 rB.z §C2.4.138 p.785 to §C2.4.293
    /// p.1010], whatever case of its own it has; else its UNPREDICTABLE case: of its place, its own, of its address,
    /// or of the absent DSP extension (MSR writing GE). A quiet instance outside an IT block is in none of them.
    fn instance_verdict(&self, effects: &Effects, pc: u32, itstate: ItState) -> Verdict {
        if !itstate.in_block() && effects.quiet() {
            return Verdict::Instruction;
        }
        if effects.dsp() && !self.dsp {
            return Verdict::Undefined;
        }
        let unaligned = effects.unaligned.filter(|_| pc & 3 != 0);
        let ge =
            (effects.mark == Some(Mark::Ge) && !self.dsp).then_some(Unpredictable::GeWithoutDsp);
        case(effects, itstate)
            .or(unaligned)
            .or(ge)
            .map_or(Verdict::Instruction, Verdict::Unpredictable)
    }

    /// The verdict on the word `halfwords` (the second ignored for a 16-bit encoding) at `pc` and `itstate`, taken as
    /// [`Self::plan`] takes it: the seam `__private::verdict`.
    pub(crate) fn verdict(&self, [hw1, hw2]: [u16; 2], pc: u32, itstate: ItState) -> Verdict {
        match decode(hw1, hw2) {
            Err(decode) => decode.into(),
            Ok(instance) => self.instance_verdict(&instance.effects(), pc, itstate),
        }
    }

    /// The resolution of `verdict`, none where the word executes: an UNDEFINED word raises after the condition test,
    /// an UNPREDICTABLE case resolves as the core's table says.
    fn resolution(&self, verdict: Verdict) -> Option<Resolution> {
        match verdict {
            Verdict::Undefined => Some(Resolution::UndefinedAfterCondition),
            Verdict::Unpredictable(case) => match (self.resolutions)(case) {
                Resolution::Execute => None,
                resolution => Some(resolution),
            },
            Verdict::Instruction => None,
        }
    }

    /// What the block code writes for `decoded` at `pc` and `itstate`, and its cycles, by its [`Verdict`]: an UNPREDICTABLE
    /// encoding (no instance) that the core's table executes raises as an UNDEFINED one, since it can't execute; an
    /// instance executes as its verdict resolves. A raise costs the class `Exception`.
    fn plan(&self, decoded: &Decoded<Instance>, pc: u32, itstate: ItState) -> (Plan, u32) {
        let (plan, cost) = match decoded {
            Err(decode) => {
                let resolution = self.resolution((*decode).into());
                let undefined = resolution.unwrap_or(Resolution::UndefinedAfterCondition);
                (Plan::Resolved(undefined), 0)
            }
            Ok(instance) => {
                let verdict = self.instance_verdict(&instance.effects(), pc, itstate);
                let plan = match self.resolution(verdict) {
                    Some(resolution) => Plan::Resolved(resolution),
                    None => Plan::Emit(instance.word(), instance.emit()),
                };
                (plan, self.cycles(instance.cost()))
            }
        };
        match plan {
            Plan::Resolved(r) if raises(r) || cost == 0 => {
                (plan, self.cycles(CostClass::Exception))
            }
            plan => (plan, cost),
        }
    }

    /// Writes the block that starts at `entry` into `out`, or its first `count` instructions.
    fn write_block(
        &self,
        code: &mut dyn Fetch,
        entry: BlockKey,
        count: Option<NonZeroUsize>,
        out: &mut BlockOut,
    ) -> Result<(), Fault> {
        let options = Options {
            resolutions: self.resolutions,
            dsp: self.dsp,
            basepri_mask: self.basepri_mask,
        };
        let mut cold = Colds::new();
        let mut x = Emitter::new(out, &mut cold, entry, options);
        let mut site = Site {
            pc: entry.pc,
            refill: self.costs.refill(),
            exception: self.cycles(CostClass::Exception),
            ..Site::default()
        };
        if entry.word & T_BIT == 0 {
            site.cost = site.exception;
            x.begin_block(entry.pc, site.exception);
            x.invalid_state(&site);
            x.into_out();
            return Ok(());
        }
        let mut items = Items::new();
        let next = match count {
            None => self.form(code, entry, &mut items),
            Some(count) => self.form_first(code, entry, count.get(), &mut items),
        }?;
        liveness(&mut items);
        x.begin_block(entry.pc, max(&items, &site));
        let (mut cycles, mut stale) = (0_u32, Stale::default());
        for (k, item) in items.iter().enumerate() {
            if k > 0 {
                x.boundary(item.pc, cycles, stale.span);
            }
            write(&mut x, item, &item.site(cycles, &site));
            cycles = cycles.saturating_add(item.cost);
            stale = stale.after(item, x.dropped());
        }
        x.end(next, cycles);
        x.into_out();
        Ok(())
    }

    /// The instructions from `key` on into `items`: up to and including a pc write or a raise, before a fetch that
    /// faults, at most the cap; the address after the last one.
    fn form(&self, code: &mut dyn Fetch, key: BlockKey, items: &mut Items) -> Result<u32, Fault> {
        self.form_first(code, key, self.cap, items)
    }

    /// [`Self::form`] of no more than the first `count` instructions.
    fn form_first(
        &self,
        code: &mut dyn Fetch,
        key: BlockKey,
        count: usize,
        items: &mut Items,
    ) -> Result<u32, Fault> {
        let (mut pc, mut itstate) = (key.pc, ItState::new(key.word.to_le_bytes()[0]));
        let most = self.cap.min(count);
        while items.len() < most {
            let (hw1, hw2, len) = match fetch(code, pc) {
                Ok(halfwords) => halfwords,
                Err(fault) if items.is_empty() => return Err(fault),
                Err(_) => break,
            };
            let decoded = decode(hw1, hw2);
            let (plan, cost) = self.plan(&decoded, pc, itstate);
            let effects = decoded.map_or_else(|_| Effects::default(), |i| i.effects());
            let ends = effects.writes_pc
                || effects.ends_block()
                || matches!(plan, Plan::Resolved(r) if raises(r));
            let may_leave = match plan {
                Plan::Resolved(resolution) => raises(resolution),
                Plan::Emit(..) => ends || effects.memory || itstate.in_block(),
            };
            let next = pc.wrapping_add(len);
            items.push(Item {
                pc,
                next,
                plan,
                effects,
                cost,
                itstate,
                live: Flags::NONE,
                may_leave,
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
        Ok(pc)
    }
}

/// The halfwords of the instruction at `pc` and its length in bytes; the second halfword 0 for a 16-bit one. A
/// halfword at an execute-never address faults before any lookup, whatever target lies there: the permission check
/// comes before the bus [DDI0553 rB.z §E2.1.48 p.1942 lines 8, 26]. The core's fetch widens its target's translated
/// range over each halfword it gives.
fn fetch(code: &mut dyn Fetch, pc: u32) -> Result<(u16, u16, u32), Fault> {
    let mut halfword = |addr: u32| {
        executable(addr)
            .and_then(|()| code.fetch(addr, Width::W16))
            .map(|h| u16::from_le_bytes([h.to_le_bytes()[0], h.to_le_bytes()[1]]))
    };
    let hw1 = halfword(pc)?;
    match Armv8m::length(hw1) {
        Width::W16 => Ok((hw1, 0, 2)),
        _ => Ok((hw1, halfword(pc.wrapping_add(2))?, 4)),
    }
}

/// Nothing if the core executes from `addr`, else the fetch's fault, [`FaultKind::ExecuteNever`].
const fn executable(addr: u32) -> Result<(), Fault> {
    if execute_never(addr) {
        Err(Fault {
            kind: FaultKind::ExecuteNever,
            addr,
            access: AccessKind::Fetch,
        })
    } else {
        Ok(())
    }
}

impl Item {
    /// Its site, `cycles` of the block before it, with the refill's and an exception's cycles of `site`.
    const fn site(&self, cycles: u32, site: &Site) -> Site {
        Site {
            pc: self.pc,
            next: self.next,
            live: self.live,
            cycles,
            cost: self.cost,
            refill: site.refill,
            exception: site.exception,
        }
    }

    /// The most cycles of its exits, each `cycles` of the block before it: its own, with the refill where it writes
    /// the pc, or an exception's where it may raise one instead (a load of the pc from an unaligned address).
    fn most(&self, site: &Site, cycles: u32) -> u32 {
        let e = self.effects;
        let own = if e.writes_pc {
            self.cost.saturating_add(site.refill)
        } else {
            self.cost
        };
        let most = if e.writes_pc && e.memory {
            own.max(site.exception)
        } else {
            own
        };
        cycles.saturating_add(most)
    }

    /// The flags the code keeps at it.
    fn keep(&self) -> Keep {
        let after = if self.may_leave {
            Flags::ALL
        } else {
            self.live
        };
        Keep {
            during: after | self.effects.reads,
            after,
        }
    }

    /// The flags it writes.
    fn written(&self) -> Flags {
        match (self.plan, self.effects.writes.1) {
            (Plan::Resolved(_), _) => Flags::NONE,
            (_, Writes::OutsideItBlock) if self.itstate.in_block() => Flags::NONE,
            _ => self.effects.kills(),
        }
    }
}

/// The flags that no code of the block computed or that it dropped, at a boundary.
#[derive(Clone, Copy, Debug, Default)]
struct Stale {
    flags: Flags,
    /// The instructions since the last boundary with none.
    span: u32,
}

impl Stale {
    /// At the boundary after `item`: the flags it writes, if no flag is read after it, else without them; `dropped`
    /// whether the code dropped a flag.
    fn after(self, item: &Item, dropped: bool) -> Self {
        let written = item.written();
        let flags = if item.live == Flags::NONE {
            self.flags | written
        } else {
            self.flags & !written
        };
        let span = if flags == Flags::NONE && !dropped {
            0
        } else {
            self.span + 1
        };
        Self { flags, span }
    }
}

/// The flags each instruction writes that a later one reads, the block's end reading all of them: all of them
/// before an instruction that may leave the block (an access, a pc write, a raise, any in an IT block); a NOP passes
/// them on.
fn liveness(items: &mut Items) {
    let mut live = Flags::ALL;
    for item in items.iter_mut().rev() {
        item.live = live;
        let e = item.effects;
        live = match item.plan {
            _ if item.may_leave => Flags::ALL,
            Plan::Resolved(_) => live,
            Plan::Emit(..) => (live & !e.kills()) | e.reads,
        };
    }
}

/// The cycles of the most expensive exit of the block of `items`: the last one's, the only one that leaves the block but
/// by a fault, which costs less.
fn max(items: &Items, site: &Site) -> u32 {
    let mut before = 0_u32;
    let mut max = 0;
    for item in items {
        max = item.most(site, before);
        before = before.saturating_add(item.cost);
    }
    max
}

/// Writes `item` at `site`.
fn write(x: &mut Emitter<'_>, item: &Item, site: &Site) {
    x.keep = item.keep();
    match item.plan {
        Plan::Emit(word, emit) => x.instruction(word, emit, &item.effects, site),
        Plan::Resolved(resolution) => x.resolved(resolution, site),
    }
}

#[expect(
    unsafe_code,
    reason = "the one implementation of the translator's unsafe trait (coding-guidelines.md, \"unsafe\")"
)]
// SAFETY: the code the emitter writes keeps `Translate`'s ABI: it computes in the scratch registers (rax, rcx, rdx),
// the map's registers, the xmm registers (caller-saved in System V, none holding a value across an access or an
// exit), and the stage of a load multiple, which only `BlockOut::stage` opens and `BlockOut::unstage` closes, in the
// same instruction (the invariant `no-boundary-in-a-stage`), so that rsp is the context's base less the depth
// `BlockOut` knows at every access, call, and exit, and which every exit drops; its words it reads and writes only while
// the stage is open; it jumps to each `ColdLabel` only from the access that made it, at that depth, and binds it once,
// through `BlockOut::bind_cold` in `Emitter::write_cold` (the invariant `no-boundary-in-a-stage`); it reads and writes
// the state only at the offsets of its fields (`field!`, `FlagWord`, `reg_field`, `MAP_FIELDS`, all from
// `offset_of!`), within `size_of::<Armv8mState>()`, and guest memory only through `BlockOut::read` and `BlockOut::write`;
// it leaves only through `BlockOut`'s exits; and every label it jumps to it defines, the emitter's cold
// paths written before `BlockOut::finish`. A boundary's code is where an instruction's code starts: a jump lands there
// or inside an instruction past a jump of that instruction, which is 5 bytes or longer, and the block's exit, 5 bytes
// or longer, follows the last one (the invariant `no-jump-into-a-patch`).
unsafe impl Translate for Armv8m {
    type State = Armv8mState;
    type Stop = Stop;

    /// The state the ISA value holds, the same at every call, with no side effect.
    unsafe fn state_mut(&mut self) -> &mut Armv8mState {
        &mut self.state
    }

    /// What the state says the PE does: an exception raised stops it until the exception block of feature 3, as
    /// raised, before escalation; else sleeping, halted, or locked up as the execution state says.
    fn execution(&self) -> Execution<Stop> {
        // The common case, at every run's start: running, no exception raised, decided without decoding the words.
        let running = (ExecutionState::Running.into(), Exception::None.into());
        if (self.state.execution_state, self.state.exception) == running {
            return Execution::Running;
        }
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-words (only the ISA writes the field, with an ExecutionState)"
        )]
        let execution =
            ExecutionState::try_from(self.state.execution_state).expect("an ExecutionState");
        match execution {
            // Running here has an exception raised.
            ExecutionState::Running => {
                #[expect(
                    clippy::expect_used,
                    reason = "invariant-not-enforced: slot-words (only the ISA writes the field, with an Exception)"
                )]
                let exception = Exception::try_from(self.state.exception).expect("an Exception");
                Execution::Stopped(Stop::Exception(exception))
            }
            ExecutionState::Sleeping => Execution::Sleeping,
            ExecutionState::Halted => Execution::Stopped(Stop::Halted),
            ExecutionState::Lockup => Execution::Stopped(Stop::Lockup),
        }
    }

    /// The fault's exception (`Armv8m::exception_for`), raised at the state's pc.
    fn fault(&mut self, fault: Fault) {
        self.state.exception = Self::exception_for(fault).into();
    }

    /// The breakpoint at the state's pc: with halting debug enabled the core halts at it [DDI0553 rB.z §B13.4.4
    /// p.334]; without, it can neither halt nor raise `DebugMonitor` (no SCS, `DEMCR.MON_EN` 0 from reset) and escalates
    /// to `HardFault`, DEBUGEVT [DDI0553 rB.z §B13.4.1 p.322 RDVCR].
    fn breakpoint(&mut self) {
        if self.state.halting_debug & 1 == 1 {
            self.state.execution_state = ExecutionState::Halted.into();
        } else {
            self.state.exception = Exception::DebugEvent.into();
        }
    }

    /// Leaves Debug state ([`Armv8m::resume`]).
    fn resume(&mut self, return_address: u32) {
        Self::resume(self, return_address);
    }

    fn set_pc(&mut self, pc: u32) {
        self.state.pc = pc;
    }

    /// The core's alignment with the default memory map: an aligned access is one transfer; an unaligned one under
    /// `Align::Natural` is refused, and one under `Align::Any` stops at its first transfer in Device memory, both as
    /// UNALIGNED [DDI0553 rB.z §E2.1.419 p.2088 lines 40-47].
    ///
    /// ```
    /// use sim::memory::{Transfer, Width};
    /// use sim::{Align, Alignment, FaultKind, Transfers, Translate};
    /// use sim_isa_armv8m::Armv8m;
    ///
    /// let aligned = |addr, width| Transfer::new(addr, width).map(Alignment::Aligned);
    /// let unaligned = Alignment::Refused(FaultKind::Unaligned);
    /// let transfers = Transfers::split(0x2000_0002, Width::W32);
    /// let half = Armv8m::align(0x2000_0002, Width::W16, Align::Natural);
    /// assert_eq!(Some(half), aligned(0x2000_0002, Width::W16));
    /// assert_eq!(Armv8m::align(0x2000_0002, Width::W32, Align::Natural), unaligned);
    /// let normal = Armv8m::align(0x2000_0002, Width::W32, Align::Any);
    /// assert_eq!(normal, Alignment::Split { transfers, then: None });
    /// // Device memory: an aligned access reaches its target, an unaligned one none.
    /// let device = Armv8m::align(0x4000_0000, Width::W32, Align::Any);
    /// assert_eq!(Some(device), aligned(0x4000_0000, Width::W32));
    /// assert_eq!(Armv8m::align(0x4000_0002, Width::W32, Align::Any), unaligned);
    /// ```
    #[inline]
    fn align(addr: u32, width: Width, align: Align) -> Alignment {
        memory_map::align(addr, width, align)
    }

    /// The instructions from the key's pc on, up to and including a branch or a write of the pc, at most the cap; an
    /// IT block stays inside it. With EPSR.T 0 the block is the INVSTATE of its first instruction.
    fn translate(
        &self,
        code: &mut dyn Fetch,
        entry: BlockKey,
        out: &mut BlockOut,
    ) -> Result<(), Fault> {
        self.write_block(code, entry, None, out)
    }

    fn translate_first(
        &self,
        code: &mut dyn Fetch,
        entry: BlockKey,
        count: NonZeroUsize,
        out: &mut BlockOut,
    ) -> Result<(), Fault> {
        self.write_block(code, entry, Some(count), out)
    }

    fn stopped(&mut self, word: u32, flags: HostFlags) {
        emitter::stopped(&mut self.state, word, flags);
    }

    fn resumed(&mut self, word: u32) -> Option<HostFlags> {
        emitter::resumed(&mut self.state, word)
    }

    /// The blocks that start outside an IT block at each halfword from the pc back to the first of a block of the cap of
    /// 32-bit instructions. One that started inside an IT block isn't looked for.
    fn earlier_keys(&self) -> impl Iterator<Item = BlockKey> {
        let (pc, word) = (self.state.pc, (self.state.t & 1) << 8);
        (2..=LONGEST).step_by(2).map(move |back| BlockKey {
            pc: pc.wrapping_sub(back),
            word,
        })
    }

    fn key(&self) -> BlockKey {
        BlockKey {
            pc: self.state.pc,
            word: self.state.itstate & 0xFF | (self.state.t & 1) << 8,
        }
    }

    fn save_map(&self) -> &'static [MapReg] {
        &MAP
    }

    fn load_map(&self) -> &'static [usize] {
        &MAP_FIELDS
    }
}
