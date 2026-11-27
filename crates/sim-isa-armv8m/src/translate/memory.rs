//! Memory accesses: the inline fast path into the largest read-write region (the RAM), the cold path into the largest
//! read-only one (the flash) for loads, and the slow-path call into the address space for the rest and for every
//! fault. Before an access, the flags and ITSTATE go to their state words, so a fault leaves the state as before the
//! instruction; the access clobbers every scratch register. A load of several words stages them on the stack until
//! the last access, so no register is written before it.

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::desc::RegNotPc;
use sim::memory::{Access, Align, Width};
use sim::{FaultExit, HostReg, Raise, RegionLayout};

use super::Site;
use super::emitter::{Emitter, Rd, asm};
use crate::{Armv8mSlot, Exception, Resolution, Unpredictable};

/// The bytes of the stack frame a load of several words stages them in: 16 words keep the stack aligned.
const STAGE: i32 = 64;

/// The cold path of an access, written after the block's code.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Cold {
    /// A load outside the RAM: the flash, then the slow path.
    Load {
        cold: DynamicLabel,
        slow: DynamicLabel,
        back: DynamicLabel,
        align: Align,
        fault: FaultExit,
    },
    /// A store outside the RAM: the slow path.
    Store {
        cold: DynamicLabel,
        back: DynamicLabel,
        align: Align,
        fault: FaultExit,
    },
    /// A load of the pc from an address that isn't a multiple of 4, unless the core executes it: a NOP (`nop`) or
    /// UNDEFINSTR at `site`, `next_it` the ITSTATE after it.
    UnalignedPcLoad {
        label: DynamicLabel,
        nop: bool,
        site: Site,
        next_it: u8,
    },
}

impl Emitter {
    /// The largest region of `access` that holds a word.
    fn region(&self, access: Access) -> Option<RegionLayout> {
        self.out
            .regions()
            .iter()
            .filter(|r| r.access == access && r.len >= 4)
            .max_by_key(|r| r.len)
            .copied()
    }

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

    /// `lea ecx, [rax - base]; cmp ecx, len - 4; ja label`: ecx the word's offset in `region`, else to `label`.
    fn check(&mut self, region: RegionLayout, label: DynamicLabel) {
        let (base, last) = (
            region.base.wrapping_neg().cast_signed(),
            (region.len - 4).cast_signed(),
        );
        asm!(self ; lea ecx, [rax + base] ; cmp ecx, last ; ja =>label);
    }

    /// The word at the address in eax into eax; `align` checked first.
    fn load_word(&mut self, align: Align) {
        let asm = self.out.asm();
        let (cold, slow, back) = (
            asm.new_dynamic_label(),
            asm.new_dynamic_label(),
            asm.new_dynamic_label(),
        );
        if align == Align::Natural {
            asm!(self ; test eax, 3 ; jnz =>slow);
        }
        if let Some(ram) = self.region(Access::ReadWrite) {
            self.check(ram, cold);
            let host = ram.host;
            asm!(self ; mov rdx, QWORD [r15 + host] ; mov eax, DWORD [rdx + rcx]);
        } else {
            asm!(self; jmp =>cold);
        }
        asm!(self; =>back);
        let fault = self.fault();
        self.cold.push(Cold::Load {
            cold,
            slow,
            back,
            align,
            fault,
        });
    }

    /// The word at the address in `addr`, in rax, the only scratch register in use after it.
    pub(crate) fn load(&mut self, align: Align, addr: Rd) -> Rd {
        self.before_access();
        if addr.0 != HostReg::Rax {
            asm!(self; mov eax, Rd(addr.id()));
        }
        self.load_word(align);
        let data = Rd(HostReg::Rax);
        self.after_access(true);
        data
    }

    /// Stores the word in `value` at the address in `addr`; no scratch register is in use after it.
    pub(crate) fn store(&mut self, align: Align, addr: Rd, value: Rd) {
        self.before_access();
        let (a, d) = (addr.0, value.0);
        if a == HostReg::Rdx && d == HostReg::Rax {
            asm!(self; xchg eax, edx);
        } else if d == HostReg::Rax {
            asm!(self ; mov edx, eax ; mov eax, Rd(addr.id()));
        } else {
            if a != HostReg::Rax {
                asm!(self; mov eax, Rd(addr.id()));
            }
            asm!(self; mov edx, Rd(value.id()));
        }
        let asm = self.out.asm();
        let (cold, back) = (asm.new_dynamic_label(), asm.new_dynamic_label());
        if align == Align::Natural {
            asm!(self ; test eax, 3 ; jnz =>cold);
        }
        if let Some(ram) = self.region(Access::ReadWrite) {
            self.check(ram, cold);
            let host = ram.host;
            asm!(self ; mov rax, QWORD [r15 + host] ; mov DWORD [rax + rcx], edx);
        } else {
            asm!(self; jmp =>cold);
        }
        asm!(self; =>back);
        let fault = self.fault();
        self.cold.push(Cold::Store {
            cold,
            back,
            align,
            fault,
        });
        self.after_access(false);
    }

    /// Loads the `count` words from the address in `base` on into the stage, every access before any register
    /// write; [`Emitter::staged`] reads them, [`Emitter::unstage`] ends the stage.
    pub(crate) fn load_multiple(&mut self, base: RegNotPc, count: u32) {
        self.before_access();
        asm!(self; lea rsp, [rsp - STAGE]);
        for k in 0..count {
            let offset = (4 * k).cast_signed();
            let b = self.reg(base.into());
            asm!(self; lea eax, [Rq(b.id()) + offset]);
            self.load_word(Align::Natural);
            asm!(self; mov DWORD [rsp + offset], eax);
            self.after_access(false);
        }
    }

    /// Staged word `k` in a scratch register.
    pub(crate) fn staged(&mut self, k: u32) -> Rd {
        let s = self.scratch();
        let offset = (4 * k).cast_signed();
        asm!(self; mov Rd(s.id()), DWORD [rsp + offset]);
        s
    }

    /// Ends the stage.
    pub(crate) fn unstage(&mut self) {
        asm!(self; lea rsp, [rsp + STAGE]);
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
        let label = self.out.asm().new_dynamic_label();
        asm!(self ; test Rd(addr.id()), 3 ; jnz =>label);
        // Outside an IT block, ITSTATE 0 advances to 0.
        let next_it = self.itstate.advance().bits();
        self.cold.push(Cold::UnalignedPcLoad {
            label,
            nop: resolution == Resolution::Nop,
            site: self.site,
            next_it,
        });
    }

    /// Writes the cold path `cold`.
    pub(super) fn write_cold(&mut self, cold: Cold) {
        match cold {
            Cold::Load {
                cold,
                slow,
                back,
                align,
                fault,
            } => {
                asm!(self; =>cold);
                if let Some(flash) = self.region(Access::ReadOnly) {
                    self.check(flash, slow);
                    let host = flash.host;
                    asm!(self
                        ; mov rdx, QWORD [r15 + host]
                        ; mov eax, DWORD [rdx + rcx]
                        ; jmp =>back
                    );
                }
                asm!(self; =>slow);
                self.out.slow_load(Width::W32, align, fault);
                asm!(self; jmp =>back);
            }
            Cold::Store {
                cold,
                back,
                align,
                fault,
            } => {
                asm!(self; =>cold);
                self.out.slow_store(Width::W32, align, fault);
                asm!(self; jmp =>back);
            }
            Cold::UnalignedPcLoad {
                label,
                nop,
                site,
                next_it,
            } => {
                // The access left every flag and ITSTATE in the state words, the state as before the instruction.
                asm!(self; =>label);
                if nop {
                    let at = self.out.word(Armv8mSlot::ItState as usize);
                    asm!(self; mov DWORD [r14 + at], i32::from(next_it));
                    let cycles = site.cycles.saturating_add(site.cost);
                    self.out.exit_direct(site.next, cycles);
                } else {
                    let at = self.out.word(Armv8mSlot::Exception as usize);
                    let undefined = u32::from(Exception::UndefInstr).cast_signed();
                    asm!(self; mov DWORD [r14 + at], undefined);
                    let cycles = site.cycles.saturating_add(site.exception);
                    self.out.exit_raise(Raise::Exception(site.pc), cycles);
                }
            }
        }
    }
}
