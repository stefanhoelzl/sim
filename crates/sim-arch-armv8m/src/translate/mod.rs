//! The translator's side of Armv8-M (specs/architecture/translator.md, "A block, written"): the block code, which
//! decodes a block through the descriptions' tables and writes it with the [`Emitter`], the static register map, and
//! each instruction's effects.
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
//! A block's stepping version (specs/architecture/exceptions.md, "The stepping version") has the same instructions,
//! every flag kept, and at each boundary, the first one's too, every flag and ITSTATE in their state words and the
//! check of the deadline, the boundary's word the key's there. The exit of a change of code records where the flags are
//! and ITSTATE, from which [`Translate::stopped`] completes the state.
//!
//! # Invariants not enforced by types
//! The invariants of the block code alone; those it shares with `sim` and `sim-engine` are in
//! specs/architecture/translator.md, "Invariants not enforced by types".
//!
//! - **`three-scratch`** (emitter.rs, `Emitter::scratch` and `Emitter::rdx`): an emitter holds at most three scratch
//!   registers (rax, rcx, rdx) at once, and takes rdx for `mulx` only while it is free. No type carries it without a
//!   register allocator, which the static map avoids. Exit: an emitter that needs more stages values, as a load of
//!   several words does. Tests: each encoding's `effects` test writes its instances; the ISA vectors and the cut
//!   properties run them.
//! - **`address-in-rax`** (memory.rs, `Emitter::load`): a load's address is in rax, the first scratch register, where
//!   `Emitter::address` computes it before anything else of the instruction takes a scratch. No type carries it: the
//!   address is a plain `Rd`. Exit: a typed address only `Emitter::address` makes, if a second caller appears. Tests:
//!   each encoding's `effects` test; `a_load_with_an_offset_computes_its_address_in_eax`; the ISA vectors.
//! - **`cold-paths-bounded`** (memory.rs, `Emitter::push_cold`): a block's cold paths fit its fixed array of
//!   `COLDS_PER_INSTRUCTION` per instruction of the cap: a block ends before an FP instruction that `cold_paths` counts
//!   past it, at 2 for an FP operation, its check's and its native path's. No type carries it: an emitter writes one cold
//!   path per word it accesses, known only as it writes. Exit:
//!   a larger bound, if an emitter of the core ever accesses more words. Tests: each encoding's `cold_paths`;
//!   `a_load_of_the_pc_writes_the_bound_of_cold_paths`;
//!   `each_fp_instance_does_what_its_effects_say_and_writes_the_cold_paths_counted`.
//! - **`dropped-flag-unread`** (flags/places.rs, `Loc::place`): a flag the code dropped, as no later instruction reads
//!   it, is never read, stored, or joined. No type carries it: the liveness pass finds the flags an instruction keeps
//!   from the instructions behind it, and the emitters name the flags they read as they write. Exit: a tracker whose
//!   readers take a flag only through a token of the instruction's `Keep`, so that a dropped flag has no reader, if a
//!   reader ever reads one outside it. Tests: the cut properties of `sim-engine`'s tests/cuts/flags.rs, against block
//!   cap 1; its `stops::flags` tests of each exclusive store and each conditional setter before each killer; each
//!   encoding's `no_flag_nothing_reads`.
//! - **`flags-stored-at-a-changed-exit`** (emitter.rs, `Emitter::code_changed`): where a store that changed translated
//!   code leaves, every flag is in its state word, so that the exit's word is ITSTATE alone and [`Translate::stopped`]
//!   completes ITSTATE alone. No type carries it: the flag tracking is per instruction at compile time. It holds since
//!   every flag is kept at an access, which stores them before its call (`Emitter::before_access`), no instruction
//!   that accesses memory writes a flag after its access, and the two paths of a conditional access join with the
//!   flags stored where their places differ. Exit: an exit word that carries the flags' places, if an instruction ever
//!   sets flags after an access. Tests: `sim-engine`'s `forms::code_change` tests of each store,
//!   `a_store_into_the_next_instruction_in_an_it_block_runs_the_new_one`, and
//!   `a_change_of_code_inside_a_version_takes_effect_at_the_next_instruction`.
//! - **`loc-byte-valid`** (flags/places.rs, `Loc`): a `Loc` holds one of its six bytes, the five of `Loc::at` and
//!   `Loc::DROPPED`. No type carries it: an enum is a byte for free, but a byte becomes an enum again only by a match
//!   per flag, the cost the bytes remove, or by `unsafe`. The module upholds it: the byte is private, the constructors
//!   make only these, and `Places::forget_host` maps each to one of them; `Loc::known` gives `None` for any other.
//!   Exit: a safe conversion of the four bytes to enums that costs no match per flag. Tests:
//!   `a_place_is_known_and_no_other_byte_is`, `forgetting_eflags_drops_what_is_only_there`.
//! - **`scope-writes-taken-scratch`** (flags.rs, `Emitter::save_carry`): a flag-clobbering scope's code reads and
//!   writes no scratch register but those its instruction took before the scope, so that the one the save of C takes,
//!   a free one, holds nothing the scope or the code after it reads. No type carries it: a body names its registers
//!   inside `x86!`, by number (eax, ecx, and edx of the divides and the shifts by a register) or through an `Rd` it
//!   captured, which may outlive its `free`; the scope's register set as an argument at each scope would be a second
//!   record beside the emitter's own. Exit: that argument, if a body ever needs a register its instruction doesn't
//!   take. Tests: the cut properties of `sim-engine`'s tests/cuts/carry.rs, against block cap 1; the unit tests of
//!   `translate::tests::carry`. The ISA vectors don't reach a save: a vector is one instruction before the block's end,
//!   where every flag is kept.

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
    (limits) => {
        compile_error!("the stack limits are written by `write_limit`, with the larger (translate::limit)")
    };
    (interrupts) => {
        compile_error!("the interrupts' bits are written with their counts (translate::interrupt)")
    };
    (fp) => {
        compile_error!("the FP registers and the FP check's word are written by `translate::fp`")
    };
    ($name:ident) => {
        ::sim::BlockOut::field(::core::mem::offset_of!($crate::Armv8mState, $name))
    };
}
pub(crate) use field;

mod effects;
mod emitter;
mod exception;
mod flag_word;
mod flags;
mod fp;
mod interrupt;
mod limit;
mod memory;
pub(crate) mod native;
#[cfg(test)]
mod runs;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use effects::{Effects, Flags, Mark, Writes};
pub(crate) use emitter::{
    Emitter, FlagScope, Interworking, Offset, Options, Rd, lea_index, mov, mov_imm,
};
use exception::EXCEPTION_KEY;
pub(crate) use exception::FpEntry;
pub(crate) use flag_word::{FlagWord, HostFlag};
use flags::Keep;
pub(crate) use flags::{Carry, FlagKind, cond_reads};
use fp::{SAVE_CLASS, SAVE_KEY};
pub(crate) use limit::{read_limit, write_limit};
use memory::Cold;
pub(crate) use memory::{Base, Extend, PC_LOAD_ALIGNMENT};

use core::mem::offset_of;
use core::ops::Range;

use arrayvec::ArrayVec;
use sim::Fetch;
use sim::desc::{Decode, Decoded, Isa as _};
use sim::memory::{Transfer, Width};
use sim::time::CycleCount;
use sim::{AccessKind, Align, Alignment, Fault, FaultKind};
use sim::{BlockCycles, BlockKey, BlockOut, Execution, MapReg, Moved, Translate};

use crate::descriptions::{DESCRIBED, TABLES};
use crate::exceptions::{BFARVALID, EXC_RETURN_PREFIX, record};
use crate::it::ItState;
use crate::memory_map::{self, execute_never};
use crate::scs;
use crate::state::{SAVING, SYS_TICK};
use crate::{
    Armv8m, Armv8mState, CostClass, Exception, ExecutionState, Fpu, Resolution, Stop,
    Unpredictable, fpu,
};

/// The function that writes an instance's code: its encoding's, which decodes the word again.
pub(crate) type Emit = fn(u32, &mut Emitter<'_>);

/// A decoded instance as the block code sees it: its word, effects, cost, and [`Emit`], without an allocation.
pub(crate) type Instance = sim::desc::__private::Instance<Emit, Effects, CostClass>;

/// The lowering of one encoding.
pub(crate) type Lowering = sim::desc::__private::Lowering<Emit, Effects, CostClass>;

/// The most instructions of a block.
pub(crate) const BLOCK_CAP: usize = 48;

/// The most cold paths one instruction of the core writes: one per access, a load of 14 registers the most; a load of
/// the pc from an unaligned address writes one more, beside one access; the faults of its accesses are the block's
/// exits (the invariant `cold-paths-bounded`). An FP instruction writes up to 33, 32 accesses' and its check's; one
/// that computes, its native path's and its check's.
const COLDS_PER_INSTRUCTION: usize = 14;

/// The most cold paths of a block, which ends before the instruction that would write more ([`cold_paths`]).
pub(crate) const COLDS: usize = BLOCK_CAP * COLDS_PER_INSTRUCTION;

/// The cold paths of a block, on the block code's stack: no allocation, and the emitter borrows them, so nothing
/// copies them (specs/architecture/translator.md, "Compiling allocates nothing").
pub(crate) type Colds = ArrayVec<Cold, COLDS>;

/// The instructions of a block, at most the cap.
type Items = ArrayVec<Item, BLOCK_CAP>;

#[cfg(test)]
thread_local! {
    /// The offset in its code of each instruction of the block `Armv8m::write_block` wrote last on this thread: the
    /// read-only seam of the tests that read an instruction's code, since a block records no boundary; an array of the cap,
    /// so that recording allocates nothing.
    pub(crate) static STARTS: core::cell::RefCell<ArrayVec<usize, BLOCK_CAP>> = const {
        core::cell::RefCell::new(ArrayVec::new_const())
    };
}

/// Notes the start of the next instruction of the block `x` writes, or, with none, the start of a block ([`STARTS`]):
/// the tests' seam, a function of its own so that `Armv8m::write_block` is the same function in every build, whose
/// coverage the test binaries count together; nothing outside the tests.
#[cfg(test)]
fn started(x: Option<&Emitter<'_>>) {
    STARTS.with_borrow_mut(|starts| match x {
        Some(x) => starts.push(x.out.offset() as usize),
        None => starts.clear(),
    });
}

/// Nothing outside the tests (`started` in them).
#[cfg(not(test))]
#[inline]
const fn started(_: Option<&Emitter<'_>>) {}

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
/// through the core's tables; [`Decode::Undefined`] where no encoding matches. A word of CP10 or CP11 is the FPU's
/// ([`Armv8m::decode`]).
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

impl Plan {
    /// The word and the function of the code it writes, or its resolution.
    const fn emitted(self) -> Result<(u32, Emit), Resolution> {
        match self {
            Self::Emit(word, emit) => Ok((word, emit)),
            Self::Resolved(resolution) => Err(resolution),
        }
    }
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

/// The most cold paths of an instruction with `effects`, whose cost class is `cost`: of an FP instruction, one per word
/// it accesses, or the one behind its native path's guard (`native`), and the check's; of another that accesses memory, the bound of each, which the cap of a block's
/// instructions keeps.
fn cold_paths(effects: &Effects, cost: CostClass) -> usize {
    match cost {
        CostClass::FpLoadMultiple(words) | CostClass::FpStoreMultiple(words) => {
            usize::from(words) + 1
        }
        CostClass::FpArithmetic | CostClass::FpMultiplyAccumulate | CostClass::FpDivide => 2,
        _ if effects.fp_check => 1,
        _ if effects.memory => COLDS_PER_INSTRUCTION,
        _ => 0,
    }
}

impl Armv8m {
    /// The instance of the instruction `hw1:hw2`: of a word of CP10 or CP11 the FPU's, of another the core's
    /// ([`decode`]).
    fn decode(&self, hw1: u16, hw2: u16) -> Decoded<Instance> {
        if fpu::is_fp(hw1, hw2) {
            self.state.fp.fpu().unit().decode(hw1, hw2)
        } else {
            decode(hw1, hw2)
        }
    }

    /// The cycles of `class`, as a block charges them.
    fn cycles(&self, class: CostClass) -> u32 {
        let cycles = u32::try_from(self.costs.of(class).get());
        cycles.map_or(BlockCycles::MAX, BlockCycles::new).get()
    }

    /// The verdict on an instance with `effects` at `pc` and `itstate`: UNDEFINED for an instruction of the DSP
    /// extension without it, whose decode tests the extension first [DDI0553 rB.z §C2.4.138 p.785 to §C2.4.293
    /// p.1010], whatever case of its own it has, and for a word of the FPU's that it refuses without a case; else its
    /// UNPREDICTABLE case: of its place, its own, of its address, or of the absent DSP extension (MSR writing GE). A
    /// quiet instance outside an IT block is in none of them.
    fn instance_verdict(&self, effects: &Effects, pc: u32, itstate: ItState) -> Verdict {
        if !itstate.in_block() && effects.quiet() {
            return Verdict::Instruction;
        }
        let refused = effects.mark == Some(Mark::RefusedFp) && effects.case.is_none();
        if refused || effects.dsp() && !self.dsp {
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
        match self.decode(hw1, hw2) {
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

    /// Writes the block that starts at `entry` into `out` as `form` says: the block, or its stepping version.
    fn write_block(
        &self,
        code: &mut dyn Fetch,
        entry: BlockKey,
        form: Form,
        out: &mut BlockOut,
    ) -> Result<(), Fault> {
        let options = Options {
            resolutions: self.resolutions,
            dsp: self.dsp,
            basepri_mask: self.basepri_mask,
            fpu: self.state.fp.fpu(),
        };
        let mut cold = Colds::new();
        let mut x = Emitter::new(out, &mut cold, entry, options);
        let mut site = Site {
            pc: entry.pc,
            refill: self.costs.refill(),
            exception: self.cycles(CostClass::Exception),
            ..Site::default()
        };
        if let Some((class, fp_class)) = exception_class(entry, options.fpu) {
            site.cost = self.cycles(class);
            write_exception(&mut x, (entry, form), &site, self.cycles(fp_class));
            x.into_out();
            return Ok(());
        }
        if entry.word & T_BIT == 0 {
            site.cost = site.exception;
            form.begin(&mut x, entry.pc, site.exception);
            if form == Form::Stepping {
                x.step(entry.pc, 0, entry.word);
            }
            x.invalid_state(&site);
            x.into_out();
            return Ok(());
        }
        let mut items = Items::new();
        let next = self.form(code, entry, &mut items)?;
        if let Form::Copy(cycles, max) = form {
            x.begin_stepping(max.get());
            // #[gamma::skip(call_result.default, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            // #[gamma::skip(struct_field.omit, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            write_copy(&mut x, items.first(), |item| Site {
                live: Flags::ALL,
                ..item.site(cycles, &site)
            });
            x.into_out();
            return Ok(());
        }
        match form {
            Form::Block => liveness(&mut items),
            _ => items.iter_mut().for_each(|item| item.live = Flags::ALL),
        }
        form.begin(&mut x, entry.pc, max(&items, &site));
        let mut cycles = 0_u32;
        // #[gamma::skip(call_result.default, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        started(None);
        for item in &items {
            if form == Form::Stepping {
                x.step(item.pc, cycles, T_BIT | u32::from(item.itstate.bits()));
            }
            // #[gamma::skip(call_result.default, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            started(Some(&x));
            write(&mut x, item, &item.site(cycles, &site));
            cycles = cycles.saturating_add(item.cost);
        }
        x.end(next, cycles);
        x.into_out();
        Ok(())
    }

    /// The instructions from `key` on into `items`: up to and including a pc write or a raise, before a fetch that
    /// faults, before one whose cold paths have no room left ([`COLDS`]), at most the cap; the address after the last
    /// one.
    fn form(&self, code: &mut dyn Fetch, key: BlockKey, items: &mut Items) -> Result<u32, Fault> {
        let (mut pc, mut itstate) = (key.pc, ItState::new(key.word.to_le_bytes()[0]));
        let mut room = COLDS;
        while items.len() < self.cap {
            let (hw1, hw2, len) = match fetch(code, pc) {
                Ok(halfwords) => halfwords,
                Err(fault) if items.is_empty() => return Err(fault),
                Err(_) => break,
            };
            let decoded = self.decode(hw1, hw2);
            let (plan, cost) = self.plan(&decoded, pc, itstate);
            let class = decoded
                .as_ref()
                .map_or(CostClass::Exception, Instance::cost);
            let effects = decoded.map_or_else(|_| Effects::default(), |i| i.effects());
            match room.checked_sub(cold_paths(&effects, class)) {
                Some(left) => room = left,
                None => break,
            }
            let ends = effects.writes_pc
                || effects.ends_block()
                || matches!(plan, Plan::Resolved(r) if raises(r));
            let may_leave = effects.fp_check
                || match plan {
                    Plan::Resolved(resolution) => raises(resolution),
                    Plan::Emit(..) => {
                        ends || effects.memory || effects.stack_limit || itstate.in_block()
                    }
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
    /// the pc, or an exception's where it may raise one instead (a load of the pc from an unaligned address, a write of
    /// SP below its limit, an FP instruction whose check refuses it).
    fn most(&self, site: &Site, cycles: u32) -> u32 {
        let e = self.effects;
        let own = if e.writes_pc {
            self.cost.saturating_add(site.refill)
        } else {
            self.cost
        };
        let most = if (e.writes_pc && e.memory) || e.stack_limit || e.fp_check {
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
}

/// What [`Armv8m::write_block`] writes of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// The block: its check of the budget at its start, and only the flags a later instruction reads.
    Block,
    /// Its stepping version: the whole state and the check of the deadline at each boundary, no check at its start.
    Stepping,
    /// The cold copy of its first instruction, inside a block of the max with the cycles before it
    /// ([`Translate::translate_copy`]).
    Copy(u32, BlockCycles),
}

impl Form {
    /// The start of the block at `pc` whose most expensive exit costs `max` cycles, in this form.
    fn begin(self, x: &mut Emitter<'_>, pc: u32, max: u32) {
        match self {
            Self::Block => x.begin_block(pc, max),
            Self::Stepping | Self::Copy(..) => x.begin_stepping(max),
        }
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

/// The cycles of the most expensive exit of the block of `items`: the last one's, or the STKOF of an earlier write of
/// SP or the NOCP of an FP instruction, whose exception may cost more than the instructions after it; a fault costs
/// less.
fn max(items: &Items, site: &Site) -> u32 {
    let mut before = 0_u32;
    let mut max = 0;
    for item in items {
        max = max.max(item.most(site, before));
        before = before.saturating_add(item.cost);
    }
    max
}

/// The cost classes of the block the architecture emits at `entry` in place of instructions, on a core with `fpu`: of
/// an exit that moves no word of an FP context, and of one that does. The exception block's at its key, the save
/// block's at its own, which has one exit, and the return block's at an address with the prefix of `EXC_RETURN`; none
/// for a block of instructions.
fn exception_class(entry: BlockKey, fpu: Fpu) -> Option<(CostClass, CostClass)> {
    if entry == EXCEPTION_KEY {
        Some((CostClass::ExceptionEntry, fpu.unit().entry_class()))
    } else if entry == SAVE_KEY {
        Some((SAVE_CLASS, SAVE_CLASS))
    } else if entry.pc >= EXC_RETURN_PREFIX {
        let frame = fpu.unit().frame(entry.pc);
        Some((CostClass::ExceptionReturn, frame.return_class()))
    } else {
        None
    }
}

/// Writes the exception block, the save block, or the return block at `entry` in `form` and `site`, `fp_cost` the
/// cycles of an exit that moved an FP context: in a stepping version, one boundary, at its start, where the state is
/// whole, every flag and ITSTATE in their words.
fn write_exception(
    x: &mut Emitter<'_>,
    (entry, form): (BlockKey, Form),
    site: &Site,
    fp_cost: u32,
) {
    form.begin(x, entry.pc, site.cost.max(fp_cost));
    if form == Form::Stepping {
        x.out.step(entry.pc, 0, entry.word);
    }
    if entry == EXCEPTION_KEY {
        x.exception_block(site, fp_cost);
    } else if entry == SAVE_KEY {
        x.save_block(site);
    } else {
        x.return_block(entry.pc, site, fp_cost);
    }
}

/// Writes the cold copy of the block's first instruction `first` at its site `site`, every flag live after it.
///
/// # Panics
/// Where the block has no instruction, or its first one has no code of its own, which the plan resolves: a bug of sim,
/// since the formation of a block that translates has an instruction, and only an instruction with an access has a
/// copy (`copy-of-an-access`).
fn write_copy(x: &mut Emitter<'_>, first: Option<&Item>, site: impl FnOnce(&Item) -> Site) {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: copy-of-an-access (specs/architecture/agenda.md): the engine compiles a copy \
                  only after an access of the instruction, which the plan writes; a block that translates has an \
                  instruction"
    )]
    let (item, (word, emit)) = first
        .map(|item| (item, item.plan.emitted()))
        .and_then(|(item, plan)| plan.ok().map(|plan| (item, plan)))
        .expect("the copy's instruction has an access");
    x.copy(word, emit, &item.effects, &site(item));
}

/// Writes `item` at `site`.
fn write(x: &mut Emitter<'_>, item: &Item, site: &Site) {
    x.keep = item.keep();
    match item.plan.emitted() {
        Ok((word, emit)) => x.instruction(word, emit, &item.effects, site),
        Err(resolution) => x.resolved(resolution, &item.effects, site),
    }
}

#[expect(
    unsafe_code,
    reason = "the one implementation of the translator's unsafe trait (coding-guidelines.md, \"unsafe\")"
)]
// SAFETY: the code the emitter writes keeps `Translate`'s ABI: it computes in the scratch registers (rax, rcx, rdx),
// the map's registers, the xmm registers (caller-saved in System V, none holding a value across an access, a
// call into Rust, or an exit), and the stage of a load multiple, which only `BlockOut::stage` opens and `BlockOut::unstage` closes, in the
// same instruction (the invariant `no-boundary-in-a-stage`), so that rsp is the context's base less the depth
// `BlockOut` knows at every access, call, and exit, and which every exit drops; its words it reads and writes only while
// the stage is open; it jumps to each `ColdLabel` only from the access that made it, at that depth, and binds it once,
// through `BlockOut::bind_cold` in `Emitter::write_cold` (the invariant `no-boundary-in-a-stage`); it reads and writes
// the state only at the offsets of its fields (`field!`, `FlagWord`, `reg_field`, `MAP_FIELDS`, all from
// `offset_of!`), within `size_of::<Armv8mState>()`, and guest memory only through `BlockOut::read` and `BlockOut::write`;
// besides those it calls Rust only through `BlockOut::call_state`: in `Emitter::decide`, which stores every register of
// the map into the state before the call and loads every one from it after; in `Emitter::write_fp_entry`, whose function,
// `reserve_fp_frame`, reads SP alone of the map, which the code stores before the call, and writes none; and in
// `Emitter::write_fp_check` and `Emitter::save_block`, whose functions, `execute_fp_check` and
// `take_preserve_fp_exception`, read and write no word that the map holds; the functions, those, `take_exception`, and
// `exception_return`, take `Armv8mState`, this implementation's state, and read and write nothing else; and through
// `BlockOut::call_value` in `Emitter::soft_float`, whose functions are the soft float's operations (`softfloat`), which
// compute on their arguments alone; it uses of the CPU SSE4.1 and BMI2, and FMA (`Emitter::fused`) and F16C (`Native::
// has_path`) only in `FpForm::Fma`; the FP paths need MXCSR at the default that the engine gives, change no control bit,
// and read no sticky flag; it leaves
// only through `BlockOut`'s exits; and every label it jumps to it defines, the emitter's cold paths written before
// `BlockOut::finish`. The end of an instruction whose access may change code, where the access patches its exit, is
// where the next instruction's code starts, in a stepping version its boundary's stores and check: a jump lands there
// or inside an instruction past a jump of that instruction, which is 5 bytes or longer, and the block's exit, 5 bytes
// or longer, follows the last one (the invariant `no-jump-into-a-patch`). At a stepping version's boundary,
// `Emitter::step` leaves every flag and ITSTATE in the state, no scratch register holds a value, and no stage is open,
// since a stage opens and closes inside one instruction. A cold copy (`translate_copy`, `Emitter::copy`) is the
// instruction's code again, from the same emitter: its accesses' ends lead to its own entries, each written by
// `BlockOut::entry` at the depth of the access before it, so the stage the engine enters with is the one that access
// had open; the access stored every flag and ITSTATE in the state before it, which the copy reads there (`Flags::ALL`
// live); the entry's eax is the access's value, as the access's own return leaves it; and every exit of the copy is
// `BlockOut::exit_ended`, its cold paths written with the copy's flag (`Cold::copy`). `read_own` and `write_own` read
// and write only IPSR, CONTROL, the masks, the exception state, `SysTick`, and the FPU's registers with its check's
// word, none of which the map holds, so the code keeps them in the state across an access; the word `exception` is 0
// there but in the exception and the save block.
unsafe impl Translate for Armv8m {
    type State = Armv8mState;
    type Stop = Stop;

    /// The state the architecture's value holds, the same at every call, with no side effect.
    unsafe fn state_mut(&mut self) -> &mut Armv8mState {
        &mut self.state
    }

    /// What the execution state says the PE does: running, also with an exception to take, which the exception block
    /// takes; sleeping; or halted or locked up. A sleeping PE whose wake-up holds runs from there on. For a running PE,
    /// the exception that is due at the state's pc goes into the state first (the crate's `exceptions` module); a
    /// sleeping or stopped one takes none.
    fn execution(&mut self) -> Execution<Stop> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-words (only the architecture writes the field, with an \
                      ExecutionState)"
        )]
        let execution =
            ExecutionState::try_from(self.state.execution_state).expect("an ExecutionState");
        match execution {
            ExecutionState::Running => {}
            ExecutionState::Sleeping if crate::exceptions::wakes(&self.state) => {
                self.state.execution_state = ExecutionState::Running.into();
            }
            ExecutionState::Sleeping => return Execution::Sleeping,
            ExecutionState::Halted => return Execution::Stopped(Stop::Halted),
            ExecutionState::Lockup => return Execution::Stopped(Stop::Lockup),
        }
        crate::exceptions::due(&mut self.state);
        Execution::Running
    }

    /// The fault's exception (`Armv8m::exception_for`), raised at the state's pc, its return address; BFAR the address
    /// of a precise data bus fault [DDI0553 rB.z §D1.2.6 p.1466], but where BFARVALID holds an earlier one's, which
    /// stays: IMPLEMENTATION DEFINED [§B3.12 p.88, RTSCP], and the M33's choice
    /// (specs/hardware/cortex-m33/ref/system-registers.md, "SCB", MMFAR/BFAR). A data access with an exception raised
    /// is the exception block's: a store of the frame, STKERR, or the load of the vector, VECTTBL; one at an address
    /// with the prefix 0xFF, where no instruction runs, the return block's: a load of the frame, UNSTKERR [DDI0553 rB.z
    /// §E2.1.294 p.2040-2041]; one while the lazy save runs, a store of the save block, LSPERR [§E2.1.331 p.2059]. Each
    /// goes into `derived`, which the block, at the same key, takes by its call into Rust. But a store of a frame below
    /// the stack limit leaves STKOF there, the one derived exception, and records STKERR alone: the simulator's choice of
    /// `MergeExcInfo`'s two [§E2.1.303 p.2046-2047], which are one `HardFault` where neither fault is enabled.
    fn fault(&mut self, fault: Fault) {
        let state = &mut self.state;
        let raised = state.exception != u32::from(Exception::None);
        if fault.access != AccessKind::Fetch && (raised || state.pc >= EXC_RETURN_PREFIX) {
            if state.derived == u32::from(Exception::StackOverflow) {
                record(state, Exception::StackingError);
                return;
            }
            let derived = match (raised, fault.access) {
                _ if state.exception == SAVING => Exception::LazyStackingError,
                (true, AccessKind::Write) => Exception::StackingError,
                (true, _) => Exception::VectorTable,
                (false, _) => Exception::UnstackingError,
            };
            state.derived = derived.into();
            return;
        }
        let exception = Self::exception_for(fault);
        if exception == Exception::PreciseBusError && state.cfsr & BFARVALID == 0 {
            state.bfar = fault.addr;
        }
        (state.exception, state.ret) = (exception.into(), state.pc);
    }

    /// Leaves Debug state ([`Armv8m::resume`]).
    fn resume(&mut self, return_address: u32) {
        Self::resume(self, return_address);
    }

    /// The pc of an exit; with an exception raised, whatever exit left, its return address, so that a run that ends
    /// before the exception block or inside it leaves one state.
    fn set_pc(&mut self, pc: u32) {
        let raised = self.state.exception != u32::from(Exception::None);
        self.state.pc = if raised { self.state.ret } else { pc };
    }

    /// The core's alignment with the default memory map: an aligned access is one transfer; an unaligned one under
    /// `Align::Natural` is refused, and one under `Align::Any` stops at its first transfer in Device memory, both as
    /// UNALIGNED [DDI0553 rB.z §E2.1.419 p.2088 lines 40-47].
    ///
    /// ```
    /// use sim::memory::{Transfer, Width};
    /// use sim::{Align, Alignment, FaultKind, Transfers, Translate};
    /// use sim_arch_armv8m::Armv8m;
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

    /// The System Control Space.
    const OWN: Range<u32> = scs::SCS;

    /// A register of the System Control Space (the crate's `scs` module). It reads IPSR, CONTROL, the exception state,
    /// and `SysTick`, which the code keeps in the state across an access, and writes COUNTFLAG alone.
    fn read_own(state: &mut Armv8mState, transfer: Transfer, at: CycleCount) -> Option<u32> {
        scs::read(state, transfer, at)
    }

    /// As [`Self::read_own`]; it reads the masks too, and writes the exception state, `SysTick`, and the FPU's
    /// registers alone.
    fn write_own(
        state: &mut Armv8mState,
        transfer: Transfer,
        value: u32,
        at: CycleCount,
    ) -> Option<bool> {
        scs::write(state, transfer, value, at)
    }

    /// `SysTick` counts the run's cycles; a wrap among them pends exception 15 where TICKINT is set [DDI0553 rB.z
    /// §B11.1 p.291].
    #[inline]
    fn spent(&mut self, cycles: CycleCount) {
        if self.state.systick.spent(cycles.get()) {
            self.state.pending |= 1 << SYS_TICK;
        }
    }

    /// `SysTick`'s wrap.
    #[inline]
    fn event(&self) -> Option<CycleCount> {
        self.state.systick.event().map(CycleCount::new)
    }

    /// The line of interrupt `n`, exception 16 + n, moved: the NVIC's rule pends it (the crate's `interrupts` module).
    /// An interrupt that becomes due so is taken where the engine asks [`Self::execution`] next, the next run's start.
    fn input(&mut self, n: u32, moved: Moved) {
        self.state.line_moved(n, moved);
    }

    /// The instructions from the key's pc on, up to and including a branch or a write of the pc, at most the cap; an
    /// IT block stays inside it. With EPSR.T 0 the block is the INVSTATE of its first instruction.
    fn translate(
        &self,
        code: &mut dyn Fetch,
        entry: BlockKey,
        out: &mut BlockOut,
    ) -> Result<(), Fault> {
        self.write_block(code, entry, Form::Block, out)
    }

    /// The block's instructions, every flag kept, each boundary's key word EPSR.T and the instruction's ITSTATE.
    fn translate_stepping(
        &self,
        code: &mut dyn Fetch,
        entry: BlockKey,
        out: &mut BlockOut,
    ) -> Result<(), Fault> {
        self.write_block(code, entry, Form::Stepping, out)
    }

    /// The instruction at `at` again, every flag kept, its accesses' entries after them, its exits leaving for
    /// the engine.
    fn translate_copy(
        &self,
        code: &mut dyn Fetch,
        at: BlockKey,
        (cycles, max): (u32, BlockCycles),
        out: &mut BlockOut,
    ) -> Result<(), Fault> {
        self.write_block(code, at, Form::Copy(cycles, max), out)
    }

    fn stopped(&mut self, word: u32) {
        emitter::stopped(&mut self.state, word);
    }

    /// The exception block's key while the state holds a raised exception, the save block's while it asks for the lazy
    /// save; else the pc's, with ITSTATE and EPSR.T.
    fn key(&self) -> BlockKey {
        if self.state.exception != u32::from(Exception::None) {
            return if self.state.exception == SAVING {
                SAVE_KEY
            } else {
                EXCEPTION_KEY
            };
        }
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
