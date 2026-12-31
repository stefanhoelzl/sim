//! The board's programs (tests/vectors/README.md, "The programs"): the debugger alone loads a program, sets its start
//! state, runs it with halting debug, and collects its outcome.
//!
//! ```text
//!  session: guard ──► setup ──► per program: scrub ──► load ──► run ──► collect ──► release, after an error too
//! ```
//!
//! No runner is loaded, so the core stays at its reset clock, and the host writes RAM, the core's registers, the System
//! Control Space with the MPU, the clock and reset bits of TIM6 in the RCC, and TIM6: no FLASH register. The MPU fences
//! a program into the windows and TIM6's page; the System Control Space has no fence, so the rules of a program's text
//! hold it there, and a program that resets the core by a bug halts at the reset's catch.

use crate::Error;
use crate::debug::{
    AIRCR, C_DEBUGEN, C_HALT, DBGKEY, DEMCR, DHCSR, Debug, ICSR, S_HALT, S_LOCKUP, S_RESET_ST,
    S_SLEEP, TIMEOUT, VC_CORERESET, reg,
};
use crate::wall::Deadline;
use fw_host::hardware_test::swd::Target;
use sim_vectors_format::programs::{
    CFSR, CPACR, End, FPCCR, LINE, LeftOut, Outcome, Recorded, ResultFile, Run, SYST_CSR, SYSTEM,
    start,
};
use sim_vectors_format::{Final, FpEnd, State, layout};
use std::collections::BTreeMap;
use std::time::Duration;

/// `DHCSR.S_RETIRE_ST`: an instruction retired since the last read, which clears it [DDI0553 rB.z §D1.2.39 p.1532].
const S_RETIRE_ST: u32 = 1 << 24;
/// `DFSR` and its bits BKPT and VCATCH [DDI0553 rB.z §D1.2.38 p.1530].
const DFSR: u32 = 0xE000_ED30;
const DFSR_BKPT: u32 = 1 << 1;
const DFSR_VCATCH: u32 = 1 << 3;
/// `DCRSR`'s REGSEL of LR, MSP, and PSP [DDI0553 rB.z §D1.2.34].
const LR: u32 = 14;
const MSP: u32 = 0x11;
const PSP: u32 = 0x12;
const VTOR: u32 = 0xE000_ED08;
/// `AIRCR`'s key and VECTCLRACTIVE, which clears every active bit and IPSR in Debug state [DDI0553 rB.z §D1.2.3 p.1462].
const VECTCLRACTIVE: u32 = 0x05FA_0002;
const SYST_CVR: u32 = 0xE000_E018;
const NVIC_ICER0: u32 = 0xE000_E180;
const NVIC_ICPR0: u32 = 0xE000_E280;
const NVIC_IPR0: u32 = 0xE000_E400;
/// The registers of the board's 126 interrupts, a bit each and a byte each.
const BIT_WORDS: usize = 4;
const BYTE_WORDS: usize = 32;
/// `ICSR`'s PENDSVCLR and PENDSTCLR.
const PEND_CLEAR: u32 = 1 << 27 | 1 << 25;
/// `SHPR1` to `SHPR3`, then `SHCSR`.
const SHPR1: u32 = 0xE000_ED18;
/// `FPCCR` with ASPEN and LSPEN 1, its reset value [DDI0553 rB.z §D1.2.100 p.1633-1638].
const LAZY: u32 = 0b11 << 30;
const MPU_CTRL: u32 = 0xE000_ED94;
const MPU_RNR: u32 = 0xE000_ED98;
/// `MPU_RBAR` and `MPU_RLAR`, then their aliases of the next three regions.
const MPU_RBAR: u32 = 0xE000_ED9C;
const MPU_MAIR0: u32 = 0xE000_EDC0;
/// The RCC's reset and clock registers of APB1, whose bit 4 is TIM6's [RM0456 r7 §11.8.25 p.547, §11.8.33 p.562].
const RCC_APB1RSTR1: u32 = 0x4602_0C74;
const RCC_APB1ENR1: u32 = 0x4602_0C9C;
const TIM6_BIT: u32 = 1 << 4;
/// TIM6's page, and its EGR, whose UG sets the update flag [RM0456 r7 §57.4.5 p.2470].
const TIM6: u32 = LINE & !0xFFF;
const TIM6_EGR: u32 = TIM6 + 0x14;

/// How long a program may run: each that ends does so within it, and one that sleeps takes it whole.
const LIMIT: Duration = Duration::from_millis(300);

/// A region of the MPU: `MPU_RBAR` with the access permissions `ap` and XN `xn`, `MPU_RLAR` with the attribute `attr`.
const fn region(base: u32, size: u32, ap: u32, xn: u32, attr: u32) -> [u32; 2] {
    [base | ap << 1 | xn, (base + size - 1) & !31 | attr << 1 | 1]
}

/// The fences, `MPU_RBAR` and `MPU_RLAR` of each region: the code window, which nothing writes; the data and the stack
/// window; TIM6's page, as Device memory. The rest is off, with no background region.
const FENCES: [[u32; 2]; 8] = [
    region(layout::CODE, layout::CODE_SIZE, 0b11, 0, 0),
    region(layout::DATA, layout::DATA_SIZE, 0b01, 1, 0),
    region(layout::STACK, layout::STACK_SIZE, 0b01, 1, 0),
    region(TIM6, 0x400, 0b01, 1, 1),
    [0; 2],
    [0; 2],
    [0; 2],
    [0; 2],
];
/// `MPU_CTRL`: ENABLE and HFNMIENA, so that the fences hold in `HardFault` too.
const FENCED: u32 = 0b011;
/// `MPU_MAIR0`: attribute 0 Normal memory, attribute 1 Device memory.
const ATTRIBUTES: u32 = 0x00FF;

/// The words of a block of the data window that the scrub zeroes.
const BLOCK: usize = 32;

/// A program as the assembler made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// Its name in its group.
    pub name: String,
    /// The hash of its input ([`sim_vectors_format::programs::hash`]).
    pub hash: u64,
    /// Its image.
    pub image: Vec<u8>,
}

/// A group's programs, and its results so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The group's name.
    pub name: String,
    /// Its programs.
    pub programs: Vec<Program>,
    /// Its results so far: those of this board whose hash is the program's stay.
    pub old: Option<ResultFile>,
}

/// Which programs a record runs, and how often.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct How {
    /// Every program again.
    pub all: bool,
    /// Each program twice, the second time in the reverse order.
    pub verify: bool,
}

/// The self-test's programs, `selftest/<name>.s`, each with its outcome.
///
/// Worked by hand from the manual: the pc by the encodings' lengths behind the table of 568 bytes and the 10 bytes of
/// the handler of an unexpected exception; the frame's 0x20 bytes under the main stack's top; ICSR's VECTACTIVE and
/// RETTOBASE [DDI0553 rB.z §D1.2.126 p.1679]; `EXC_RETURN` of the main stack from Thread mode, `0xFFFF_FFB8` [§D1.2.96
/// p.1628-1629]; SYSTICKACT and HARDFAULTACT of SHCSR; and of a UDF that escalates, UNDEFINSTR of CFSR and FORCED of
/// HFSR. The lockup isn't last, so that a program follows it. `fp` ends in `SVCall`'s handler with CP10 off and the
/// thread's save pending: S0 to S31 and FPSCR as the thread loaded them; the frame's 0x68 bytes, `EXC_RETURN`
/// `0xFFFF_FFA8`, `FType` 0; FPCCR's HFRDY, THREAD, and LSPACT; and FPCAR 0x20 above the frame [§B3.19 RVBHY p.109-110].
pub(crate) const SELFTEST: [(&str, &str); 5] = [
    (
        "pendsv",
        "bkpt 0|r2=10000000 r3=2 r10=20018014 pc=20000266 w=20018000:01 w=20018004:14 w=20018008:0e08 \
         w=2001800c:b8ffffff02|",
    ),
    (
        "lockup",
        "lockup|r3=3 r10=20018008 r13=2001cfe0 r14=ffffffb8 pc=effffffe xpsr=1000003 msp=2001cfe0 \
         w=20018000:01 w=20018004:03|ICSR=803 SHCSR=4 CFSR=10000 HFSR=40000000",
    ),
    (
        "unexpected",
        "bkpt ee|r2=4000000 r3=f r10=20018008 r13=2001cfe0 r14=ffffffb8 pc=20000240 xpsr=100000f \
         msp=2001cfe0 w=20018000:01 w=20018004:0f|ICSR=80f SHCSR=800",
    ),
    (
        "sleep",
        "sleep|r3=1 r10=20018004 pc=2000024c w=20018000:01|",
    ),
    (
        "fp",
        "bkpt 1|r3=b r10=20018004 r13=2001cf98 r14=ffffffa8 pc=20000320 xpsr=100000b msp=2001cf98 \
         w=20018000:0b s0=40000000 s1=40000001 s2=40000002 s3=40000003 s4=40000004 \
         s5=40000005 s6=40000006 s7=40000007 s8=40000008 s9=40000009 s10=4000000a s11=4000000b \
         s12=4000000c s13=4000000d s14=4000000e s15=4000000f s16=40000010 s17=40000011 \
         s18=40000012 s19=40000013 s20=40000014 s21=40000015 s22=40000016 s23=40000017 \
         s24=40000018 s25=40000019 s26=4000001a s27=4000001b s28=4000001c s29=4000001d \
         s30=4000001e s31=4000001f fpscr=81400010|\
         ICSR=80b SHCSR=80 FPCCR=c0000019 FPCAR=2001cfb8 FPDSCR=2000000",
    ),
];

/// The names of the self-test's programs.
pub fn selftest_names() -> impl Iterator<Item = &'static str> {
    SELFTEST.iter().map(|(name, _)| *name)
}

/// The board with the setup of the programs, on the debugger alone.
pub struct Programs<'t, T: Target> {
    d: Debug<'t, T>,
    /// The board's `DBGMCU_IDCODE`.
    idcode: u32,
    /// The length of the last image in the code window.
    loaded: usize,
    /// The blocks of [`BLOCK`] words of the data window that the last program wrote.
    written: Vec<u32>,
    /// Every bit that a read of `DHCSR` gave since the run began: a read clears `S_RESET_ST`.
    seen: u32,
}

impl<T: Target> std::fmt::Debug for Programs<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Programs")
            .field("idcode", &self.idcode)
            .finish_non_exhaustive()
    }
}

/// `work` on the board behind `t`: the guard, which refuses a board before any write, then the setup, then `work`, and
/// at every end the release.
///
/// # Errors
/// [`Error::Refused`] for a board with TZEN 1 or RDP not 0xAA; the port's and the board's errors, and `work`'s.
pub fn session<T: Target, R, E: From<Error>>(
    t: &mut T,
    work: impl FnOnce(&mut Programs<'_, T>) -> Result<R, E>,
) -> Result<R, E> {
    let mut d = Debug { t };
    let idcode = d.guard()?;
    let mut p = Programs {
        d,
        idcode,
        // #[gamma::skip(literal.int_increment, reason = "every image is longer")]
        loaded: 0,
        written: Vec::new(),
        // #[gamma::skip(literal.int_increment, reason = "bit 0, C_DEBUGEN, isn't read, and each run begins at 0")]
        seen: 0,
    };
    let done = p.setup().map_err(E::from).and_then(|()| work(&mut p));
    // Both, whatever the first gave: the reset alone may still free the board.
    let halted = p.d.halt();
    let released = p.d.release();
    let r = done?;
    halted.and(released)?;
    Ok(r)
}

/// The error of the program `name` of `group`, `e`'s text in it.
fn case(group: &str, name: &str, e: &Error) -> Error {
    let why = match e {
        Error::Case(_, why) => why.clone(),
        e => e.to_string(),
    };
    Error::Case(format!("{group}/{name}"), why)
}

/// The error of a program that did what none may, `why`.
fn broken(why: impl Into<String>) -> Error {
    Error::Case(String::new(), why.into())
}

/// What a program gave: the state it started from, its outcome, and the rest of the collect.
#[derive(Debug)]
struct Ran {
    start: State,
    outcome: Outcome,
    left_out: LeftOut,
}

impl Ran {
    /// The text of its outcome.
    fn fields(&self) -> String {
        self.outcome.to_fields(&self.start)
    }
}

impl<T: Target> Programs<'_, T> {
    /// A halt at reset, before the flash image runs; the catch of the next reset; the windows zeroed; TIM6's clock; and
    /// the fences.
    fn setup(&mut self) -> Result<(), Error> {
        self.d.reset_halt()?;
        self.d.w32(DEMCR, VC_CORERESET)?;
        for (at, size) in [
            (layout::CODE, layout::CODE_SIZE),
            (layout::DATA, layout::DATA_SIZE),
            (layout::STACK, layout::STACK_SIZE),
        ] {
            self.zero(at, size as usize / 4)?;
        }
        let clocks = self.d.r32(RCC_APB1ENR1)?;
        self.d.w32(RCC_APB1ENR1, clocks | TIM6_BIT)?;
        self.d.w32(MPU_CTRL, 0)?;
        self.d.w32(MPU_MAIR0, ATTRIBUTES)?;
        for (n, four) in (0u32..).step_by(4).zip(FENCES.chunks(4)) {
            self.d.w32(MPU_RNR, n)?;
            self.d.write_words(MPU_RBAR, &four.concat())?;
        }
        self.d.w32(MPU_CTRL, FENCED)
    }

    /// Writes 0 to `n` words from `at`.
    fn zero(&mut self, at: u32, n: usize) -> Result<(), Error> {
        self.d.write(at, &vec![0; 4 * n])
    }

    /// Sets back what a program can leave. TIM6 first, its line then low and its update flag set, since a high line
    /// would pend its interrupt again; `SHCSR` whole, since a fault at an entry leaves its exception pended there.
    fn scrub(&mut self) -> Result<(), Error> {
        self.d.w32(RCC_APB1RSTR1, TIM6_BIT)?;
        self.d.w32(RCC_APB1RSTR1, 0)?;
        self.d.w32(TIM6_EGR, 1)?;
        self.scrub_fpu()?;
        self.d.w32(AIRCR, VECTCLRACTIVE)?;
        // SYST_CSR, SYST_RVR, and SYST_CVR.
        self.zero(SYST_CSR, 3)?;
        self.d.write_words(NVIC_ICER0, &[u32::MAX; BIT_WORDS])?;
        self.d.write_words(NVIC_ICPR0, &[u32::MAX; BIT_WORDS])?;
        self.zero(NVIC_IPR0, BYTE_WORDS)?;
        self.d.w32(ICSR, PEND_CLEAR)?;
        self.zero(SHPR1, 4)?;
        // CFSR, HFSR, and DFSR: a 1 clears its bit.
        self.d.write_words(CFSR, &[u32::MAX, u32::MAX, 0x1F])?;
        for at in std::mem::take(&mut self.written) {
            self.zero(at, BLOCK)?;
        }
        self.zero(layout::STACK, layout::STACK_SIZE as usize / 4)
    }

    /// Sets back the FPU: FPCCR first, which ends a pending save, with FPCAR and FPDSCR behind it; then S0 to S31 and
    /// FPSCR, which `DCRSR` writes without CP10 by the manual [DDI0553 rB.z §D1.2.34 p.1515-1516]; then CONTROL, which ends
    /// the context, with the masks; and CPACR last.
    fn scrub_fpu(&mut self) -> Result<(), Error> {
        self.d.write_words(FPCCR, &[LAZY, 0, 0])?;
        let singles = reg::S0..reg::S0 + 32;
        for sel in singles.chain([reg::FPSCR, reg::EXTRA]) {
            self.d.reg_write(sel, 0)?;
        }
        self.d.w32(CPACR, 0)
    }

    /// The image, with zeros over the rest of the last one, VTOR, and the start state.
    fn load(&mut self, image: &[u8], s: &State) -> Result<(), Error> {
        let mut code = image.to_vec();
        code.resize(self.loaded.max(image.len()), 0);
        self.loaded = image.len();
        self.d.write(layout::CODE, &code)?;
        self.d.w32(VTOR, layout::CODE)?;
        for bank in SYSTEM.iter().filter(|b| b.start != 0) {
            self.d.w32(bank.addr, bank.start)?;
        }
        let special = s.control << 24 | s.faultmask << 16 | s.basepri << 8 | s.primask;
        let mut regs: Vec<(u32, u32)> = (0..).zip(s.regs).take(13).collect();
        regs.extend([
            (LR, s.regs[14]),
            (reg::XPSR, s.xpsr),
            (MSP, s.msp),
            (PSP, s.psp),
            (reg::MSPLIM, s.msplim),
            (reg::PSPLIM, s.psplim),
            (reg::EXTRA, special),
            (reg::PC, s.regs[15]),
        ]);
        regs.into_iter()
            .try_for_each(|(sel, v)| self.d.reg_write(sel, v))
    }

    /// `DHCSR`, its bits added to those seen.
    fn dhcsr(&mut self) -> Result<u32, Error> {
        let d = self.d.r32(DHCSR)?;
        self.seen |= d;
        Ok(d)
    }

    /// The core register `sel`, the bits of `DHCSR` added to those seen.
    fn reg(&mut self, sel: u32) -> Result<u32, Error> {
        let (v, d) = self.d.reg_read(sel)?;
        self.seen |= d;
        Ok(v)
    }

    /// Halts the core with `C_MASKINTS` 0, which set would hide what pends in VECTPENDING [DDI0553 rB.z §D1.2.126 p.1679].
    fn halt(&mut self) -> Result<(), Error> {
        self.d.w32(DHCSR, DBGKEY | C_DEBUGEN | C_HALT)?;
        let t = Deadline::after(TIMEOUT);
        while self.dhcsr()? & S_HALT == 0 {
            if t.passed() {
                return Err(broken("the core doesn't halt"));
            }
        }
        Ok(())
    }

    /// Runs the loaded program to its end, the core halted there.
    fn run(&mut self) -> Result<End, Error> {
        // #[gamma::skip(literal.int_increment, reason = "bit 0, C_DEBUGEN, isn't read")]
        self.seen = 0;
        // Two writes: one may not clear C_HALT and change C_MASKINTS [DDI0553 rB.z §D1.2.39 p.1536].
        self.d.w32(DHCSR, DBGKEY | C_DEBUGEN | C_HALT)?;
        self.d.w32(DHCSR, DBGKEY | C_DEBUGEN)?;
        let t = Deadline::after(LIMIT);
        let mut late = false;
        let last = loop {
            let d = self.dhcsr()?;
            if d & S_HALT != 0 {
                return self.halted();
            }
            if d & S_LOCKUP != 0 {
                return self.halt().map(|()| End::Lockup);
            }
            if late {
                break d;
            }
            late = t.passed();
        };
        self.halt()?;
        // Asleep between the last two reads: no instruction since the first of them, which cleared S_RETIRE_ST. A
        // program that something wakes later looks the same.
        if last & (S_SLEEP | S_RETIRE_ST) == S_SLEEP {
            Ok(End::Sleep)
        } else {
            Err(broken(format!("no end within {} ms", LIMIT.as_millis())))
        }
    }

    /// The end of a core that halted by itself: its BKPT.
    fn halted(&mut self) -> Result<End, Error> {
        let why = self.d.r32(DFSR)?;
        if self.seen & S_RESET_ST != 0 || why & DFSR_VCATCH != 0 {
            return Err(broken("the core reset"));
        }
        if why & DFSR_BKPT == 0 {
            return Err(broken(format!("a halt without a BKPT, DFSR {why:#x}")));
        }
        let pc = self.reg(reg::PC)?;
        // #[gamma::skip(literal.int_decrement, reason = "bit 0 of the pc is 0")]
        let [b0, _, b2, _] = self.d.r32(pc & !3)?.to_le_bytes();
        Ok(End::Bkpt(if pc & 2 == 0 { b0 } else { b2 }))
    }

    /// What the halted program left: its outcome, and the rest.
    fn collect(&mut self, end: End) -> Result<(Outcome, LeftOut), Error> {
        // #[gamma::skip(literal.int_increment, reason = "each element is written below")]
        let mut regs = [0; 16];
        for (sel, r) in (0..).zip(&mut regs) {
            *r = self.reg(sel)?;
        }
        let [xpsr, msp, psp] = [self.reg(reg::XPSR)?, self.reg(MSP)?, self.reg(PSP)?];
        let [primask, basepri, faultmask, control] = self.reg(reg::EXTRA)?.to_le_bytes();
        // #[gamma::skip(literal.int_increment, reason = "each element is written below")]
        let mut s = [0; 32];
        for (sel, r) in (reg::S0..).zip(&mut s) {
            *r = self.reg(sel)?;
        }
        let fp = FpEnd {
            s,
            fpscr: self.reg(reg::FPSCR)?,
            // CONTROL has it.
            // #[gamma::skip(literal.int_increment, reason = "an outcome's FPCA is CONTROL's")]
            fpca: 0,
        };
        let state = Final {
            regs,
            xpsr,
            msp,
            psp,
            primask: primask.into(),
            faultmask: faultmask.into(),
            basepri: basepri.into(),
            control: control.into(),
            msplim: self.reg(reg::MSPLIM)?,
            psplim: self.reg(reg::PSPLIM)?,
            writes: Vec::new(),
            fp: Some(fp),
        };
        let mut system = BTreeMap::new();
        for bank in SYSTEM {
            let words = self.d.words(bank.addr, bank.count as usize)?;
            system.extend((bank.addr..).step_by(4).zip(words));
        }
        let data = self.d.words(layout::DATA, layout::DATA_SIZE as usize / 4)?;
        let blocks = (layout::DATA..).step_by(4 * BLOCK).zip(data.chunks(BLOCK));
        let written = blocks.filter(|(_, words)| words.iter().any(|w| *w != 0));
        self.written = written.map(|(at, _)| at).collect();
        let stack = self
            .d
            .words(layout::STACK, layout::STACK_SIZE as usize / 4)?;
        let cvr = self.d.r32(SYST_CVR)?;
        self.fenced()?;
        if self.seen & S_RESET_ST != 0 {
            return Err(broken("the core reset"));
        }
        if system[&CFSR] & 0xFF != 0 {
            let cfsr = system[&CFSR];
            return Err(broken(format!(
                "an access outside the fences: CFSR {cfsr:#x}, pc {:#x}",
                regs[15]
            )));
        }
        let bytes =
            |words: &[u32]| -> Vec<u8> { words.iter().flat_map(|w| w.to_le_bytes()).collect() };
        Ok((
            Outcome::new(end, &state, &bytes(&data), &|a| system[&a]),
            LeftOut::new(&bytes(&stack), cvr),
        ))
    }

    /// Fails where the fences aren't those of the setup: no fence keeps a program from the MPU's registers.
    fn fenced(&mut self) -> Result<(), Error> {
        let mut now = vec![self.d.r32(MPU_CTRL)?];
        for n in [0, 4] {
            self.d.w32(MPU_RNR, n)?;
            now.extend(self.d.words(MPU_RBAR, 8)?);
        }
        if now[0] == FENCED && now[1..] == FENCES.concat() {
            Ok(())
        } else {
            Err(broken(format!("the fences changed: {now:x?}")))
        }
    }

    /// Runs the program of `image`, whatever ran before it.
    fn outcome(&mut self, image: &[u8]) -> Result<Ran, Error> {
        let start = start(image).map_err(broken)?;
        self.scrub()?;
        self.load(image, &start)?;
        let end = self.run()?;
        let (outcome, left_out) = self.collect(end)?;
        Ok(Ran {
            start,
            outcome,
            left_out,
        })
    }

    /// The outcomes of `programs`, each with its group and with what it leaves out; with `verify`, each again in the
    /// reverse order, the outcome the same.
    fn outcomes(&mut self, programs: &[(&str, &Program)], verify: bool) -> Result<Vec<Ran>, Error> {
        let mut one = |(group, p): &(&str, &Program)| {
            let o = self.outcome(&p.image);
            o.map_err(|e| case(group, &p.name, &e))
        };
        let first: Vec<_> = programs.iter().map(&mut one).collect::<Result<_, _>>()?;
        if !verify {
            return Ok(first);
        }
        for (at, was) in programs.iter().zip(&first).rev() {
            let now = one(at)?;
            if now.outcome != was.outcome {
                let texts = [was.fields(), now.fields()];
                let e = broken(format!("the two runs differ: {}", texts.join(" / ")));
                return Err(case(at.0, &at.1.name, &e));
            }
        }
        Ok(first)
    }

    /// Records `groups`: the result file of each, its programs without a result of this board and of their hash run,
    /// or every one by `how`; and the count of those that ran.
    ///
    /// # Errors
    /// [`Error::Case`] with `<group>/<name>` for a program without an end, one that left the fences, changed them, or
    /// reset the core, two runs that differ, and every error of the port and the board while it ran.
    pub fn record(
        &mut self,
        groups: &[Group],
        how: How,
    ) -> Result<(Vec<ResultFile>, usize), Error> {
        let idcode = self.idcode;
        let kept = |g: &Group, p: &Program| {
            let old = g.old.as_ref();
            let current = old.filter(|o| !how.all && o.idcode == idcode)?;
            let results = &mut current.results.iter();
            results
                .find(|r| r.run.name == p.name && r.run.hash == p.hash)
                .cloned()
        };
        let mut todo = Vec::new();
        let mut files = Vec::new();
        for g in groups {
            let results: Vec<Option<Recorded>> = g.programs.iter().map(|p| kept(g, p)).collect();
            let missing = g.programs.iter().zip(&results).filter(|(_, r)| r.is_none());
            todo.extend(missing.map(|(p, _)| (g.name.as_str(), p)));
            files.push((g, results));
        }
        let outcomes = self.outcomes(&todo, how.verify)?;
        let new = |((_, p), ran): (&(&str, &Program), Ran)| Recorded {
            run: Run {
                name: p.name.clone(),
                hash: p.hash,
                image: p.image.clone(),
                outcome: ran.outcome,
            },
            left_out: ran.left_out,
        };
        let mut runs = todo.iter().zip(outcomes).map(new);
        let files = files.into_iter().map(|(g, results)| ResultFile {
            group: g.name.clone(),
            idcode,
            results: results
                .into_iter()
                .filter_map(|r| r.or_else(|| runs.next()))
                .collect(),
        });
        Ok((files.collect(), todo.len()))
    }

    /// What differs from the start state where the program of `image` starts behind itself: scrubbed and loaded once more,
    /// but not run.
    fn left_of(&mut self, image: &[u8]) -> Result<Option<String>, Error> {
        let start = self.outcome(image)?.start;
        self.scrub()?;
        self.load(image, &start)?;
        let (state, _) = self.collect(End::Sleep)?;
        let left = state.to_fields(&start);
        Ok(Some(left).filter(|l| l != "sleep||"))
    }

    /// Runs the self-test on `images`, the image of each of [`selftest_names`] in their order: each twice, the second
    /// time in the reverse order. The lines of the programs whose outcome isn't the one worked by hand. Before them the
    /// start state read back behind the last one, which leaves the FPU in use.
    ///
    /// # Errors
    /// As [`Programs::record`].
    pub fn selftest(&mut self, images: &[Vec<u8>]) -> Result<Vec<String>, Error> {
        let programs: Vec<Program> = selftest_names()
            .zip(images)
            .map(|(name, image)| Program {
                name: name.into(),
                // #[gamma::skip(literal.int_increment, reason = "the self-test reads no hash")]
                hash: 0,
                image: image.clone(),
            })
            .collect();
        let all: Vec<(&str, &Program)> = programs.iter().map(|p| ("selftest", p)).collect();
        let fp = &programs[programs.len() - 1];
        let left = self.left_of(&fp.image);
        let left = left.map_err(|e| case("selftest", &fp.name, &e))?;
        let outcomes = self.outcomes(&all, true)?;
        let mut wrong: Vec<String> = left
            .iter()
            .map(|l| format!("the start state: {l}"))
            .collect();
        for ((p, ran), (_, expected)) in programs.iter().zip(&outcomes).zip(SELFTEST) {
            let got = ran.fields();
            if got != expected {
                wrong.push(format!("{}: expected {expected}, got {got}", p.name));
            }
        }
        Ok(wrong)
    }
}

#[cfg(test)]
mod tests;
