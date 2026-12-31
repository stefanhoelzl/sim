//! A fake core of the programs' mode: the memory, the debug registers, the System Control Space, and TIM6 with its line,
//! each as its manual says, not by the oracle's constants. It runs no instruction: a closure plays the loaded program.

use fw_host::hardware_test::swd::Target;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// `DHCSR`: its key on a write, its control bits, and its status bits [DDI0553 rB.z §D1.2.39 p.1531-1537].
const DHCSR: u32 = 0xE000_EDF0;
const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;
const DEMCR: u32 = 0xE000_EDFC;
const DBGKEY: u32 = 0xA05F;
const C_DEBUGEN: u32 = 1;
const C_HALT: u32 = 1 << 1;
const C_MASKINTS: u32 = 1 << 3;
const S_REGRDY: u32 = 1 << 16;
const S_HALT: u32 = 1 << 17;
const S_SLEEP: u32 = 1 << 18;
const S_LOCKUP: u32 = 1 << 19;
const S_RETIRE_ST: u32 = 1 << 24;
const S_RESET_ST: u32 = 1 << 25;
const REGWNR: u32 = 1 << 16;
const VC_CORERESET: u32 = 1;
/// `DFSR`'s HALTED, BKPT, and VCATCH; a written 1 clears a bit [DDI0553 rB.z §D1.2.38 p.1529-1530].
const DFSR: u32 = 0xE000_ED30;
pub(super) const HALTED: u32 = 1;
pub(super) const BKPT: u32 = 1 << 1;
pub(super) const VCATCH: u32 = 1 << 3;
/// `AIRCR` with its key: VECTCLRACTIVE and SYSRESETREQ [DDI0553 rB.z §D1.2.3 p.1458-1462].
const AIRCR: u32 = 0xE000_ED0C;
const VECTKEY: u32 = 0x05FA;
const ICSR: u32 = 0xE000_ED04;
const SHCSR: u32 = 0xE000_ED24;
const CFSR: u32 = 0xE000_ED28;
const HFSR: u32 = 0xE000_ED2C;
const MPU_RNR: u32 = 0xE000_ED98;
/// The option bytes, TZEN 0 and RDP 0xAA [RM0456 r7 §7.9.13 p.342].
const FLASH_OPTR: u32 = 0x4002_2040;
const IDCODE: u32 = 0xE004_4000;
const APB1RSTR1: u32 = 0x4602_0C74;
const APB1ENR1: u32 = 0x4602_0C9C;
const TIM6_DIER: u32 = 0x4000_100C;
const TIM6_SR: u32 = 0x4000_1010;
const TIM6_EGR: u32 = 0x4000_1014;

/// How a program stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// Halted, `DFSR` with these bits.
    Halt(u32),
    /// Locked up.
    Lockup,
    /// Asleep.
    Sleep,
    /// It runs on.
    Runs,
    /// Asleep between two reads of `DHCSR`, with an instruction in between.
    Wakes,
    /// It reset the core.
    Resets,
    /// It reset the core, and halted at a BKPT after the first read that showed the reset, with no catch.
    ResetsThenHalts,
    /// It reset the core, and locked up.
    ResetsThenLocks,
    /// It halted at a BKPT, and the core resets while the host reads the xPSR.
    ResetsInTheCollect,
}

/// The program the fake plays: what it changes, and how it stops.
pub(super) type Play = Box<dyn FnMut(&mut Core) -> Stop>;

/// An error of the fake port.
pub(super) type Failed = Box<dyn std::error::Error + Send + Sync>;

/// The memory, the registers behind the debugger, and what the core does.
pub(super) struct Core {
    /// The words that aren't 0, the System Control Space's among them.
    pub(super) mem: BTreeMap<u32, u32>,
    /// The core registers by REGSEL.
    pub(super) regs: BTreeMap<u32, u32>,
    pub(super) halted: bool,
    pub(super) debug: bool,
    masked: bool,
    stopped: Option<Stop>,
    /// `S_RESET_ST` and `S_RETIRE_ST`, until a read clears them.
    sticky: u32,
    /// Reads of `DHCSR` until a reset ends.
    in_reset: u8,
    demcr: u32,
    dcrdr: u32,
    /// The times that a reset ended without its catch, so that the flash image ran.
    pub(super) flash_ran: usize,
}

/// The fake: the core, its program, and what the host did.
pub(super) struct Fake {
    pub(super) core: Core,
    play: Play,
    /// Every write: its address and its words.
    pub(super) writes: Vec<(u32, Vec<u32>)>,
    /// What the manual forbids and the host did.
    pub(super) wrong: Vec<String>,
    /// A halt request that doesn't halt a running core.
    pub(super) no_halt: bool,
    /// Whether `DCRSR` never writes S0 to S31 and FPSCR.
    pub(super) singles_stuck: bool,
    /// The accesses so far, the one that fails, and the address where it did.
    pub(super) ops: usize,
    pub(super) fail_at: usize,
    pub(super) failed: Option<u32>,
    /// The read, and the write, that fails: its address, and how many of that address until then.
    pub(super) fail_read: Option<(u32, usize)>,
    pub(super) fail_write: Option<(u32, usize)>,
}

impl Core {
    pub(super) fn word(&self, a: u32) -> u32 {
        self.mem.get(&a).copied().unwrap_or(0)
    }

    pub(super) fn set(&mut self, a: u32, v: u32) {
        if v == 0 {
            self.mem.remove(&a);
        } else {
            self.mem.insert(a, v);
        }
    }

    /// The line of interrupt 49: UIF and UIE.
    fn line(&self) -> bool {
        self.word(TIM6_SR) & self.word(TIM6_DIER) & 1 == 1
    }

    /// A high line pends its interrupt while that isn't active [DDI0553 rB.z §B12.2 RGYCN p.294].
    fn sample(&mut self) {
        if self.line() && self.word(0xE000_E304) & 1 << 17 == 0 {
            self.set(0xE000_E204, self.word(0xE000_E204) | 1 << 17);
        }
    }

    /// `DHCSR` as read, which clears its sticky bits.
    fn dhcsr(&mut self) -> u32 {
        if self.in_reset > 0 {
            self.in_reset -= 1;
            if self.in_reset == 0 {
                self.end_reset();
            }
        }
        let running = !self.halted && self.in_reset == 0;
        let asleep = match self.stopped {
            Some(Stop::Lockup | Stop::ResetsThenLocks) if running => S_LOCKUP,
            Some(Stop::Sleep) if running => S_SLEEP,
            Some(Stop::Wakes) if running => S_SLEEP | S_RETIRE_ST,
            Some(Stop::Runs) if running => S_RETIRE_ST,
            _ => 0,
        };
        let halt = if self.halted { S_HALT | S_REGRDY } else { 0 };
        // The read after this one finds the core at its BKPT.
        self.halted |= self.stopped == Some(Stop::ResetsThenHalts);
        std::mem::take(&mut self.sticky) | halt | asleep
    }

    /// The end of a reset: the catch halts the core, or the flash image runs.
    fn end_reset(&mut self) {
        self.in_reset = 0;
        if self.demcr & VC_CORERESET == 0 {
            self.flash_ran += 1;
        } else {
            self.halted = true;
            self.set(DFSR, self.word(DFSR) | VCATCH);
        }
    }

    /// A reset: the registers of the core and of the peripherals at 0.
    fn reset(&mut self) {
        self.mem
            .retain(|a, _| (0x2000_0000..0x3000_0000).contains(a));
        self.sticky |= S_RESET_ST;
        self.stopped = None;
        self.halted = false;
        self.in_reset = 3;
    }
}

impl Fake {
    pub(super) fn new(play: Play) -> Self {
        Self {
            core: Core {
                mem: BTreeMap::from([(FLASH_OPTR, 0x1BEF_F8AA), (0x2000_0000, 0xDEAD_BEEF)]),
                regs: BTreeMap::new(),
                halted: false,
                debug: false,
                masked: false,
                stopped: None,
                sticky: 0,
                in_reset: 0,
                demcr: 0,
                dcrdr: 0,
                flash_ran: 0,
            },
            play,
            writes: Vec::new(),
            wrong: Vec::new(),
            no_halt: false,
            singles_stuck: false,
            ops: 0,
            fail_at: 0,
            failed: None,
            fail_read: None,
            fail_write: None,
        }
    }

    /// Whether the board is as found: halting debug off, the flash image running from a reset.
    pub(super) fn released(&self) -> bool {
        !self.core.debug && !self.core.halted && self.core.demcr == 0 && self.core.flash_ran > 0
    }

    /// The core leaves the halt: the program plays, or after a release's reset the flash image.
    fn go(&mut self) {
        let core = &mut self.core;
        core.halted = false;
        let stop = (self.play)(core);
        core.sample();
        core.stopped = Some(stop);
        core.sticky |= S_RETIRE_ST;
        match stop {
            Stop::Halt(dfsr) => {
                core.halted = true;
                core.set(DFSR, dfsr);
            }
            Stop::Resets => core.reset(),
            Stop::ResetsThenHalts => {
                core.sticky |= S_RESET_ST;
                core.set(DFSR, BKPT);
            }
            Stop::ResetsInTheCollect => {
                core.halted = true;
                core.set(DFSR, BKPT);
            }
            Stop::ResetsThenLocks => core.sticky |= S_RESET_ST,
            Stop::Lockup | Stop::Sleep | Stop::Runs | Stop::Wakes => {}
        }
    }

    fn write_dhcsr(&mut self, v: u32) {
        if v >> 16 != DBGKEY {
            self.wrong.push(format!("DHCSR {v:#x} without its key"));
            return;
        }
        let (halt, mask) = (v & C_HALT != 0, v & C_MASKINTS != 0);
        // C_MASKINTS changes only where the core is halted and stays so, or with halting debug off.
        if v & C_DEBUGEN != 0 && mask != self.core.masked && !(self.core.halted && halt) {
            self.wrong
                .push(format!("DHCSR {v:#x} changes C_MASKINTS of a running core"));
        }
        self.core.masked = mask;
        self.core.debug = v & C_DEBUGEN != 0;
        if !self.core.debug {
            self.core.halted = false;
            if self.core.in_reset > 0 {
                self.core.end_reset();
            }
        } else if halt {
            self.core.halted |= !self.no_halt && self.core.in_reset == 0;
        } else {
            self.go();
        }
    }

    fn write_dcrsr(&mut self, v: u32) {
        if !self.core.halted {
            self.wrong.push(format!("DCRSR {v:#x} of a running core"));
        }
        let sel = v & 0x7F;
        if v & REGWNR == 0 {
            if sel == 0x10 && self.core.stopped == Some(Stop::ResetsInTheCollect) {
                self.core.sticky |= S_RESET_ST;
            }
            self.core.dcrdr = self.core.regs.get(&sel).copied().unwrap_or(0);
        } else {
            let single = matches!(sel, 0x21 | 0x40..=0x5F);
            if !(single && self.singles_stuck) {
                self.core.regs.insert(sel, self.core.dcrdr);
            }
            // The main stack pointer is R13 of a core in Thread mode with CONTROL.SPSEL 0, as every start state has it.
            if sel == 0x11 {
                self.core.regs.insert(13, self.core.dcrdr);
            }
        }
    }

    fn write_aircr(&mut self, v: u32) {
        if v == VECTKEY << 16 | 4 {
            self.core.reset();
        } else if v == VECTKEY << 16 | 2 && self.core.halted {
            let xpsr = self.core.regs.entry(0x10).or_insert(0);
            *xpsr &= !0x1FF;
            for n in 0..4 {
                self.core.set(0xE000_E300 + 4 * n, 0);
            }
            // VECTACTIVE and RETTOBASE show the active exceptions [DDI0553 rB.z §D1.2.126 p.1678-1679].
            self.core.set(ICSR, self.core.word(ICSR) & !0x9FF);
            let pended = self.core.word(SHCSR) & 0x8000;
            self.core.set(SHCSR, pended);
        } else {
            self.wrong.push(format!("AIRCR {v:#x}"));
        }
    }

    /// A write of `v` to a register whose bits it clears or sets, or to memory.
    fn write_word(&mut self, a: u32, v: u32) {
        let core = &mut self.core;
        match a {
            DHCSR => self.write_dhcsr(v),
            DCRSR => self.write_dcrsr(v),
            DCRDR => core.dcrdr = v,
            DEMCR => core.demcr = v,
            AIRCR => self.write_aircr(v),
            CFSR | HFSR | DFSR => core.set(a, core.word(a) & !v),
            // NVIC_ICERn and NVIC_ICPRn, 0x80 behind the set registers.
            0xE000_E180..=0xE000_E19F | 0xE000_E280..=0xE000_E29F => {
                core.set(a - 0x80, core.word(a - 0x80) & !v);
            }
            // PENDSVCLR and PENDSTCLR, each a bit under its set bit.
            ICSR => core.set(a, core.word(a) & !((v & (1 << 27 | 1 << 25)) << 1)),
            APB1RSTR1 if v & 1 << 4 != 0 => {
                for tim6 in [TIM6_DIER, TIM6_SR] {
                    core.set(tim6, 0);
                }
            }
            TIM6_EGR if core.word(APB1ENR1) & 1 << 4 != 0 => core.set(TIM6_SR, v & 1),
            // MPU_RBAR, MPU_RLAR, and their aliases, of the region that MPU_RNR names and the three after it.
            0xE000_ED9C..=0xE000_EDB8 => {
                let at = mpu(core.word(MPU_RNR), a);
                core.set(at, v);
            }
            _ => core.set(a, v),
        }
        self.core.sample();
    }

    fn read_word(&mut self, a: u32) -> u32 {
        match a {
            DHCSR => self.core.dhcsr(),
            DCRDR => self.core.dcrdr,
            IDCODE => 0x3007_6482,
            // VECTPENDING hides what C_MASKINTS masks [DDI0553 rB.z §D1.2.126 p.1679].
            ICSR if self.core.masked => self.core.word(a) & !(0x1FF << 12),
            0xE000_ED9C..=0xE000_EDB8 => self.core.word(mpu(self.core.word(MPU_RNR), a)),
            _ => self.core.word(a),
        }
    }

    /// Counts an access at `a`; the one at `fail_at` fails.
    fn access(&mut self, a: u32) -> Result<(), Failed> {
        self.ops += 1;
        if self.ops == self.fail_at {
            self.failed = Some(a);
            return Err("the port failed".into());
        }
        Ok(())
    }
}

/// Counts an access at `a` for `fail`; the last one it counts fails.
fn counted(fail: &mut Option<(u32, usize)>, a: u32) -> Result<(), Failed> {
    if let Some((at, left)) = fail
        && *at == a
    {
        *left -= 1;
        if *left == 0 {
            *fail = None;
            return Err("the port failed".into());
        }
    }
    Ok(())
}

/// Where the fake keeps the MPU's word at `a` with `MPU_RNR` `rnr`: outside every other register.
pub(super) const fn mpu(rnr: u32, a: u32) -> u32 {
    0xF000_0000 + (rnr & !3) * 8 + (a - 0xE000_ED9C)
}

/// Whether a write at `a` is one that the design allows: the windows, the System Control Space, the reset and clock
/// registers of APB1, and TIM6. No flash memory and no FLASH register is among them.
fn allowed(a: u32) -> bool {
    matches!(a, 0x2000_0000..0x2001_0000 | 0x2001_8000..0x2001_D000 | 0xE000_E000..0xE000_F000)
        || matches!(a, APB1RSTR1 | APB1ENR1 | 0x4000_1000..0x4000_1400)
}

impl Target for Fake {
    type Error = Failed;

    fn khz(&self) -> u32 {
        24_000
    }

    fn dpidr(&mut self) -> Result<u32, Failed> {
        Ok(0)
    }

    fn flash_elf(&mut self, _: &Path) -> Result<(), Failed> {
        Err("no flash".into())
    }

    fn flash_data(&mut self, _: u32, _: &[u8]) -> Result<Duration, Failed> {
        Err("no flash".into())
    }

    fn reset(&mut self) -> Result<(), Failed> {
        Err("no reset".into())
    }

    fn run(&mut self) -> Result<(), Failed> {
        Err("no run".into())
    }

    fn halt(&mut self) -> Result<(), Failed> {
        Err("no halt".into())
    }

    fn step(&mut self) -> Result<(), Failed> {
        Err("no step".into())
    }

    fn pc(&mut self) -> Result<u32, Failed> {
        Err("no pc".into())
    }

    fn read_u32(&mut self, a: u32) -> Result<u32, Failed> {
        let mut b = [0; 4];
        self.read(a, &mut b)?;
        Ok(u32::from_le_bytes(b))
    }

    fn read(&mut self, a: u32, data: &mut [u8]) -> Result<(), Failed> {
        self.access(a)?;
        counted(&mut self.fail_read, a)?;
        // The host waits for a running core, or for a reset that failed: that costs wall time, not the test's CPU.
        if a == DHCSR && (!self.core.halted || self.failed == Some(AIRCR)) {
            std::thread::sleep(Duration::from_millis(1));
        }
        for (at, chunk) in (a..).step_by(4).zip(data.chunks_mut(4)) {
            chunk.copy_from_slice(&self.read_word(at).to_le_bytes());
        }
        Ok(())
    }

    fn write(&mut self, a: u32, data: &[u8]) -> Result<(), Failed> {
        self.access(a)?;
        counted(&mut self.fail_write, a)?;
        let ram = |a: u32| (0x2000_0000..0x3000_0000).contains(&a);
        if ram(a) && data == vec![0; data.len()] {
            // A window zeroed: without a step per word.
            let words = data.len() / 4;
            let last = a + 4 * u32::try_from(words - 1).expect("a window's words");
            assert!(
                allowed(a) && allowed(last),
                "a write at {a:#x} to {last:#x}"
            );
            self.core.mem.retain(|at, _| !(a..=last).contains(at));
            self.writes.push((a, vec![0; words]));
            return Ok(());
        }
        let words: Vec<u32> = data
            .chunks(4)
            .map(|c| c.iter().rev().fold(0, |w, b| w << 8 | u32::from(*b)))
            .collect();
        for (at, w) in (a..).step_by(4).zip(&words) {
            if !allowed(at) {
                self.wrong.push(format!("a write at {at:#x}"));
            }
            self.write_word(at, *w);
        }
        self.writes.push((a, words));
        Ok(())
    }
}
