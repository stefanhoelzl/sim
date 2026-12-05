//! Memory accesses of a byte, a halfword, or a word: each one a call of the engine's access through
//! [`sim::BlockOut::read`] and [`sim::BlockOut::write`], which takes it through the core's alignment and the chip, and
//! leaves the block at its fault. Before an access, the flags and ITSTATE go to their state words, so a fault leaves the
//! state as before the instruction; the access clobbers every scratch register. A load of several words stages them
//! on the stack until the last access, so no register is written before it. Every cold path is written at the stack's
//! depth of the code that jumps to it ([`ColdLabel`]).

use dynasmrt::{DynasmApi, DynasmLabelApi};
use sim::__private::enc::{self, Index, Mem, Size};
use sim::Align;
use sim::desc::RegNotPc;
use sim::memory::Width;
use sim::{BlockOut, ColdLabel, FaultExit, HostReg, Raise, Stage};

use super::Site;
use super::emitter::{Emitter, Rd, asm, mov};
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

/// The cold path of an instruction, written after the block's code: a load of the pc from an address that isn't a
/// multiple of 4, unless the core executes it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cold {
    /// Where the load's test jumps to.
    label: ColdLabel,
    /// A NOP, or else UNDEFINSTR, at `site`.
    nop: bool,
    /// The instruction's site.
    site: Site,
    /// The ITSTATE after the instruction.
    next_it: u8,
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
    fn before_access(&mut self) {
        self.observed.memory = true;
        let itstate = self.itstate.bits();
        self.leave(itstate);
        self.flags.forget_host();
    }

    /// The value of `width` at the address in eax into eax, filled as `extend` says, through the engine's access.
    fn load_value(&mut self, width: Width, extend: Extend, align: Align) {
        let fault = self.fault();
        self.out.read(width, align, fault);
        match (width, extend) {
            (Width::W8, Extend::Sign) => asm!(self; movsx eax, al),
            (Width::W16, Extend::Sign) => asm!(self; movsx eax, ax),
            _ => {}
        }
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

    /// Stores the low `width` bytes of `value` at the address in `addr` through the engine's access; no scratch
    /// register is in use after it.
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
        let fault = self.fault();
        self.out.write(width, align, fault);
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
        self.push_cold(Cold {
            label,
            nop: resolution == Resolution::Nop,
            site: self.site,
            next_it,
        });
    }

    /// Keeps the cold path `cold`, written after the block's code.
    fn push_cold(&mut self, cold: Cold) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: cold-paths-bounded (an instruction writes at most \
                      `COLDS_PER_INSTRUCTION` cold paths, a block at most the cap's instructions)"
        )]
        self.cold
            .try_push(cold)
            .expect("a block's cold paths fit their bound");
    }

    /// Writes the cold path `cold` at the depth of the code that jumps to it.
    pub(super) fn write_cold(&mut self, cold: Cold) {
        let Cold {
            label,
            nop,
            site,
            next_it,
        } = cold;
        // The access left every flag and ITSTATE in the state words, the state as before the instruction.
        self.out.bind_cold(label);
        if nop {
            let at = field!(itstate);
            asm!(self; mov DWORD [r14 + at], i32::from(next_it));
            let cycles = site.cycles.saturating_add(site.cost);
            self.out.exit_direct(site.next, cycles);
        } else {
            let at = field!(exception);
            let undefined = u32::from(Exception::UndefInstr).cast_signed();
            asm!(self; mov DWORD [r14 + at], undefined);
            let cycles = site.cycles.saturating_add(site.exception);
            self.out.exit_raise(Raise::Exception(site.pc), cycles);
        }
    }
}
