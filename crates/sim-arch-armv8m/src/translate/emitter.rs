//! The `Emitter`: what an instruction's `emit` writes its code with. It owns the block being written and tracks the
//! register map, the scratch registers, the flags (flags.rs), ITSTATE, and the exits.
//!
//! The guest registers R0 to R7, SP, and LR live in host registers across blocks (the map of `super::MAP`); R8 to R12
//! in their state words; a read of R15 is the constant of the instruction's address plus 4. rax, rcx, and rdx are
//! the scratch registers, at most three at a time, none kept across a memory access.

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::__private::enc::{self, Alu, Index, Mem, Scale, Size};
use sim::__private::{Assemble, AssembleFlags, Assembler};
use sim::desc::{Reg, RegNotPc};
use sim::{BlockCycles, BlockKey, BlockOut, EndAt, EndTo, HostReg, Raise};

use super::effects::{Effects, Flags, Mark, Writes};
use super::flags::{Keep, Tracker};
use super::fp::IT_IN_STATE;
use super::{Colds, Emit, MAP, Site, T_BIT};
use crate::exceptions::EXC_RETURN_PREFIX;
use crate::fpu::Unit;
use crate::it::{Cond, ItState};
use crate::{Armv8mState, Exception, ExecutionState, Fpu, Resolution, Resolutions};

/// `dynasm!` for x86-64 into the emitter's block.
macro_rules! asm {
    ($x:expr; $($t:tt)*) => {
        ::dynasmrt::dynasm!($x.out.asm() ; .arch x64 ; $($t)*)
    };
}
pub(super) use asm;

/// A host register an emitter computes in: `Rd(r.id())` and `Rq(r.id())` in `x86!`. It is a scratch register or one of
/// the map, never rsp, so any is an index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rd(pub(super) Index);

impl Rd {
    /// The register's number, what `dynasm!`'s dynamic registers take.
    pub(crate) const fn id(self) -> u8 {
        self.0.host().id()
    }

    /// The host register.
    pub(crate) const fn host(self) -> HostReg {
        self.0.host()
    }
}

/// `mov to, from`, 32 bits, in its shortest form ([`enc`]).
pub(crate) fn mov(a: &mut impl Assemble, to: Rd, from: Rd) {
    enc::mov(a, to.host(), from.host());
}

/// `mov to, imm`, in its shortest form.
pub(crate) fn mov_imm(a: &mut impl Assemble, to: Rd, imm: i32) {
    enc::mov_imm(a, to.host(), imm);
}

/// `lea to, [base + index * scale]`, 32 bits, in its shortest form.
pub(crate) fn lea_index(a: &mut impl Assemble, to: Rd, base: Rd, index: Rd, scale: Scale) {
    enc::lea(a, to.host(), Mem::indexed(base.host(), index.0, scale));
}

/// The scratch registers, in the order they are handed out.
const SCRATCH: [Index; 3] = [Index::RAX, Index::RCX, Index::RDX];

/// What an access's address adds to its base ([`Emitter::address`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Offset {
    /// A constant.
    Imm(i32),
    /// A register's value shifted left by 0 to 3.
    Index(Rd, u8),
}

/// How a branch to a register sets the pc: `BranchReturn` and `LoadWritePC`, whose bit 0 is EPSR.T and which return from
/// an exception in Handler mode [DDI0553 rB.z §E2.1.34 p.1937, §E2.1.272 p.2035]; `BranchCall`, whose bit 0 is EPSR.T
/// and which never returns [DDI0553 rB.z §E2.1.33 p.1937]; or `BranchTo`, which clears it [DDI0553 rB.z §E2.1.35
/// p.1938].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Interworking {
    /// Bit 0 sets EPSR.T; 0 raises INVSTATE at the target. An address with the prefix 0xFF is the return block's.
    Bx,
    /// Bit 0 sets EPSR.T, as for [`Interworking::Bx`], but an address with the prefix 0xFF takes the fetch's fault: BLX.
    Call,
    /// Bit 0 is cleared.
    No,
    /// Bit 0 is cleared, of a table branch's target, at most 128 KiB past its instruction, which runs below the
    /// execute-never `0xE000_0000` [DDI0553 rB.z §E2.1.102 p.1961]: never an address with the prefix 0xFF.
    Table,
}

/// The privilege of an instruction's accesses, `FindMemPriv()` or `Privilege_ForcedUnpriv` [DDI0553 rB.z §E2.1.300
/// p.2045, §E2.1.301 p.2045].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Privilege {
    /// The current mode's.
    Mode,
    /// Unprivileged, whatever the mode: LDRT, STRT, and the others.
    ForcedUnprivileged,
}

/// The jump past a conditional body, and the tracked state of the path that takes it.
#[derive(Clone, Copy, Debug)]
struct Skip {
    label: DynamicLabel,
    flags: Tracker,
    it_word: Option<u8>,
    fp_ready: bool,
}

/// Completes `state` where a store that changed code left, at the word [`Emitter::code_changed`] gave its exit:
/// ITSTATE, whose state word the code may not have written. Every flag is in its state word there: the access stored
/// them all (`before_access`), and both paths of a conditional one join with them stored.
///
/// The save block's exit, at [`IT_IN_STATE`], has it in its state word already, from the instruction it goes back to.
pub(super) fn stopped(state: &mut Armv8mState, word: u32) {
    if word != IT_IN_STATE {
        // #[gamma::skip(literal.int_decrement, reason = "the word is the ITSTATE after an instruction, whose bit 0 the advance shifted a 0 into")]
        state.itstate = word & 0xFF;
    }
}

/// The emitter of one block.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of the code being written, each with a writer and a reader of its own"
)]
#[derive(Debug)]
pub(crate) struct Emitter<'o> {
    pub(super) out: &'o mut BlockOut,
    pub(super) flags: Tracker,
    /// The value of the ITSTATE state word, if the code before knows it.
    pub(super) it_word: Option<u8>,
    /// The ITSTATE of the instruction being written.
    pub(super) itstate: ItState,
    pub(super) site: Site,
    /// The flags the instruction being written keeps.
    pub(super) keep: Keep,
    /// The scratch registers in use, a bit each.
    scratch: u8,
    /// Whether every path of the code so far has left the block.
    pub(super) ended: bool,
    pub(super) observed: Effects,
    /// The cold paths, written after the block's code.
    pub(super) cold: &'o mut Colds,
    /// What the core does in each UNPREDICTABLE case.
    pub(super) resolutions: Resolutions,
    /// Whether the DSP extension is present: MRS and MSR read it for GE.
    dsp: bool,
    /// The implemented bits of BASEPRI, which MSR keeps.
    basepri_mask: u32,
    /// The FPU.
    fpu: Fpu,
    /// Whether the code before knows that the FP check holds (translate/fp.rs).
    pub(super) fp_ready: bool,
    /// The number of the next access of the instruction being written, from 0; none outside an instruction, in an
    /// exception's block.
    pub(super) accesses: Option<u8>,
    /// Whether the code being written is a cold copy's, whose exits leave for the engine ([`BlockOut::exit_ended`]).
    pub(super) ending: bool,
    /// The privilege of the accesses of the instruction being written.
    pub(super) privilege: Privilege,
}

/// The architecture's options an emitter writes with: what the core does in each UNPREDICTABLE case, those MRS and MSR
/// read, whether the DSP extension is present and the implemented bits of BASEPRI, and the FPU.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Options {
    /// What the core does in each UNPREDICTABLE case.
    pub(crate) resolutions: Resolutions,
    /// Whether the DSP extension is present.
    pub(crate) dsp: bool,
    /// The implemented bits of BASEPRI.
    pub(crate) basepri_mask: u32,
    /// The FPU.
    pub(crate) fpu: Fpu,
}

impl<'o> Emitter<'o> {
    /// The emitter of the block that starts at `entry`, writing into `out`, its cold paths into `cold`, with the
    /// architecture's `options`.
    pub(crate) fn new(
        out: &'o mut BlockOut,
        cold: &'o mut Colds,
        entry: BlockKey,
        options: Options,
    ) -> Self {
        let itstate = entry.word.to_le_bytes()[0];
        Self {
            out,
            flags: Tracker::default(),
            it_word: Some(itstate),
            itstate: ItState::new(itstate),
            site: Site::default(),
            keep: Keep::ALL,
            scratch: 0,
            ended: false,
            observed: Effects::default(),
            cold,
            resolutions: options.resolutions,
            dsp: options.dsp,
            basepri_mask: options.basepri_mask,
            fpu: options.fpu,
            fp_ready: false,
            // #[gamma::skip(option.none_to_some, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            accesses: None,
            ending: false,
            privilege: Privilege::Mode,
        }
    }

    /// The start of the block at `pc`, whose most expensive exit costs `max` cycles.
    pub(super) fn begin_block(&mut self, pc: u32, max: u32) {
        self.out.begin(pc, BlockCycles::new(max));
    }

    /// The start of the stepping version of the block whose most expensive exit costs `max` cycles.
    pub(super) const fn begin_stepping(&mut self, max: u32) {
        self.out.begin_stepping(BlockCycles::new(max));
    }

    /// The boundary of a stepping version in front of the instruction at `pc`, `cycles` of the block before it, of the
    /// key word `word`: every flag and the instruction's ITSTATE in their state words, then the check of the deadline,
    /// after which EFLAGS hold no flag; the run may start there, so the next FP instruction runs the check.
    pub(super) fn step(&mut self, pc: u32, cycles: u32, word: u32) {
        self.leave(word.to_le_bytes()[0]);
        self.flags = Tracker::default();
        self.fp_ready = false;
        self.out.step(pc, cycles, word);
    }

    /// Writes the instance of `word` with `effects` at `site`: the condition test of an IT block, its code, which `emit`
    /// writes, and ITSTATE after it; after an instance that writes memory, or one that accesses it where a load may
    /// change translated code ([`BlockOut::reads_change`]), where code follows, the exit where an access of it changed
    /// translated code, which its accesses pass to the engine's access.
    pub(crate) fn instruction(&mut self, word: u32, emit: Emit, effects: &Effects, site: &Site) {
        self.begin(site);
        self.accesses = Some(0);
        let from = self.cold.len();
        self.body(word, emit, effects);
        self.advance();
        // #[gamma::skip(stmt.delete_assign, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        self.accesses = None;
        if !self.ended && (effects.writes_memory || effects.memory && self.out.reads_change()) {
            let changed = self.code_changed();
            for cold in &mut self.cold[from..] {
                cold.pass(changed);
            }
        }
    }

    /// The instruction `word` with `effects`, under the condition of the IT block where it is in one and not
    /// unconditional, behind the FP check where it makes one.
    fn body(&mut self, word: u32, emit: Emit, effects: &Effects) {
        let checked = |x: &mut Self| {
            if effects.mark == Some(Mark::RefusedFp) {
                x.cp10_check();
            } else if effects.fp_check {
                x.fp_check();
            }
            emit(word, x);
        };
        // #[gamma::skip(logical.or_remove_right, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        if effects.unconditional() || !self.itstate.in_block() {
            checked(self);
        } else {
            self.conditional(checked);
        }
    }

    /// The cold copy of the instruction `word` at `site` ([`sim::Translate::translate_copy`]): the instruction again, an
    /// entry after each of its accesses, where the engine enters it after the same access of its block ended the run or
    /// asked for the engine, its exits leaving for the engine, also where it goes on past its end, at the next
    /// instruction, ITSTATE in its word, from which [`stopped`] completes the state. Every flag is in its word at an
    /// entry: the access stored them all.
    pub(crate) fn copy(&mut self, word: u32, emit: Emit, effects: &Effects, site: &Site) {
        self.begin(site);
        // #[gamma::skip(literal.int_increment, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        (self.accesses, self.ending) = (Some(0), true);
        self.body(word, emit, effects);
        self.advance();
        // #[gamma::skip(cond.always_true, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        if !self.ended {
            let itstate = self.itstate.bits();
            // #[gamma::skip(stmt.delete_call, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            self.leave(itstate);
            let (next, cycles) = (self.site.next, self.cycles(false));
            self.out
                .exit_ended(EndAt::Pc(next), cycles, u32::from(itstate));
        }
        // #[gamma::skip(stmt.delete_assign, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        // #[gamma::skip(literal.bool_flip, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        (self.accesses, self.ending) = (None, false);
    }

    /// Where the next access of the instruction being written leads where it ends the run or asks for the engine
    /// ([`EndTo`]): in a copy, a label of its own after it; in a block where an access may do either
    /// ([`BlockOut::ends_runs`]), the copy of the instruction, entered after the same access; none in an exception's
    /// block, or where no access does.
    pub(super) fn access_end(&mut self) -> Option<EndTo> {
        let access = self.accesses?;
        self.accesses = Some(access.saturating_add(1));
        if self.ending {
            return Some(EndTo::Label(self.out.asm().new_dynamic_label()));
        }
        let word = T_BIT | u32::from(self.itstate.bits());
        self.out.ends_runs().then_some(EndTo::Copy { word, access })
    }

    /// The exit to the next instruction where an access changed translated code, which the engine patches a jump to over
    /// the code here (`patched-exit`): the flags only in EFLAGS to their words first, since the exit's give-back changes
    /// EFLAGS; its word is ITSTATE ([`stopped`]).
    fn code_changed(&mut self) -> DynamicLabel {
        self.clobber();
        // invariant-not-enforced: flags-stored-at-a-changed-exit (the block code's invariants, `translate`): the exit's
        // word holds no flag, since the access stored them all and the paths of a conditional one join with them stored.
        assert!(
            self.flags.all_stored(),
            "every flag is in its word where a store that changed code leaves"
        );
        let (word, cycles) = (u32::from(self.itstate.bits()), self.cycles(false));
        self.out.changed_exit(self.site.next, cycles, word)
    }

    /// Writes the instruction of `effects` at `site` as `resolution` says, other than to execute it: UNDEFINSTR
    /// whatever the condition, UNDEFINSTR after the condition test [DDI0553 rB.z §E2.1.229 p.2020] (also an UNDEFINED
    /// encoding), or a NOP. Where it makes the FP check, a raise is behind CP10's alone, since the word doesn't execute,
    /// and a NOP behind the whole one, a pending save included: the M33's empty VLDM and VSTM make a context
    /// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, specs/planned/floating-point/spikes/fp-vectors.md at c819a1fab,
    /// "The differences", number 3].
    pub(crate) fn resolved(&mut self, resolution: Resolution, effects: &Effects, site: &Site) {
        self.begin(site);
        let check = |x: &mut Self| {
            if effects.fp_check {
                x.cp10_check();
            }
        };
        match resolution {
            Resolution::UndefinedFirst => {
                check(self);
                self.raise(Exception::UndefInstr);
            }
            Resolution::UndefinedAfterCondition => self.conditional(|x| {
                check(x);
                x.raise(Exception::UndefInstr);
            }),
            Resolution::Nop | Resolution::Execute if effects.fp_check => {
                self.conditional(Self::fp_check);
            }
            Resolution::Nop | Resolution::Execute => {}
        }
        self.advance();
    }

    /// The INVSTATE of a block entered with EPSR.T 0 at `site` [DDI0553 rB.z §B3.5.2 p.75].
    pub(crate) fn invalid_state(&mut self, site: &Site) {
        self.begin(site);
        self.raise(Exception::InvState);
    }

    /// The exit after the block's last instruction to `next`, unless every path has left.
    pub(crate) fn end(&mut self, next: u32, cycles: u32) {
        if self.ended {
            return;
        }
        let itstate = self.itstate.bits();
        self.leave(itstate);
        self.exit_direct(next, cycles);
    }

    /// The block, written: the emitter's cold paths after its code.
    pub(crate) fn into_out(mut self) -> &'o mut BlockOut {
        for k in 0..self.cold.len() {
            let path = self.cold[k];
            self.write_cold(path);
        }
        self.out
    }

    /// The exit to the pc `target` after `cycles` of the block ([`BlockOut::exit_direct`]); in a copy, the end of the
    /// run there.
    pub(super) fn exit_direct(&mut self, target: u32, cycles: u32) {
        if self.ending {
            self.out
                // #[gamma::skip(expr.decrement, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                // #[gamma::skip(expr.increment, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                .exit_ended(EndAt::Pc(target), cycles, self.exit_word());
        } else {
            self.out.exit_direct(target, cycles);
        }
    }

    /// The exit to the address in `target` after `cycles` of the block ([`BlockOut::exit_indirect`]); in a copy, the end
    /// of the run there.
    pub(super) fn exit_indirect(&mut self, target: HostReg, cycles: u32) {
        if self.ending {
            self.out
                .exit_ended(EndAt::Reg(target), cycles, self.exit_word());
        } else {
            self.out.exit_indirect(target, cycles);
        }
    }

    /// The exit of a raise after `cycles` of the block ([`BlockOut::exit_raise`]); in a copy, of an exception or to a
    /// target, the end of the run at its address, where the engine asks
    /// [`Translate::execution`](sim::Translate::execution) where the core goes on. A copy raises no change of state
    /// ([`Raise::State`]): only `BKPT` and the instructions that change a mask or whether the core runs raise one, and
    /// none of them accesses memory; the exception and return blocks, which raise the others, have no
    /// copy.
    pub(super) fn exit_raise(&mut self, kind: Raise, cycles: u32) {
        match kind {
            // #[gamma::skip(match_guard.always_false, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            Raise::Exception(at) if self.ending => {
                // #[gamma::skip(stmt.delete_call, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                // #[gamma::skip(expr.decrement, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                // #[gamma::skip(expr.increment, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                self.out.exit_ended(EndAt::Pc(at), cycles, self.exit_word());
            }
            Raise::Target(target) if self.ending => {
                // #[gamma::skip(stmt.delete_call, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                self.out
                    .exit_ended(EndAt::Reg(target), cycles, self.exit_word());
            }
            _ => self.out.exit_raise(kind, cycles),
        }
    }

    /// The word of an exit of a copy: ITSTATE as the state word holds it, which every exit stores first ([`stopped`]).
    // #[gamma::skip(fn_value.zero, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
    fn exit_word(&self) -> u32 {
        // #[gamma::skip(literal.int_increment, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        self.it_word.map_or(0, u32::from)
    }

    /// What the instance written last did, as the emitter saw it: the ITSTATE it set is the next instruction's, and
    /// the rest is the read-only seam of the test of the effects against the emitters.
    pub(crate) const fn observed(&self) -> Effects {
        self.observed
    }

    pub(super) fn begin(&mut self, site: &Site) {
        self.site = *site;
        self.scratch = 0;
        self.observed = Effects::default();
        self.privilege = Privilege::Mode;
    }

    /// Runs `body` under the condition of the IT block, if the instruction is in one.
    fn conditional(&mut self, body: impl FnOnce(&mut Self)) {
        self.if_condition(self.itstate.cond(), body);
    }

    /// ITSTATE after the instruction: the one it set, else the advanced one [DDI0553 rB.z §E2.1.268 p.2034].
    fn advance(&mut self) {
        self.itstate = match self.observed().sets_itstate {
            Some(set) => ItState::new(set),
            None if self.itstate.in_block() => self.itstate.advance(),
            None => ItState::new(0),
        };
    }

    // ---- registers ----

    /// A free scratch register.
    pub(crate) fn scratch(&mut self) -> Rd {
        let free = self.free_scratch();
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: three-scratch (an emitter holds at most three scratch registers at once)"
        )]
        free.expect("an emitter holds at most three scratch registers")
    }

    /// A free scratch register, taken, if there is one.
    pub(super) fn free_scratch(&mut self) -> Option<Rd> {
        let i = (0..SCRATCH.len()).find(|&i| self.scratch & 1 << i == 0)?;
        self.scratch |= 1 << i;
        Some(Rd(SCRATCH[i]))
    }

    /// rdx, the implicit operand of `mulx`, which must be free.
    pub(crate) fn rdx(&mut self) -> Rd {
        let free = (self.scratch & 1 << 2 == 0).then_some(());
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: three-scratch (an emitter that takes rdx holds no scratch register in it)"
        )]
        free.expect("rdx is free");
        self.scratch |= 1 << 2;
        Rd(Index::RDX)
    }

    /// Frees `r` if it is a scratch register.
    pub(crate) fn free(&mut self, r: Rd) {
        if let Some(i) = SCRATCH.iter().position(|&s| s == r.0) {
            self.scratch &= !(1 << i);
        }
    }

    /// Marks every scratch register free, but rax where a load left its value there (`loaded`): what a memory access
    /// leaves.
    pub(super) fn after_access(&mut self, loaded: bool) {
        self.scratch = u8::from(loaded);
    }

    /// The host register of guest register `n`, 0 to 14, if the map holds it.
    pub(super) fn mapped(n: u32) -> Option<Rd> {
        let reg = match n {
            0..=7 => MAP[n as usize],
            13 => MAP[8],
            14 => MAP[9],
            _ => return None,
        };
        Some(Rd(reg.into()))
    }

    /// The host register of `r` if the map holds it.
    pub(crate) fn mapped_reg(r: Reg) -> Option<Rd> {
        Self::mapped(r.number())
    }

    /// The state field of `r`, one the map doesn't hold: R8 to R12.
    pub(crate) const fn field_of_reg(r: Reg) -> i8 {
        super::reg_field(r.number())
    }

    /// The value of `r`: its host register, or a scratch it is loaded into; R15 is the instruction's address plus 4
    /// [DDI0553 rB.z §B3.3 p.72].
    pub(crate) fn reg(&mut self, r: Reg) -> Rd {
        if let Some(host) = Self::mapped(r.number()) {
            return host;
        }
        let s = self.scratch();
        self.read_into(r, s);
        s
    }

    /// The value of `d` where an instruction modifies it in place and writes it back with [`Emitter::write`]: its host
    /// register, unless it is SP or lives in its state word; else a scratch it is loaded into.
    pub(crate) fn reg_mut(&mut self, d: RegNotPc) -> Rd {
        let t = self.target(d);
        if Self::is_scratch(t) {
            self.read_into(d.into(), t);
        }
        t
    }

    /// Whether `r` is a scratch register.
    pub(crate) fn is_scratch(r: Rd) -> bool {
        SCRATCH.contains(&r.0)
    }

    /// `r` where the instruction may change it: itself if it is a scratch register, else a scratch copy.
    pub(crate) fn owned(&mut self, r: Rd) -> Rd {
        if Self::is_scratch(r) {
            return r;
        }
        let s = self.scratch();
        mov(self, s, r);
        s
    }

    /// The address `base` plus `offset` in a scratch register, with no copy of the base first: the base's register
    /// if it is a scratch, else the index's, else a fresh one. The index's scratch is free after it unless it holds
    /// the address.
    pub(crate) fn address(&mut self, base: Rd, offset: Offset) -> Rd {
        let index = match offset {
            Offset::Index(index, _) => Some(index),
            Offset::Imm(_) => None,
        };
        let held = [Some(base), index]
            .into_iter()
            .flatten()
            .find(|&r| Self::is_scratch(r));
        let a = match held {
            Some(r) => r,
            None => self.scratch(),
        };
        match offset {
            Offset::Imm(0) => {
                if a != base {
                    mov(self, a, base);
                }
            }
            Offset::Imm(offset) => self.lea(a, base, offset),
            Offset::Index(index, shift) => {
                let scale =
                    [Scale::One, Scale::Two, Scale::Four, Scale::Eight][usize::from(shift.min(3))];
                lea_index(self, a, base, index, scale);
                if index != a {
                    self.free(index);
                }
            }
        }
        a
    }

    /// `to = base + offset`, the host flags untouched: `lea`.
    pub(crate) fn lea(&mut self, to: Rd, base: Rd, offset: i32) {
        enc::lea(self, to.host(), Mem::base(base.host(), offset));
    }

    /// Where an instruction computes the value it writes into `d` while it still reads `avoid`: as
    /// [`Emitter::target`], but a scratch where that is `avoid`'s register.
    pub(crate) fn target_avoiding(&mut self, d: RegNotPc, avoid: Option<Rd>) -> Rd {
        match self.target(d) {
            t if Some(t) == avoid && !Self::is_scratch(t) => self.scratch(),
            t => t,
        }
    }

    /// Writes the value of `r` into `into`.
    pub(crate) fn read_into(&mut self, r: Reg, into: Rd) {
        let n = r.number();
        match Self::mapped(n) {
            Some(host) => mov(self, into, host),
            None if n == 15 => {
                let pc = self.site.pc.wrapping_add(4).cast_signed();
                mov_imm(self, into, pc);
            }
            None => {
                let at = super::reg_field(n);
                asm!(self; mov Rd(into.id()), DWORD [BYTE r14 + at]);
            }
        }
    }

    /// Where an instruction computes the value it writes into `d`: d's host register, unless d is SP, whose write
    /// is aligned, or lives in its state word; else a scratch.
    pub(crate) fn target(&mut self, d: RegNotPc) -> Rd {
        match Self::mapped(d.number()) {
            Some(host) if d.number() != 13 => host,
            _ => self.scratch(),
        }
    }

    /// Writes `value` into `d`; SP keeps bits 1:0 zero [DDI0553 rB.z §B3.8 p.79] [100230 r1p0-08 §C.3 p.121].
    pub(crate) fn write(&mut self, d: RegNotPc, value: Rd) {
        let n = d.number();
        match Self::mapped(n) {
            Some(host) if n == 13 => {
                mov(self, host, value);
                self.clobber();
                asm!(self; and Rd(host.id()), -4);
            }
            Some(host) if host == value => {}
            Some(host) => mov(self, host, value),
            None => {
                let at = super::reg_field(n);
                asm!(self; mov DWORD [BYTE r14 + at], Rd(value.id()));
            }
        }
    }

    // ---- the instruction's context ----

    /// The instruction's address.
    pub(crate) const fn pc(&self) -> u32 {
        self.site.pc
    }

    /// Whether the DSP extension is present [DDI0553 rB.z §C2.4.138 p.785 to §C2.4.293 p.1010]: the only reader of
    /// the option on the emitters' side, for MRS and MSR, which access GE only with it [DDI0553 rB.z §C2.4.125 p.756,
    /// §C2.4.126 p.762]. Every other instruction of the extension is resolved by its effects' `dsp` mark before it is
    /// written.
    pub(crate) const fn dsp(&self) -> bool {
        self.dsp
    }

    /// The implemented bits of BASEPRI, its top priority bits [DDI0553 rB.z §B3.13 p.94], for MSR.
    pub(crate) const fn basepri_mask(&self) -> u32 {
        self.basepri_mask
    }

    /// The flags written here that the block reads before it writes them again: the liveness pass's.
    pub(crate) const fn flags_read(&self) -> Flags {
        self.site.live
    }

    /// `InITBlock()` [DDI0553 rB.z §E2.1.224 p.2017].
    pub(crate) const fn in_it_block(&self) -> bool {
        self.itstate.in_block()
    }

    /// Sets ITSTATE for the next instruction: IT's write [DDI0553 rB.z §C2.4.66 p.645].
    pub(crate) const fn set_itstate(&mut self, itstate: u8) {
        self.observed.sets_itstate = Some(itstate);
    }

    // ---- exits ----

    /// The logic of the FPU.
    pub(super) const fn unit(&self) -> &'static dyn Unit {
        self.fpu.unit()
    }

    /// The bits of CONTROL that MRS reads and MSR writes: the FPU's.
    pub(crate) fn control_bits(&self) -> i32 {
        self.unit().control_bits().cast_signed()
    }

    /// After a change of the mode or of CONTROL: the next FP instruction runs the check; no code without an FPU.
    pub(crate) fn check_again(&mut self) {
        self.unit().check_again(self);
    }

    /// Before an exit or an access: every flag and ITSTATE `itstate` in the state words.
    pub(super) fn leave(&mut self, itstate: u8) {
        self.store_all();
        self.sync_itstate(itstate);
    }

    /// The ITSTATE state word set to `itstate`, unless it holds it.
    pub(super) fn sync_itstate(&mut self, itstate: u8) {
        if self.it_word != Some(itstate) {
            let at = field!(itstate);
            asm!(self; mov DWORD [r14 + at], i32::from(itstate));
            self.it_word = Some(itstate);
        }
    }

    /// The block's cycles before the instruction, the instruction's, and the refill if `refill`.
    const fn cycles(&self, refill: bool) -> u32 {
        let own = self.site.cycles.saturating_add(self.site.cost);
        if refill {
            own.saturating_add(self.site.refill)
        } else {
            own
        }
    }

    /// A taken branch to `target` (`BranchTo` [DDI0553 rB.z §E2.1.35 p.1938]): a pc write ends any IT block.
    pub(crate) fn branch(&mut self, target: u32) {
        self.observed.writes_pc = true;
        self.leave(0);
        let cycles = self.cycles(true);
        self.exit_direct(target, cycles);
        self.ended = true;
    }

    /// A branch to the address in `value`. With [`Interworking::Bx`], `BranchReturn` and `LoadWritePC` [DDI0553 rB.z
    /// §E2.1.34 p.1937, §E2.1.272 p.2035]: bit 0 sets EPSR.T; an address with the prefix 0xFF goes to the indirect table,
    /// also with bit 0 clear, where the block at it is the return block, which in Thread mode takes it as the address it
    /// is (`IsReturn` [§E2.1.263 p.2033]), EPSR.T as bit 0 set it; any other with bit 0 clear raises INVSTATE at it. With
    /// [`Interworking::Call`], `BranchCall` [§E2.1.33 p.1937]: bit 0 sets EPSR.T too, and an address with the prefix takes
    /// the fetch's fault, since `FetchInstr` fetches before it tests EPSR.T [§E2.1.137 p.1981]. Without, `BranchTo` clears
    /// bit 0 [§E2.1.35 p.1938], and an address with the prefix takes the fetch's fault too; a table branch's target lies
    /// below it.
    pub(crate) fn branch_indirect(&mut self, value: Rd, interworking: Interworking) {
        self.observed.writes_pc = true;
        self.leave(0);
        if value.host() != HostReg::Rax {
            mov(self, Rd(Index::RAX), value);
        }
        let cycles = self.cycles(true);
        self.flags.forget_host();
        let table = self.out.asm().new_dynamic_label();
        match interworking {
            Interworking::Bx => {
                let (thumb, t) = (self.out.asm().new_dynamic_label(), field!(t));
                asm!(self
                    ; test al, 1 ; jnz =>thumb
                    ; mov DWORD [r14 + t], 0
                    ; cmp eax, EXC_RETURN_PREFIX.cast_signed() ; jae =>table
                );
                // #[gamma::skip(stmt.delete_call, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                self.exit_raise(Raise::Target(HostReg::Rax), cycles);
                asm!(self; =>thumb ; and eax, -2);
            }
            Interworking::Call => {
                let asm = self.out.asm();
                let (thumb, fault, ok) = (
                    asm.new_dynamic_label(),
                    asm.new_dynamic_label(),
                    asm.new_dynamic_label(),
                );
                let t = field!(t);
                asm!(self
                    ; test al, 1 ; jnz =>thumb
                    ; mov DWORD [r14 + t], 0
                    ; cmp eax, EXC_RETURN_PREFIX.cast_signed() ; jae =>fault
                );
                // #[gamma::skip(stmt.delete_call, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                self.exit_raise(Raise::Target(HostReg::Rax), cycles);
                asm!(self
                    ; =>thumb ; and eax, -2
                    ; cmp eax, EXC_RETURN_PREFIX.cast_signed() ; jb =>ok
                    ; =>fault
                );
                self.fetch_fault(cycles);
                asm!(self; =>ok);
            }
            Interworking::No => {
                let ok = self.out.asm().new_dynamic_label();
                asm!(self
                    ; and eax, -2
                    ; cmp eax, EXC_RETURN_PREFIX.cast_signed() ; jb =>ok
                );
                self.fetch_fault(cycles);
                asm!(self; =>ok);
            }
            Interworking::Table => asm!(self; and eax, -2),
        }
        asm!(self; =>table);
        self.exit_indirect(HostReg::Rax, cycles);
        self.ended = true;
    }

    /// The fault of the fetch from the address in eax, one with the prefix 0xFF, in the System region, execute-never
    /// [DDI0553 rB.z §E2.1.102 p.1961 lines 13-29]: IACCVIOL, raised there after `cycles` of the block.
    pub(super) fn fetch_fault(&mut self, cycles: u32) {
        let (exception, ret) = (field!(exception), field!(ret));
        let violation = u32::from(Exception::InstructionAccessViolation).cast_signed();
        asm!(self
            ; mov DWORD [r14 + exception], violation
            ; mov DWORD [r14 + ret], eax
        );
        self.exit_raise(Raise::Exception(self.site.pc), cycles);
    }

    /// BKPT [DDI0553 rB.z §B13.4.1 p.322]: with halting debug enabled the core halts at it, the state as before it,
    /// through the exit of a changed state; else it raises `DebugMonitor`, which escalates. The instruction's cycles
    /// charged [DDI0553 rB.z §C2.4.25 p.579].
    pub(crate) fn breakpoint(&mut self) {
        let itstate = self.itstate.bits();
        self.leave(itstate);
        let (pc, cycles) = (self.site.pc, self.cycles(false));
        let (halting, execution) = (field!(halting_debug), field!(execution_state));
        let raise = self.out.asm().new_dynamic_label();
        self.flags.forget_host();
        asm!(self
            ; cmp DWORD [r14 + halting], 0 ; je =>raise
            ; mov DWORD [r14 + execution], u32::from(ExecutionState::Halted).cast_signed()
        );
        self.exit_raise(Raise::State(pc), cycles);
        asm!(self; =>raise);
        self.raise_at(Exception::DebugEvent, pc, cycles);
        self.ended = true;
    }

    /// Leaves for the engine at the next instruction, the state changed without an exception: the flags and the
    /// advanced ITSTATE in their words, the instruction's cycles charged, through the exit of a changed state, where the
    /// engine asks [`Translate::execution`](sim::Translate::execution) where the core goes on: the instructions that can
    /// unmask an interrupt or change whether the core runs. The answer takes an exception that the change made due.
    pub(crate) fn stop(&mut self) {
        let itstate = self.itstate.advance().bits();
        self.leave(itstate);
        let (next, cycles) = (self.site.next, self.cycles(false));
        self.exit_raise(Raise::State(next), cycles);
        self.ended = true;
    }

    /// Raises `exception` with the next instruction's address as its return address, as [`Emitter::stop`] leaves
    /// otherwise: SVC, whose return address is the next instruction's, also where it escalates [DDI0553 rB.z §C1.3.7
    /// p.465] [DDI0553 rB.z §B3.18 p.105].
    pub(crate) fn raise_after(&mut self, exception: Exception) {
        let itstate = self.itstate.advance().bits();
        self.leave(itstate);
        let (next, cycles) = (self.site.next, self.cycles(false));
        self.raise_at(exception, next, cycles);
        self.ended = true;
    }

    /// Raises `exception` at the instruction, its return address [DDI0553 rB.z §B3.18 p.105]: the state as before it, the
    /// instruction's cycles charged.
    pub(crate) fn raise(&mut self, exception: Exception) {
        let itstate = self.itstate.bits();
        self.leave(itstate);
        let (pc, cycles) = (self.site.pc, self.cycles(false));
        self.raise_at(exception, pc, cycles);
        self.ended = true;
    }

    /// Writes `exception` and its return address `ret` into the state and leaves by the exception exit, which the engine
    /// chains to the exception block, after `cycles` of the block.
    pub(super) fn raise_at(&mut self, exception: Exception, ret: u32, cycles: u32) {
        let (at, back) = (field!(exception), field!(ret));
        asm!(self
            ; mov DWORD [r14 + at], u32::from(exception).cast_signed()
            ; mov DWORD [r14 + back], ret.cast_signed()
        );
        // #[gamma::skip(expr.increment, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        self.exit_raise(Raise::Exception(ret), cycles);
    }

    // ---- conditions ----

    /// Runs `body` where `cond` holds [DDI0553 rB.z §E2.1.56 p.1945]; the test clobbers rax and rcx. The two paths join
    /// with the flags tracked alike: where they differ, both store them first. Neither has dropped one: the instruction
    /// keeps every flag.
    pub(crate) fn if_condition(&mut self, cond: Cond, body: impl FnOnce(&mut Self)) {
        let skip = self.test(cond);
        body(self);
        self.join(skip);
    }

    /// Runs `body` where `value` is 0 (`zero`) or isn't: CBZ's and CBNZ's test [DDI0553 rB.z §C2.4.31 p.588]. The
    /// `test` changes the host flags: the flags to keep that are only there go to their words first.
    pub(crate) fn if_zero(&mut self, value: Rd, zero: bool, body: impl FnOnce(&mut Self)) {
        self.clobber();
        let label = self.out.asm().new_dynamic_label();
        let r = value.id();
        if zero {
            asm!(self ; test Rd(r), Rd(r) ; jnz =>label);
        } else {
            asm!(self ; test Rd(r), Rd(r) ; jz =>label);
        }
        self.free(value);
        let skip = Skip {
            label,
            flags: self.flags,
            it_word: self.it_word,
            fp_ready: self.fp_ready,
        };
        body(self);
        self.join(Some(skip));
    }

    /// The test of `cond` before a conditional body: the jump past it and the state the skip path has; none for AL.
    fn test(&mut self, cond: Cond) -> Option<Skip> {
        let test = cond.test()?;
        let label = self.out.asm().new_dynamic_label();
        self.jump_unless(test, cond.inverted(), label);
        Some(Skip {
            label,
            flags: self.flags,
            it_word: self.it_word,
            fp_ready: self.fp_ready,
        })
    }

    /// The join of a conditional body with the path that skipped it.
    fn join(&mut self, skip: Option<Skip>) {
        let Some(Skip {
            label: skip,
            flags,
            it_word,
            fp_ready,
        }) = skip
        else {
            return;
        };
        // The check holds where it held on every path that joins: a path that has left doesn't.
        // #[gamma::skip(logical.or_remove_left, reason = "a body that has left clears the check only where the code behind it checks again; one check more does nothing")]
        self.fp_ready = fp_ready && (self.ended || self.fp_ready);
        let before = (flags, it_word);
        if self.ended {
            asm!(self; =>skip);
            (self.flags, self.it_word) = before;
            self.ended = false;
        } else if (self.flags.joined(), self.it_word) == (flags.joined(), it_word) {
            asm!(self; =>skip);
        } else {
            let join = self.out.asm().new_dynamic_label();
            let it_word = if self.it_word == before.1 {
                before.1
            } else {
                None
            };
            self.store_all();
            asm!(self; jmp =>join ; =>skip);
            self.flags = before.0;
            self.store_all();
            asm!(self; =>join);
            // Both paths stored every flag; EFLAGS hold the skip path's only.
            self.flags.forget_host();
            self.it_word = it_word;
        }
    }

    /// The register of the condition's test, read as `observed`.
    pub(super) fn note_reads(&mut self, flags: Flags) {
        self.observed.reads = self.observed.reads | flags;
    }

    /// Records the flags a flag setter wrote.
    pub(super) fn note_writes(&mut self, flags: Flags) {
        self.observed.writes = (self.observed.writes.0 | flags, Writes::Always);
    }
}

impl Assemble for Emitter<'_> {
    fn assembler(&mut self) -> &mut Assembler {
        self.out.asm()
    }
}

/// The scope of a flag setter or of the flag-clobbering scope: the only receiver of `x86!` that may write the host
/// flags.
#[derive(Debug)]
pub(crate) struct FlagScope<'x, 'o>(pub(super) &'x mut Emitter<'o>);

impl Assemble for FlagScope<'_, '_> {
    fn assembler(&mut self) -> &mut Assembler {
        self.0.out.asm()
    }
}

impl AssembleFlags for FlagScope<'_, '_> {}

impl FlagScope<'_, '_> {
    /// `op r, imm`, 32 bits, in its shortest form: an immediate that fits as 8 bits, which dynasm can't take for one
    /// known only at run time.
    pub(crate) fn op_imm(&mut self, op: Alu, r: Rd, imm: i32) {
        enc::alu_imm(self, op, Size::Dword, r.host(), imm);
    }
}
