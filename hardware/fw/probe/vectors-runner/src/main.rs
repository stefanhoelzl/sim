//! The ISA vectors' runner (specs/architecture/isa-vectors.md, "A run on the board"), in the `STM32U575`'s `SRAM2`.
//!
//! The debugger writes this image at `0x2003_0000` and starts it at `reset_entry`; it is never flashed. It sets the core
//! clock to 160 MHz, and per record of a batch ([`vectors_protocol::Record`]) makes the windows the baseline, sets the
//! monitor, the special registers, and the general registers, closes its own area and the batch with the MPU, and
//! enters the case on the batch's [`Mode`]:
//!
//! ```text
//!  Halting: a BKPT at the pc ──► the debugger steps the instruction, pends an NMI ──► collect
//!  Monitor: DebugMonitor pended ──► its handler returns into the case with MON_STEP ──► DebugMonitor ──► collect
//!  Bkpt:    the BKPT itself, halting debug and DebugMonitor off ──► HardFault (HFSR.DEBUGEVT) ──► fault
//! ```
//!
//! A case of an FP class ([`vectors_protocol::FP`]) has its FP registers loaded last before it is entered, and captured
//! first at the collect's or the fault's entry, on each mechanism alike. FPCCR has its reset value while it runs, so that
//! a new context shows, and an entry with one active reserves the FP words of its frame, which nothing writes, since the
//! capture ends the lazy save before the runner's first FP instruction:
//!
//! ```text
//!  S0 to S31, FPSCR, FPDSCR, FPCCR, CPACR ──► Halting, Bkpt: MSR CONTROL with FPCA ──► the case
//!                                         └──► Monitor: LSPACT and FType say FPCA, the return loads no FP word ──► the case
//!  the case ──► NMI, DebugMonitor, a fault ──► FPCCR 0, then FPSCR and S0 to S31, FPCA NOT EXC_RETURN.FType ──► CPACR 0
//! ```
//!
//! The collect reads the registers, compares the data and stack windows with the baseline, reads back the MPU and the
//! SCB, and appends the outcome record; a fault or an SVC of the case goes to `fault`, which records it. Both return
//! into the runner in Thread mode.
#![no_std]
#![no_main]
#![deny(unsafe_code)]

mod hw;

use hw::{r32, w8, w16, w32};
use sim_vectors_format::{Fp, FpEnd, layout};
use vectors_protocol::{
    BKPT_IN_HARDFAULT, COMPARED, COMPARED_WORDS, FP, FP_WORDS, Fault, Filler, Mode, NO_CLOSE, Out,
    RECORD_WORDS, Record, SETUP_CHANGED, Status, Values, WILD_SP, compare, end_final, fp_at, fp_of,
    header, map, msg, write_final, write_fp, write_other,
};

const VTOR: u32 = 0xE000_ED08;
const AIRCR: u32 = 0xE000_ED0C;
const SCR: u32 = 0xE000_ED10;
const CCR: u32 = 0xE000_ED14;
const SHPR1: u32 = 0xE000_ED18;
const SHCSR: u32 = 0xE000_ED24;
const CFSR: u32 = 0xE000_ED28;
const HFSR: u32 = 0xE000_ED2C;
const DFSR: u32 = 0xE000_ED30;
const MMFAR: u32 = 0xE000_ED34;
const BFAR: u32 = 0xE000_ED38;
const CPACR: u32 = 0xE000_ED88;
const FPCCR: u32 = 0xE000_EF34;
const FPDSCR: u32 = 0xE000_EF3C;
const MPU_CTRL: u32 = 0xE000_ED94;
const MPU_RNR: u32 = 0xE000_ED98;
const MPU_RBAR: u32 = 0xE000_ED9C;
const MPU_RLAR: u32 = 0xE000_EDA0;
const MPU_MAIR0: u32 = 0xE000_EDC0;
/// The debugger's message register, which privileged software writes too [DDI0553 rB.z §D1.2.33 p.1512].
const DCRDR: u32 = 0xE000_EDF8;
const DEMCR: u32 = 0xE000_EDFC;
const RCC: u32 = 0x4602_0C00;
const PWR_VOSR: u32 = 0x4602_080C;
/// `FLASH_ACR` (non-secure): its LATENCY is the oracle's one FLASH write.
const FLASH_ACR: u32 = 0x4002_2000;

/// `DEMCR`'s `MON_EN`, `MON_PEND`, `MON_STEP`, TRCENA.
const MON_EN: u32 = 1 << 16;
const MON_PEND: u32 = 1 << 17;
const MON_STEP: u32 = 1 << 18;
const TRCENA: u32 = 1 << 24;

/// FPCCR after a reset, ASPEN and LSPEN 1, and its LSPACT [DDI0553 rB.z §D1.2.100 p.1633-1638].
const FPCCR_RESET: u32 = 0xC000_0000;
const LSPACT: u32 = 1;
/// CONTROL.FPCA [DDI0553 rB.z §D1.2.29 p.1517].
const FPCA: u32 = 1 << 2;
/// `EXC_RETURN.FType`: 0 where the frame has the FP words, those of an active context [DDI0553 rB.z §B3.19].
const FTYPE: u32 = 1 << 4;

/// The launch record's words (`hw::launch`).
const L_MSG: usize = 0;
const L_EXADDR: usize = 1;
const L_EXSIZE: usize = 2;
const L_PSP: usize = 3;
const L_BASEPRI: usize = 4;
const L_PRIMASK: usize = 5;
const L_FAULTMASK: usize = 6;
const L_APSR: usize = 7;
const L_MSP: usize = 8;
const L_CONTROL: usize = 9;
const L_REGS: usize = 10;
const L_PC: usize = 24;
const L_RLAR2: usize = 25;
const L_RLAR3: usize = 26;
const L_WILD: usize = 27;
const L_WILD_SP: usize = 28;
const L_CLOSE: usize = 29;

/// The `DebugMonitor` record's words (`hw::dmrec`).
const D_DEMCR: usize = 0;
const D_EXC: usize = 1;
const D_MSP: usize = 2;
const D_PSP: usize = 3;
const D_R4: usize = 4;
const D_LAUNCH: usize = 15;

/// Where a run is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Stepping,
    After,
}

/// The runner's state between its entries.
struct State {
    phase: Phase,
    /// The record under way.
    i: u32,
    /// The outcome words so far.
    out: usize,
    mode: Mode,
    options: u32,
    /// The record under way.
    rec: Option<Record>,
    /// Its FP state, of a batch with FP parts.
    fp: Option<Fp>,
    /// The windows hold the baseline of `filler`'s pattern and the code region `rs..re`.
    filler: Option<Filler>,
    rs: u32,
    re: u32,
    /// The instruction written in the code region: its address, bytes, and size.
    insn: (u32, u32, u32),
    /// The `DebugMonitor` run's launch frame: its first byte and the end of what is written, the case's SP of a basic one.
    launch_frame: (u32, u32),
    setup: [u32; 32],
    setup_len: usize,
}

impl State {
    const INIT: Self = Self {
        phase: Phase::Idle,
        i: 0,
        out: 0,
        mode: Mode::Halting,
        options: 0,
        rec: None,
        fp: None,
        filler: None,
        rs: layout::CODE,
        re: layout::CODE,
        insn: (0, 0, 0),
        launch_frame: (0, 0),
        setup: [0; 32],
        setup_len: 0,
    };
}

static mut STATE: State = State::INIT;

/// The runner's state.
#[expect(
    unsafe_code,
    reason = "the runner's one global state, used by one core without interrupts"
)]
#[expect(
    clippy::deref_addrof,
    reason = "a static mut only through its raw pointer, as the 2024 edition asks"
)]
fn st() -> &'static mut State {
    // SAFETY: one core, no interrupt but the collect's exceptions, which run while Thread code doesn't.
    unsafe { &mut *(&raw mut STATE) }
}

/// A word of the batch's header.
fn hdr(word: u32) -> u32 {
    r32(map::BATCH + 4 * word)
}

/// Sets a word of the batch's header.
fn set_hdr(word: u32, v: u32) {
    w32(map::BATCH + 4 * word, v);
}

/// The record `i` of the batch.
fn record(i: u32) -> Option<Record> {
    let mut w = [0; RECORD_WORDS];
    let at = map::INPUTS + i * vectors_protocol::RECORD_BYTES;
    for (n, x) in (0u32..).zip(w.iter_mut()) {
        *x = r32(at + 4 * n);
    }
    Record::from_words(&w)
}

/// The FP state of the record `i`, of a batch with FP parts.
fn fp_part(i: u32) -> Option<Fp> {
    if st().options & FP == 0 {
        return None;
    }
    let mut w = [0; FP_WORDS];
    for (n, x) in (0u32..).zip(w.iter_mut()) {
        *x = r32(fp_at(i) + 4 * n);
    }
    Some(fp_of(&w))
}

/// Gives the case its FP state, if it has one: the last thing before it is entered.
fn load_fp() {
    let Some(fp) = st().fp else {
        return;
    };
    hw::load_fp(&hw::FpLoad {
        s: fp.s,
        fpscr: fp.fpscr,
        fpdscr: fp.fpdscr,
        fpccr: FPCCR_RESET,
        // CP10 in bits 21:20, CP11 in 23:22 [DDI0553 rB.z §D1.2.14 p.1483].
        cpacr: fp.cp10 << 20 | fp.cp10 << 22,
    });
}

/// Whether the case starts in an active FP context.
fn starts_with_fpca() -> bool {
    st().fp.is_some_and(|fp| fp.fpca == 1)
}

/// The size of the frame that `exc_return` names: with the FP words, written or reserved, where its `FType` is 0.
const fn frame_size(exc_return: u32) -> u32 {
    if exc_return & FTYPE == 0 { 0x68 } else { 0x20 }
}

/// The outcome records.
fn out() -> Out<'static> {
    let words = ((map::OUT_END - map::OUT) / 4) as usize;
    Out::new(hw::words(map::OUT, words), st().out)
}

/// Whether halting debug is on for the batch: then a message goes to the debugger by a BKPT, else in the header.
fn halting() -> bool {
    st().mode == Mode::Halting
}

/// Ends the batch with an error: a message, and no more runs.
fn fail(code: u32) -> ! {
    if halting() {
        loop {
            hw::halt_with(msg::make(msg::ERROR, code));
        }
    }
    set_hdr(header::CMD, msg::make(msg::ERROR, code));
    hw::idle()
}

/// The RBAR and RLAR of a region: AP 0b01 (read-write at any privilege) or 0b11 (read-only), XN 0, Attr0.
fn rbar(base: u32, ro: bool) -> u32 {
    base & !31 | if ro { 0b11 << 1 } else { 0b01 << 1 }
}

fn rlar(end: u32) -> u32 {
    (end - 1) & !31 | 1
}

fn region(n: u32, rb: u32, rl: u32) {
    w32(MPU_RNR, n);
    w32(MPU_RBAR, rb);
    w32(MPU_RLAR, rl);
}

/// The MPU: 0 the code window, 1 the data and stack windows, 2 the area, 3 the batch, 4 the gate; no background
/// region, HFNMIENA set so that `FAULTMASK` leaves it on [DDI0553 rB.z p.282 RRHSF].
fn mpu_setup() {
    w32(MPU_CTRL, 0);
    w32(MPU_MAIR0, 0xFF);
    for n in 0..8 {
        region(n, 0, 0);
    }
    region(
        0,
        rbar(layout::CODE, true),
        rlar(layout::CODE + layout::CODE_SIZE),
    );
    region(1, rbar(layout::DATA, false), rlar(layout::STACK_TOP));
    region(2, rbar(map::AREA, false), rlar(map::AREA_END));
    region(3, rbar(map::BATCH, false), rlar(map::BATCH_END));
    region(4, rbar(map::GATE, false), rlar(map::AREA));
    let l = hw::launch();
    l[L_RLAR2] = rlar(map::AREA_END);
    l[L_RLAR3] = rlar(map::BATCH_END);
    w32(MPU_RNR, 0);
    w32(MPU_CTRL, 0b011);
    hw::barrier();
}

/// The code window read-write for the runner (`open`) or read-only to the case.
fn code_window(open: bool) {
    region(
        0,
        rbar(layout::CODE, !open),
        rlar(layout::CODE + layout::CODE_SIZE),
    );
    w32(MPU_RNR, 0);
    hw::barrier();
}

fn scb_setup() {
    w32(VTOR, map::AREA);
    // MEMFAULTENA, BUSFAULTENA, USGFAULTENA; the active and pending bits stay (a handler may run).
    w32(SHCSR, r32(SHCSR) & !(0xF << 16) | 0x7 << 16);
    w32(CPACR, 0);
    w32(SCR, 0);
    for n in 0..3 {
        w32(SHPR1 + 4 * n, 0);
    }
    w32(CCR, 0x201);
    hw::barrier();
}

/// The setup the runner checks after each run.
fn setup_read(buf: &mut [u32; 32]) -> usize {
    let mut n = 0;
    let mut put = |v: u32| {
        buf[n] = v;
        n += 1;
    };
    for a in [
        VTOR,
        CCR,
        CPACR,
        AIRCR,
        SCR,
        SHPR1,
        SHPR1 + 4,
        SHPR1 + 8,
        MPU_CTRL,
        MPU_MAIR0,
        DEMCR,
    ] {
        put(r32(a));
    }
    put(r32(SHCSR) & 0x000F_0000);
    for r in 0..5 {
        w32(MPU_RNR, r);
        put(r32(MPU_RBAR));
        put(r32(MPU_RLAR));
    }
    w32(MPU_RNR, 0);
    n
}

/// Writes the setup again where a case changed it; whether it did.
fn setup_check() -> bool {
    let s = st();
    let mut buf = [0; 32];
    let n = setup_read(&mut buf);
    if buf[..n] == s.setup[..s.setup_len] {
        return false;
    }
    let demcr = s.setup[10];
    scb_setup();
    mpu_setup();
    w32(DEMCR, demcr);
    true
}

/// 160 MHz: PLL1 from MSIS 4 MHz (M 1, N 80, R 2), voltage range 1 with the booster, `FLASH_ACR.LATENCY` 4 read back
/// first [RM0456 r7 §7.3.3 Table 54 p.295, §10.5.4 pp.410-411]. Never below the reset clock.
fn clock(mode: u32) {
    if mode != vectors_protocol::Clock::Mhz160 as u32 || r32(RCC + 0x1C) & 0xC == 0xC {
        return;
    }
    w32(RCC + 0x94, r32(RCC + 0x94) | 1 << 2);
    let _ = r32(RCC + 0x94);
    w32(RCC + 0x28, 1 | 1 << 18);
    w32(PWR_VOSR, 3 << 16 | 1 << 18);
    while r32(PWR_VOSR) & (1 << 15 | 1 << 14) != (1 << 15 | 1 << 14) {}
    w32(FLASH_ACR, r32(FLASH_ACR) & !0xF | 4);
    while r32(FLASH_ACR) & 0xF != 4 {}
    w32(RCC + 0x34, 0x4F | 1 << 9 | 1 << 16 | 1 << 24);
    w32(RCC, r32(RCC) | 1 << 24);
    while r32(RCC) & (1 << 25) == 0 {}
    w32(RCC + 0x1C, r32(RCC + 0x1C) & !3 | 3);
    while r32(RCC + 0x1C) & 0xC != 0xC {}
}

pub(crate) fn runner_init() {
    clock(hdr(header::CLOCK));
    scb_setup();
    mpu_setup();
    w32(DEMCR, r32(DEMCR) | TRCENA);
    let s = st();
    s.filler = None;
    s.phase = Phase::Idle;
    w32(DFSR, 0x1F);
}

/// The batch's mode set: `DebugMonitor` on for its step, off for a BKPT's route; the setup read again.
fn start() {
    let s = st();
    let m = hdr(header::MODE);
    s.mode = Mode::of(m).unwrap_or(Mode::Halting);
    s.options = m & !0xFF;
    s.i = 0;
    s.out = 0;
    s.phase = Phase::Idle;
    let demcr = r32(DEMCR) & !(MON_EN | MON_PEND | MON_STEP);
    w32(
        DEMCR,
        if s.mode == Mode::Monitor {
            demcr | MON_EN
        } else {
            demcr
        },
    );
    let mut buf = [0; 32];
    s.setup_len = setup_read(&mut buf);
    s.setup = buf;
    set_hdr(header::CMD, header::RUNNING);
}

pub(crate) fn runner_main() -> ! {
    let s = st();
    if hdr(header::CMD) == header::START {
        start();
    } else if s.phase == Phase::After {
        s.i += 1;
        s.phase = Phase::Idle;
    }
    let n = hdr(header::N).min(map::MAX_INPUTS);
    if hdr(header::CMD) != header::RUNNING || s.i >= n {
        let ready = hdr(header::CMD) != header::RUNNING;
        set_hdr(header::OUT_WORDS, u32::try_from(s.out).unwrap_or(0));
        set_hdr(header::CMD, header::DONE);
        end_batch(ready)
    }
    set_hdr(header::PROGRESS, s.i);
    let Some(rec) = record(s.i) else { fail(1) };
    s.rec = Some(rec);
    s.fp = fp_part(s.i);
    prepare(&rec);
    w32(CFSR, r32(CFSR));
    w32(HFSR, r32(HFSR));
    w32(DFSR, 0x1F);
    let l = hw::launch();
    l[L_CLOSE] = u32::from(s.options & NO_CLOSE == 0);
    l[L_WILD] = 0;
    s.phase = Phase::Stepping;
    if s.mode == Mode::Monitor {
        dm_prepare(&rec);
        load_fp();
        hw::barrier();
        w32(DEMCR, r32(DEMCR) | MON_PEND);
        hw::barrier();
        hw::idle()
    }
    l[L_MSG] = msg::make(msg::CASE, s.i);
    let (ex_addr, ex_size) = rec.exclusive.unwrap_or((0, 0));
    l[L_EXADDR] = ex_addr;
    l[L_EXSIZE] = ex_size;
    l[L_PSP] = rec.psp;
    l[L_BASEPRI] = rec.basepri;
    l[L_PRIMASK] = rec.primask;
    l[L_FAULTMASK] = rec.faultmask;
    l[L_APSR] = rec.xpsr;
    l[L_MSP] = rec.msp;
    l[L_CONTROL] = rec.control | if starts_with_fpca() { FPCA } else { 0 };
    l[L_REGS..L_REGS + 13].copy_from_slice(&rec.regs[..13]);
    l[L_REGS + 13] = rec.regs[14];
    l[L_PC] = rec.regs[15] | 1;
    hw::barrier();
    load_fp();
    hw::enter_case()
}

/// The code region of `pc`, as the format's `regions`.
fn code_region(pc: u32) -> (u32, u32) {
    let [code, ..] = sim_vectors_format::regions(pc);
    code
}

/// Writes the instruction's bytes `(at, insn, size)` (`put`) or the pattern's back.
fn overlay(f: &Filler, (at, insn, size): (u32, u32, u32), put: bool) {
    for (n, a) in (0..size).zip(at..) {
        let pattern = f.pattern().word(a & !3).to_le_bytes()[(a & 3) as usize];
        w8(
            a,
            if put {
                insn.to_le_bytes()[n as usize & 3]
            } else {
                pattern
            },
        );
    }
}

/// Makes the windows the baseline of `rec`, the instruction at its pc (a BKPT there for the debugger's step).
fn prepare(rec: &Record) {
    let s = st();
    let pc = rec.regs[15];
    let (rs, re) = code_region(pc);
    let same = s
        .filler
        .as_ref()
        .is_some_and(|f| f.pattern() == rec.pattern);
    code_window(true);
    if !same {
        let f = Filler::new(rec.pattern);
        f.fill(COMPARED.0, hw::words(map::SHADOW, COMPARED_WORDS));
        hw::words(COMPARED.0, COMPARED_WORDS)
            .copy_from_slice(hw::words(map::SHADOW, COMPARED_WORDS));
        s.filler = Some(f);
    }
    let Some(f) = s.filler.clone() else { fail(2) };
    if !same || (rs, re) != (s.rs, s.re) {
        hw::words(s.rs, ((s.re - s.rs) / 4) as usize).fill(0);
        f.fill(rs, hw::words(rs, ((re - rs) / 4) as usize));
    } else {
        overlay(&f, s.insn, false);
    }
    s.rs = rs;
    s.re = re;
    s.insn = (pc, rec.insn, rec.size);
    overlay(&f, s.insn, true);
    if s.mode == Mode::Halting {
        w16(pc, 0xBE00);
    }
    code_window(false);
}

/// The `DebugMonitor` run of `rec`: its exception frame under its SP, and the gate's record. With an FP context active the
/// frame has the FP words too, which nobody writes: the return with LSPACT 1 loads none [DDI0553 rB.z §E2.1.330
/// p.2057-2058], so the run excludes only the words written.
fn dm_prepare(rec: &Record) {
    let s = st();
    let psp_used = rec.control & 2 != 0;
    let sp = if psp_used { rec.psp } else { rec.msp };
    let pad = sp & 4 != 0;
    let ftype = if starts_with_fpca() { 0 } else { FTYPE };
    let frame = sp - frame_size(ftype) - if pad { 4 } else { 0 };
    let xpsr = rec.xpsr | if pad { 1 << 9 } else { 0 };
    let r = &rec.regs;
    for (n, v) in (0u32..).zip([r[0], r[1], r[2], r[3], r[12], r[14], r[15] & !1, xpsr]) {
        w32(frame + 4 * n, v);
    }
    let written = if ftype == 0 { frame + 0x20 } else { sp };
    s.launch_frame = (frame, written);
    let d = hw::dmrec();
    d[D_DEMCR] = r32(DEMCR) & !MON_PEND | MON_STEP | MON_EN;
    d[D_EXC] = 0xFFFF_FFA8 | ftype | u32::from(psp_used) << 2;
    d[D_MSP] = if psp_used { rec.msp } else { frame };
    d[D_PSP] = if psp_used { frame } else { rec.psp };
    d[D_R4..D_R4 + 8].copy_from_slice(&r[4..12]);
    d[D_LAUNCH] = 1;
}

/// In the `DebugMonitor` handler the runner pended: `BASEPRI`, nPRIV, and the monitor; the gate's `dm_go` returns into the
/// case.
pub(crate) fn dm_launch() {
    let s = st();
    let Some(rec) = s.rec else { fail(3) };
    if starts_with_fpca() {
        // The return with FType 0 clears it, sets FPCA, and leaves S0 to S15 and FPSCR as they are.
        w32(FPCCR, FPCCR_RESET | LSPACT);
    }
    hw::dm_specials(rec.basepri, rec.control, rec.exclusive);
}

/// The values of the run's start, the masks the record's.
fn before() -> Values {
    st().rec
        .as_ref()
        .map_or(Values([0; vectors_protocol::VALUES]), Values::of)
}

/// The run's index and its flags.
fn tag(flags: u32) -> (u32, u32) {
    (st().i, flags)
}

/// Compares the windows with the shadow, outside `excl`, appending the changed bytes to `o`; restores them.
fn compare_windows(o: &mut Out<'_>, excl: &[(u32, u32)]) -> u32 {
    let (cur, base) = (
        hw::words(COMPARED.0, COMPARED_WORDS),
        hw::words(map::SHADOW, COMPARED_WORDS),
    );
    match compare((cur, base), COMPARED.0, excl, &hw::equal, o) {
        Ok(n) => n,
        Err(_) => fail(4),
    }
}

/// Restores the windows without recording.
fn restore_windows() {
    let words = [0u32; 0];
    let mut none = Out::new(&mut [], 0);
    let _ = words;
    let (cur, base) = (
        hw::words(COMPARED.0, COMPARED_WORDS),
        hw::words(map::SHADOW, COMPARED_WORDS),
    );
    // Every changed byte is excluded, so nothing is appended.
    let _ = compare(
        (cur, base),
        COMPARED.0,
        &[(COMPARED.0, COMPARED.1)],
        &hw::equal,
        &mut none,
    );
}

/// Ends a run: the windows restored, the setup checked, the outcome's flags.
fn finish(flags: u32) -> u32 {
    if st().fp.is_some() {
        w32(FPCCR, FPCCR_RESET);
        w32(FPDSCR, 0);
    }
    w32(CFSR, r32(CFSR));
    w32(HFSR, r32(HFSR));
    w32(DFSR, 0x1F);
    flags | if setup_check() { SETUP_CHANGED } else { 0 }
}

fn push_other(status: Status, flags: u32, f: Option<&Fault>) {
    let mut o = out();
    if write_other(&mut o, tag(flags), status, f).is_err() {
        fail(5);
    }
    st().out = o.len();
}

/// Appends the record of the FP registers the case left, if it has an FP state, behind the run's own.
fn push_fp() {
    let Some(fp) = st().fp else {
        return;
    };
    let (s, fpscr, exc_return) = hw::captured();
    let after = FpEnd {
        s,
        fpscr,
        fpca: u32::from(exc_return & FTYPE == 0),
    };
    let mut o = out();
    if write_fp(&mut o, st().i, &FpEnd::from(fp), &after).is_err() {
        fail(10);
    }
    st().out = o.len();
}

/// The collect of a run that ended in Thread mode: the NMI after the debugger's step, or the `DebugMonitor` step's
/// exception. Its frame's address and `EXC_RETURN` are in the saved words.
pub(crate) fn collect() {
    let s = st();
    if s.phase != Phase::Stepping {
        fail(6);
    }
    s.phase = Phase::After;
    // The collect's own stacking faulted (MSTKERR, STKERR, STKOF): SP left the windows; the debugger runs it again.
    if r32(CFSR) & (1 << 4 | 1 << 12 | 1 << 20) != 0 {
        w32(SHCSR, r32(SHCSR) & !(7 << 12 | 1 << 21));
        restore_windows();
        let flags = finish(0);
        push_other(Status::Redo, flags, None);
        return;
    }
    let sv = hw::saved();
    let launch = hw::launch();
    let frame = sv[8];
    let wild = (launch[L_WILD] != 0).then_some(launch[L_WILD_SP]);
    let Some(rec) = s.rec else { fail(7) };
    let after = values_after(&sv, wild);
    let regs = &after.0;
    let wild = wild.is_some();
    launch[L_WILD] = 0;
    let fault = Fault {
        ipsr: 0,
        cfsr: r32(CFSR),
        hfsr: r32(HFSR),
        mmfar: r32(MMFAR),
        bfar: r32(BFAR),
        dfsr: r32(DFSR),
        pc: regs[15],
    };
    let lockup = regs[15] == 0xEFFF_FFFE;
    let bkpt = s.mode == Mode::Halting && rec.is_bkpt() && regs[15] == rec.regs[15];
    let flags = u32::from(wild) * WILD_SP;
    if lockup || bkpt {
        restore_windows();
        let flags = finish(flags);
        push_other(
            if lockup { Status::Lockup } else { Status::Bkpt },
            flags,
            lockup.then_some(&fault),
        );
        return;
    }
    push_final(s, &after, frame, wild, flags);
}

/// The final record of a run that ended in Thread mode: its values `after`, and the windows' changed bytes but those of
/// the collect's frame at `frame` (none where SP left the windows, `wild`) and of the launch's frame.
fn push_final(s: &mut State, after: &Values, frame: u32, wild: bool, flags: u32) {
    let mut excl = [(0, 0); 2];
    if !wild {
        excl[0] = (frame, frame + 0x20);
    }
    if s.mode == Mode::Monitor {
        excl[1] = s.launch_frame;
    }
    let mut o = out();
    let Ok(at) = write_final(
        &mut o,
        tag(flags),
        if wild { 0 } else { frame },
        &before(),
        after,
    ) else {
        fail(8)
    };
    let n = compare_windows(&mut o, &excl);
    end_final(&mut o, at, n);
    let flags = finish(flags);
    if flags & SETUP_CHANGED != 0 {
        // The header word of the record, its flag added.
        let words = hw::words(map::OUT, ((map::OUT_END - map::OUT) / 4) as usize);
        if let Some(h) = words.get_mut(s.out) {
            *h |= SETUP_CHANGED << 16;
        }
    }
    s.out = o.len();
    push_fp();
}

/// A fault, an SVC, or a BKPT's `HardFault` of the case: `ipsr`, the frame's address, `EXC_RETURN`. Entered from the gate's
/// stub, after the NMI (or nothing) returned into it.
pub(crate) fn fault(ipsr: u32, frame: u32) {
    let s = st();
    let ipsr = ipsr & 0x1FF;
    if s.phase == Phase::After {
        // A fault the case left pending (a HardFault its failed stacking escalated) preempted the runner's handler of
        // the same run: it goes, and a run without a record goes to the debugger's careful path.
        w32(SHCSR, r32(SHCSR) & !(7 << 12 | 1 << 21));
        w32(CFSR, r32(CFSR));
        w32(HFSR, r32(HFSR));
        return;
    }
    if s.phase != Phase::Stepping {
        // The runner's own fault: what the host prints, in the header after its six words.
        let pc = if frame.trailing_zeros() >= 2 && (layout::CODE..map::BATCH_END).contains(&frame) {
            r32(frame + 24)
        } else {
            0
        };
        let phase = s.phase as u32;
        for (n, v) in (6u32..).zip([
            ipsr,
            r32(CFSR),
            r32(HFSR),
            r32(MMFAR),
            r32(BFAR),
            r32(DFSR),
            frame,
            pc,
            phase,
            s.i,
        ]) {
            set_hdr(n, v);
        }
        fail(0x100 | ipsr);
    }
    s.phase = Phase::After;
    let Some(rec) = s.rec else { fail(9) };
    let in_windows =
        frame.trailing_zeros() >= 2 && frame >= layout::DATA && frame + 0x20 <= layout::STACK_TOP;
    let pc = if in_windows { r32(frame + 24) } else { 0 };
    let f = Fault {
        ipsr,
        cfsr: r32(CFSR),
        hfsr: r32(HFSR),
        mmfar: r32(MMFAR),
        bfar: r32(BFAR),
        dfsr: r32(DFSR),
        pc,
    };
    if s.mode == Mode::Bkpt && ipsr == 3 && s.options & BKPT_IN_HARDFAULT != 0 {
        // The self-test: a BKPT inside the HardFault handler, which can't escalate: a lockup.
        hw::bkpt();
    }
    // The DebugMonitor step: the case completed (DFSR.HALTED), or set PRIMASK and ran on to a later fault (another pc),
    // and the step's own exception didn't come: the debugger runs it again.
    let svc_after = ipsr == 11 && pc == rec.regs[15].wrapping_add(rec.size);
    let ran_on = !in_windows || (pc != rec.regs[15] && !svc_after);
    let redo = s.mode == Mode::Monitor && (f.dfsr & 1 != 0 || ran_on);
    // No fault the case left pending, a HardFault (HARDFAULTPENDED) included, may follow the runner into Thread mode.
    w32(SHCSR, r32(SHCSR) & !(7 << 12 | 1 << 21));
    restore_windows();
    let flags = finish(0);
    if redo {
        push_other(Status::Redo, flags, None);
    } else {
        push_other(Status::Exception, flags, Some(&f));
        push_fp();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    fail(0xFF)
}

/// The batch's end: with halting debug on a BKPT and a message (ready, or done with the outcome words), else the host
/// halts the core where it waits.
fn end_batch(ready: bool) -> ! {
    if !(halting() || ready) {
        hw::idle()
    }
    let m = if ready {
        msg::make(msg::READY, 0)
    } else {
        msg::make(msg::DONE, hdr(header::OUT_WORDS))
    };
    loop {
        hw::halt_with(m);
    }
}

/// The values a run in Thread mode left, from the collect's saved words `sv` (R4 to R11, the frame's address,
/// `EXC_RETURN`, MSP, PSP, CONTROL, PRIMASK, FAULTMASK, BASEPRI) and its frame; the case's SP the debugger moved to the
/// mailbox where it left the windows (`wild`).
fn values_after(sv: &[u32; 16], wild: Option<u32>) -> Values {
    let (frame, exc) = (sv[8], sv[9]);
    let word = |n: u32| r32(frame + 4 * n);
    let xpsr = word(7);
    let sp = wild.unwrap_or(frame + frame_size(exc) + if xpsr & (1 << 9) != 0 { 4 } else { 0 });
    let psp_used = exc & 4 != 0;
    let mut v = [0; vectors_protocol::VALUES];
    v[..4].copy_from_slice(&[word(0), word(1), word(2), word(3)]);
    v[4..12].copy_from_slice(&sv[..8]);
    v[12] = word(4);
    v[13] = sp;
    v[14] = word(5);
    v[15] = word(6);
    v[16] = xpsr & !(1 << 9);
    v[17] = if psp_used { sv[10] } else { sp };
    v[18] = if psp_used { sp } else { sv[11] };
    v[19] = sv[12] & 1
        | u32::from(psp_used) << 1
        | (sv[13] & 1) << 8
        | (sv[14] & 1) << 16
        | (sv[15] & 0xFF) << 24;
    Values(v)
}
