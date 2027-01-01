//! Memory accesses of a byte, a halfword, or a word (specs/architecture/access-site.md, "The site"): the inline
//! test of the chip's first memory the access may take ([`sim::BlockOut::map`]: read-write first, the larger first),
//! the others in the cold path, then the call of the engine's access through [`sim::BlockOut::read`] and
//! [`sim::BlockOut::write`], which takes it through the core's alignment and the chip, and leaves the block at its
//! fault. A read compares against its memory's end and a write against the block's write limit, below the code
//! translated from its targets, each an immediate (specs/architecture/access-site.md, "The write limits and the
//! lowering"); on a chip that lists an interceptor each against a word of the context ([`sim::BlockOut::limit_at`]). The
//! memory's bytes lie at the host address of its context word, which the engine writes at an entry. An access that may
//! be unaligned takes a memory inline only where every byte of it is Normal memory, where one host access
//! gives what its transfers give. Before an access, the flags and ITSTATE go to their state words, so a fault leaves
//! the state as before the instruction; the access clobbers every scratch register. A load of several words stages them
//! on the stack until the last access, so no register is written before it. Every cold path is written at the stack's
//! depth of the code that jumps to it ([`ColdLabel`]).
//!
//! ```text
//!       lea ecx, [rax - base] ; cmp ecx, len - 4 ; ja cold     the first memory, a word load
//!       mov rdx, [rsp + D + host] ; mov eax, [rdx + rcx]       (a store: cmp ecx, limit ; jae cold; both, on a chip
//!                                                               that lists an interceptor: cmp ecx, [rsp + D + at])
//! back: ...
//! cold: the next memories, each as the first, then jmp back
//! slow: the engine's access ; jmp back
//! ```

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::__private::enc::{self, Index, Mem, Size};
use sim::Align;
use sim::desc::RegNotPc;
use sim::memory::{MapAccess, Width};
use sim::{AccessForm, BlockOut, ColdLabel, Direction, EndTo, FaultExit, HostReg, MapRange, Stage};

use super::Site;
use super::emitter::{Emitter, Privilege, Rd, asm, mov};
use super::fp::Check;
use super::native::Guarded;
use crate::exceptions::BFARVALID;
use crate::memory_map::normal;
use crate::scs::SCS;
use crate::{Exception, Resolution, Unpredictable};

/// The alignment in bytes of the address a load of the pc needs where the core doesn't execute another
/// ([`Emitter::unless_aligned_pc_load`], `Unpredictable::UnalignedPcLoad`): a word's.
pub(crate) const PC_LOAD_ALIGNMENT: u32 = 4;

/// How a load of a byte or a halfword fills the word: `ZeroExtend` or `SignExtend` [DDI0553 rB.z §E2.1.417 p.2085,
/// §E2.1.382 p.2074].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Extend {
    /// With zeros.
    Zero,
    /// With the top bit.
    Sign,
}

/// The address of a load of several words: a register plus an offset, or a constant (a literal's,
/// `Align(PC, 4)` plus or minus its offset).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Base {
    /// The register's value plus the offset.
    Reg(RegNotPc, i32),
    /// The address.
    Address(u32),
}

/// An access as its site sees it: its width, whether it writes, and the alignment it asks of the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Form {
    width: Width,
    write: bool,
    align: Align,
}

impl Form {
    /// A word's load, or its store if `write`, of an exception's frame or an FP context.
    const fn word(write: bool) -> Self {
        Self {
            width: Width::W32,
            write,
            align: Align::Any,
        }
    }

    /// Whether the access reads or writes.
    const fn direction(self) -> Direction {
        if self.write {
            Direction::Write
        } else {
            Direction::Read
        }
    }

    /// Whether the access may take `memory` inline: one plain for its direction; for an access that may be unaligned,
    /// one of Normal memory alone.
    fn takes(self, memory: &MapRange) -> bool {
        let unaligned = self.align == Align::Any && self.width != Width::W8;
        (!self.write || memory.access == MapAccess::ReadWrite)
            && (!unaligned || normal(memory.base, memory.len))
    }
}

/// What an access passes to the engine's access: nothing, for a load where no load changes translated code; else the
/// exit of its instruction where it changes translated code ([`sim::BlockOut::changed_exit`]), its cold path's, none
/// where no code follows its instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Passes {
    Nothing,
    Exit,
}

/// The cold path of an instruction, written after the block's code, the exit of a change of code of its instruction,
/// which an access that passes one passes ([`Passes`]), and whether it belongs to the cold copy of an instruction, whose
/// exits leave for the engine ([`Emitter::copy`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cold {
    path: Path,
    exit: Option<DynamicLabel>,
    copy: bool,
}

impl Cold {
    /// The cold path of `path`, its instruction's exit not known yet.
    pub(super) const fn of(path: Path) -> Self {
        Self {
            path,
            exit: None,
            copy: false,
        }
    }

    /// Its instruction's exit of a change of code, `exit`.
    pub(crate) const fn pass(&mut self, exit: DynamicLabel) {
        self.exit = Some(exit);
    }
}

/// The code of a cold path.
#[derive(Clone, Copy, Debug)]
pub(super) enum Path {
    /// An access the first memory doesn't hold: the other memories, then the engine's access; a load's value filled as
    /// `extend` says.
    Access {
        cold: ColdLabel,
        slow: ColdLabel,
        back: DynamicLabel,
        form: Form,
        extend: Extend,
        fault: FaultExit,
        passes: Passes,
        /// Where its end of the run leads ([`sim::Layout::ends_runs`]); in a copy, the label of its entry after its call.
        end: Option<EndTo>,
        /// Whether it is unprivileged in every mode, which the core's own registers refuse
        /// ([`Emitter::refuse_unprivileged`]).
        unprivileged: bool,
    },
    /// A load of the pc from an address that isn't a multiple of 4, unless the core executes it: a NOP (`nop`) or
    /// UNDEFINSTR at `site`, `next_it` the ITSTATE after it.
    UnalignedPcLoad {
        label: ColdLabel,
        nop: bool,
        site: Site,
        it: u8,
        next_it: u8,
    },
    /// An FP check that found the state's word `ready` 0.
    FpCheck(Check),
    /// An FP operation that its guard refused.
    Native(Guarded),
}

impl Emitter<'_> {
    /// Where a fault of the instruction stops the run.
    const fn fault(&self) -> FaultExit {
        FaultExit {
            pc: self.site.pc,
            cycles: self.site.cycles,
        }
    }

    /// Before an access: the state words exact, as before the instruction.
    pub(super) fn before_access(&mut self) {
        self.observed.memory = true;
        let itstate = self.itstate.bits();
        self.leave(itstate);
        self.flags.forget_host();
    }

    /// The host address in rax of an exception's frame of 8 words at SP, `sp`, in the memory of
    /// [`Self::frame_memory`]; to `slow` where the memory doesn't hold the whole frame below its limit
    /// ([`Self::below_frame_limit`]), by one test. Whether there is such a memory; without one it writes no code.
    pub(super) fn frame_address(&mut self, sp: Rd, write: bool, slow: DynamicLabel) -> bool {
        let Some((k, memory)) = self.frame_memory(write) else {
            // #[gamma::skip(return_value.default, reason = "the default of a bool is the false it returns")]
            return false;
        };
        let (sp, base) = (sp.id(), memory.base.wrapping_neg().cast_signed());
        asm!(self ; lea ecx, [Rq(sp) + base]);
        self.below_frame_limit((k, memory), (write, BlockOut::FRAME), slow);
        let host = self.out.context_at(memory.host);
        asm!(self ; mov rax, QWORD [rsp + host] ; add rax, rcx);
        true
    }

    /// The first memory of the map that takes a word's load, or a word's store if `write`, inline, with its index: the
    /// one whose bytes an exception's frame and an FP context move to and from in place.
    pub(super) fn frame_memory(&mut self, write: bool) -> Option<(usize, MapRange)> {
        self.memory(Form::word(write), 0)
    }

    /// To `slow` where `memory`, memory `k` of the map, doesn't hold `bytes` bytes, a frame's 8 words or the 17 of an FP
    /// context, from the offset in ecx on, which it keeps, all below its limit for loads, or for stores if `write`. One
    /// test of the first byte's offset against the frame's limit in the context ([`BlockOut::frame_limit_at`]), or
    /// against an immediate: for a load the memory's length less the bytes, for a store the word's write limit less the
    /// other words ([`BlockOut::write_limit`]). An FP context has no limit of its own in the context: the offset of its
    /// last word is tested against a word's limit ([`BlockOut::limit_at`]), after a test that it didn't wrap past 0,
    /// where the first byte lies below the memory.
    pub(super) fn below_frame_limit(
        &mut self,
        (k, memory): (usize, MapRange),
        (write, bytes): (bool, u32),
        slow: DynamicLabel,
    ) {
        let (form, others) = (Form::word(write), bytes - 4);
        let direction = form.direction();
        if let Some(at) = self.out.frame_limit_at(k, direction)
            && bytes == BlockOut::FRAME
        {
            asm!(self ; cmp ecx, DWORD [rsp + at] ; jae =>slow);
        } else if let Some(at) = self.out.limit_at(k, direction, form.width) {
            let last = others.cast_signed();
            asm!(self
                ; add ecx, last ; jc =>slow
                ; cmp ecx, DWORD [rsp + at] ; jae =>slow
                ; sub ecx, last
            );
        } else {
            let below = if write {
                self.out.write_limit(k, form.width).saturating_sub(others)
            } else {
                (memory.len - bytes).saturating_add(1)
            };
            asm!(self ; cmp ecx, below.cast_signed() ; jae =>slow);
        }
    }

    /// The engine's access of the word at the address in eax, a store's of edx if `write`, a load's into eax, with no
    /// inline path, and both ways with no exit of a change of code ([`BlockOut::access_then`] of none), whether or not the
    /// chip's reads may change code: a frame's word outside the memory its test takes, a rare path; its fault stops the
    /// run at the instruction.
    pub(super) fn word_access(&mut self, write: bool) {
        let fault = self.fault();
        let direction = if write {
            Direction::Write
        } else {
            Direction::Read
        };
        let form = AccessForm::new(Width::W32, direction, Align::Any);
        self.out.access_then(form, fault, None);
    }

    /// The first memory of the map from index `from` on that `form` may take, with its index.
    fn memory(&mut self, form: Form, from: usize) -> Option<(usize, MapRange)> {
        let map = self.out.map();
        (from..map.len())
            .find(|&k| form.takes(&map[k]))
            .map(|k| (k, map[k]))
    }

    /// The test of `memory`, memory `k` of the map, and its access of `form`, to `miss` where the memory doesn't hold
    /// it: against its limit in the context, or else a read against the range's end and a write against the block's write
    /// limit, each an immediate; a load's value into eax, filled as `extend` says; a store's value, the low bytes of edx,
    /// into its bytes, at its host address.
    fn access_memory(
        &mut self,
        (k, memory): (usize, MapRange),
        form: Form,
        (extend, miss): (Extend, DynamicLabel),
    ) {
        let base = memory.base.wrapping_neg().cast_signed();
        asm!(self ; lea ecx, [rax + base]);
        if let Some(at) = self.out.limit_at(k, form.direction(), form.width) {
            asm!(self ; cmp ecx, DWORD [rsp + at] ; jae =>miss);
        } else if form.write {
            let limit = self.out.write_limit(k, form.width).cast_signed();
            asm!(self ; cmp ecx, DWORD limit ; jae =>miss);
        } else {
            let last = (memory.len - form.width.bytes()).cast_signed();
            asm!(self ; cmp ecx, DWORD last ; ja =>miss);
        }
        let into = if form.write {
            HostReg::Rax
        } else {
            HostReg::Rdx
        };
        let host = self.out.context_at(memory.host);
        enc::load(self, Size::Qword, into, Mem::base(BlockOut::CONTEXT, host));
        match (form.write, form.width, extend) {
            (false, Width::W8, Extend::Zero) => asm!(self; movzx eax, BYTE [rdx + rcx]),
            (false, Width::W8, Extend::Sign) => asm!(self; movsx eax, BYTE [rdx + rcx]),
            (false, Width::W16, Extend::Zero) => asm!(self; movzx eax, WORD [rdx + rcx]),
            (false, Width::W16, Extend::Sign) => asm!(self; movsx eax, WORD [rdx + rcx]),
            (false, _, _) => asm!(self; mov eax, DWORD [rdx + rcx]),
            (true, Width::W8, _) => asm!(self; mov BYTE [rax + rcx], dl),
            (true, Width::W16, _) => asm!(self; mov WORD [rax + rcx], dx),
            (true, _, _) => asm!(self; mov DWORD [rax + rcx], edx),
        }
    }

    /// The access of `form` at the address in eax, a store's value in edx: an alignment it asks for tested first, then
    /// the first memory it may take inline, the others in its cold path; a load's value into eax, filled as `extend`
    /// says.
    fn access(&mut self, form: Form, extend: Extend) {
        let (cold, slow) = (self.out.cold_label(), self.out.cold_label());
        let back = self.out.asm().new_dynamic_label();
        if form.align == Align::Natural && form.width != Width::W8 {
            let low = form.width.bytes().cast_signed() - 1;
            asm!(self ; test eax, low ; jnz =>slow.label());
        }
        if let Some((k, memory)) = self.memory(form, 0) {
            self.access_memory((k, memory), form, (extend, cold.label()));
        } else {
            asm!(self; jmp =>cold.label());
        }
        asm!(self; =>back);
        let fault = self.fault();
        let passes = if form.write || self.out.reads_change() {
            Passes::Exit
        } else {
            Passes::Nothing
        };
        let end = self.access_end();
        let unprivileged = self.privilege == Privilege::ForcedUnprivileged;
        self.push_cold(Cold::of(Path::Access {
            cold,
            slow,
            back,
            form,
            extend,
            fault,
            passes,
            end,
            unprivileged,
        }));
    }

    /// The value of `width` at the address in eax into eax, filled as `extend` says.
    fn load_value(&mut self, width: Width, extend: Extend, align: Align) {
        let form = Form {
            width,
            write: false,
            align,
        };
        self.access(form, extend);
    }

    /// The value of `width` at the address in `addr`, which is rax, filled as `extend` says, in rax, the only scratch
    /// register in use after it. An instruction's address is its first scratch register ([`Emitter::address`]).
    // Inlined into the loads' emits: called, it costs CoreMark's compile 4 200 host instructions (./x bench).
    #[inline]
    pub(crate) fn load(&mut self, width: Width, extend: Extend, align: Align, addr: Rd) -> Rd {
        let in_rax = (addr.host() == HostReg::Rax).then_some(());
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: address-in-rax (a load's address is its instruction's first scratch)"
        )]
        in_rax.expect("the address of a load is in rax");
        self.before_access();
        self.load_value(width, extend, align);
        let data = Rd(Index::RAX);
        self.after_access(true);
        data
    }

    /// Stores the low `width` bytes of `value` at the address in `addr`; no scratch register is in use after it.
    pub(crate) fn store(&mut self, width: Width, align: Align, addr: Rd, value: Rd) {
        self.before_access();
        self.observed.writes_memory = true;
        let (rax, rdx) = (Rd(Index::RAX), Rd(Index::RDX));
        if addr == rdx && value == rax {
            asm!(self; xchg eax, edx);
        } else if value == rax {
            asm!(self; mov edx, eax);
            mov(self, rax, addr);
        } else {
            if addr != rax {
                mov(self, rax, addr);
            }
            mov(self, rdx, value);
        }
        let form = Form {
            width,
            write: true,
            align,
        };
        self.access(form, Extend::Zero);
        self.after_access(false);
    }

    /// Loads the `count` words, at most 16, from `base` on into a stage, each of the alignment `align`, every access before
    /// any register write; [`Emitter::staged`] reads them, [`Emitter::unstage`] ends the stage.
    pub(crate) fn load_multiple(&mut self, base: Base, count: u32, align: Align) -> Stage {
        self.before_access();
        let stage = self.out.stage();
        for k in 0..count {
            let at = (4 * k).cast_signed();
            match base {
                Base::Reg(n, offset) => {
                    let b = self.reg(n.into());
                    self.lea(Rd(Index::RAX), b, offset.wrapping_add(at));
                }
                Base::Address(address) => {
                    let address = address.wrapping_add(4 * k).cast_signed();
                    asm!(self; mov eax, address);
                }
            }
            self.load_value(Width::W32, Extend::Zero, align);
            asm!(self; mov DWORD [rsp + at], eax);
            self.after_access(false);
        }
        stage
    }

    /// Word `k` of the open `stage` in a scratch register.
    pub(crate) fn staged(&mut self, _stage: &Stage, k: u32) -> Rd {
        let s = self.scratch();
        let offset = (4 * k).cast_signed();
        enc::load(
            self,
            Size::Dword,
            s.host(),
            Mem::base(BlockOut::CONTEXT, offset),
        );
        s
    }

    /// Ends `stage`.
    pub(crate) fn unstage(&mut self, stage: Stage) {
        self.out.unstage(stage);
    }

    /// The load of the pc from the address in `addr`, accessed already, resolved as the core's table says where the
    /// address isn't a multiple of 4 (`Unpredictable::UnalignedPcLoad`), before any register write: executed on, or
    /// a cold path that raises UNDEFINSTR or ends the instruction as a NOP. The case is known only at run time, past
    /// the condition test, so `UndefinedFirst` raises as `UndefinedAfterCondition` does.
    pub(crate) fn unless_aligned_pc_load(&mut self, addr: Rd) {
        let resolution = (self.resolutions)(Unpredictable::UnalignedPcLoad);
        if resolution == Resolution::Execute {
            return;
        }
        let label = self.out.cold_label();
        let low = (PC_LOAD_ALIGNMENT - 1).cast_signed();
        asm!(self ; test Rd(addr.id()), low ; jnz =>label.label());
        // Outside an IT block, ITSTATE 0 advances to 0.
        let next_it = self.itstate.advance().bits();
        let it = self.itstate.bits();
        self.push_cold(Cold::of(Path::UnalignedPcLoad {
            label,
            nop: resolution == Resolution::Nop,
            site: self.site,
            it,
            next_it,
        }));
    }

    /// Keeps the cold path `cold`, written after the block's code, of the cold copy that is being written, if any.
    pub(super) fn push_cold(&mut self, mut cold: Cold) {
        cold.copy = self.ending;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: cold-paths-bounded (an instruction writes at most \
                      `COLDS_PER_INSTRUCTION` cold paths, a block at most the cap's instructions)"
        )]
        self.cold
            .try_push(cold)
            .expect("a block's cold paths fit their bound");
    }

    /// Writes the cold path `cold` at the depth of the code that jumps to it; one of a cold copy leaves for the
    /// engine at its exits ([`Emitter::copy`]).
    pub(super) fn write_cold(&mut self, cold: Cold) {
        let exit = cold.exit;
        self.ending = cold.copy;
        match cold.path {
            Path::Access {
                cold,
                slow,
                back,
                form,
                extend,
                fault,
                passes,
                end,
                unprivileged,
            } => {
                self.out.bind_cold(cold);
                self.other_memories(form, (back, extend));
                let signed = !form.write && form.width != Width::W32 && extend == Extend::Sign;
                let served = (signed && self.out.routines().is_some())
                    .then(|| self.out.asm().new_dynamic_label());
                self.routine(form, served.unwrap_or(back));
                self.out.bind_cold(slow);
                if unprivileged {
                    self.refuse_unprivileged(form.width, fault);
                }
                self.call(form, (fault, passes, exit), end);
                // An access of a copy goes on here, also where that access ended the run or asked for the engine.
                if let Some(EndTo::Label(entry)) = end {
                    asm!(self; =>entry);
                    self.out.entry(entry);
                }
                if let Some(served) = served {
                    asm!(self; =>served);
                }
                match (form.write, form.width, extend) {
                    (false, Width::W8, Extend::Sign) => asm!(self; movsx eax, al),
                    (false, Width::W16, Extend::Sign) => asm!(self; movsx eax, ax),
                    _ => {}
                }
                asm!(self; jmp =>back);
            }
            Path::UnalignedPcLoad {
                label,
                nop,
                site,
                it,
                next_it,
            } => self.unaligned_pc_load(label, nop, (site, it, next_it)),
            Path::FpCheck(check) => self.write_fp_check(check),
            Path::Native(guarded) => self.write_guarded(&guarded),
        }
        // #[gamma::skip(stmt.delete_assign, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        // #[gamma::skip(literal.bool_flip, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
        self.ending = false;
    }

    /// Makes the accesses of the instruction being written unprivileged in every mode, `Privilege_ForcedUnpriv`
    /// [DDI0553 rB.z §E2.1.301 p.2045]: LDRT, STRT, and the others. Without an MPU privilege changes an access only at
    /// the core's own registers.
    pub(crate) const fn unprivileged(&mut self) {
        self.privilege = Privilege::ForcedUnprivileged;
    }

    /// The bus fault of an unprivileged access of `width` at the address in eax where it is one of the core's own
    /// registers [DDI0553 rB.z §B8.2 p.267], raised as the engine's access gives a fault: BFAR the address [§D1.2.6
    /// p.1466], or an earlier fault's while BFARVALID is set, as [`Translate::fault`](sim::Translate::fault) keeps it, the
    /// instruction `fault`'s, its cycles not charged; the access stored the flags and ITSTATE. Past it
    /// where the address is another, or one that `width` doesn't divide, which the core's alignment refuses first
    /// [§E2.1.419 p.2088 lines 40-47]. Clobbers ecx and the host flags.
    fn refuse_unprivileged(&mut self, width: Width, fault: FaultExit) {
        let first = SCS.start.wrapping_neg().cast_signed();
        let (len, low) = (SCS.end - SCS.start, width.bytes() - 1);
        let (cfsr, bfar) = (field!(cfsr), field!(bfar));
        let valid = BFARVALID.cast_signed();
        let past = self.out.asm().new_dynamic_label();
        asm!(self
            ; lea ecx, [rax + first]
            ; cmp ecx, len.cast_signed() ; jae =>past
            ; test eax, low.cast_signed() ; jnz =>past
            ; test DWORD [r14 + cfsr], valid ; jnz >kept
            ; mov DWORD [r14 + bfar], eax
            ; kept:
        );
        self.raise_at(Exception::PreciseBusError, fault.pc, fault.cycles);
        asm!(self; =>past);
    }

    /// The memories after the first that `form` may take, each tested in turn, a hit's access done and a jump `back`; a
    /// load's value filled as `extend` says.
    fn other_memories(&mut self, form: Form, (back, extend): (DynamicLabel, Extend)) {
        let mut next = self.memory(form, 0).map(|(k, _)| k + 1);
        while let Some((k, memory)) = next.and_then(|from| self.memory(form, from)) {
            let miss = self.out.asm().new_dynamic_label();
            self.access_memory((k, memory), form, (extend, miss));
            asm!(self ; jmp =>back ; =>miss);
            next = Some(k + 1);
        }
    }

    /// The call of the routine of `form`'s direction and width, where the chip has small ranges, and a jump to `served`
    /// where it served the access, CF set.
    fn routine(&mut self, form: Form, served: DynamicLabel) {
        if let Some(slots) = self.out.routines() {
            let slots = if form.write { slots.write } else { slots.read };
            let at = self.out.context_at(slots[MapRange::limit(form.width)]);
            asm!(self ; call QWORD [rsp + at] ; jb =>served);
        }
    }

    /// The engine's access of `form`: its fault leaves at `fault`; it passes the exit `passes` names; where it ended the
    /// run, it leads to `end`, after the same access in the cold copy of its instruction.
    fn call(
        &mut self,
        form: Form,
        (fault, passes, exit): (FaultExit, Passes, Option<DynamicLabel>),
        end: Option<EndTo>,
    ) {
        let access = AccessForm::new(form.width, form.direction(), form.align);
        self.out.end_at(end);
        match passes {
            Passes::Exit if form.write && exit.is_none() => {
                self.out.write(form.width, form.align, fault);
            }
            Passes::Exit => self.out.access_then(access, fault, exit),
            Passes::Nothing => self.out.read(form.width, form.align, fault),
        }
    }

    /// The cold path of a load of the pc from an unaligned address at `label`: a NOP if `nop`, ITSTATE `next_it` after
    /// it, else UNDEFINSTR at `site`, whose ITSTATE is `it`.
    fn unaligned_pc_load(
        &mut self,
        label: ColdLabel,
        nop: bool,
        (site, it, next_it): (Site, u8, u8),
    ) {
        // The access left every flag and ITSTATE in the state words, the state as before the instruction.
        self.out.bind_cold(label);
        if nop {
            let at = field!(itstate);
            asm!(self; mov DWORD [r14 + at], i32::from(next_it));
            // #[gamma::skip(stmt.delete_assign, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            // #[gamma::skip(option.some_to_none, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            self.it_word = Some(next_it);
            let cycles = site.cycles.saturating_add(site.cost);
            self.exit_direct(site.next, cycles);
        } else {
            // #[gamma::skip(stmt.delete_assign, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            // #[gamma::skip(option.some_to_none, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            // #[gamma::skip(expr.increment, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
            self.it_word = Some(it);
            let cycles = site.cycles.saturating_add(site.exception);
            self.raise_at(Exception::UndefInstr, site.pc, cycles);
        }
    }
}
