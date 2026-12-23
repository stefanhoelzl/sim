//! The experiments that need the debugger's own hands: SysTick under a halt and a step, the core's options, the sweeps of
//! accesses, the cost, and the runner beside a case.

use super::*;

/// One step by the debugger, interrupts masked as `mask` says.
fn step(b: &mut Board, mask: u32) -> Res<()> {
    b.w(DHCSR, KEY | EN | STEP | mask)?;
    let t = Instant::now();
    while b.r(DHCSR)? & S_HALT == 0 {
        if t.elapsed() > LIMIT {
            return Err("the step doesn't halt".into());
        }
    }
    Ok(())
}

pub(crate) fn systick(b: &mut Board) -> Res<()> {
    b.reset_halt()?;
    println!(
        "after the reset: SYST_CSR {:#x} CALIB {:#x}",
        b.r(SYST)?,
        b.r(SYST + 12)?
    );
    b.setup()?;
    for v in [0, 4] {
        b.w(SYST, v)?;
        println!("SYST_CSR written {v:#x} reads {:#x}", b.r(SYST)?);
    }
    // A loop of 16 NOPs and a branch at CODE + 0x100, SysTick at its largest reload.
    let mut im = vec![STACK_TOP, CODE + 0x101];
    im.resize(15, 0);
    im.push(CODE + 0x101); // SysTick's vector: the loop itself
    im.resize(0x40, 0);
    im.extend([0xBF00_BF00; 8]);
    im.push(0xBF00_E7EE); // b CODE + 0x100
    for source in [4, 0] {
        b.load(&im, &Start::default())?;
        b.write(SYST, &[0, 0xFF_FFFF, 0])?;
        b.w(SYST, source | 1)?;
        let (x, y) = (b.r(SYST + 8)?, b.r(SYST + 8)?);
        println!("CLKSOURCE {}: enabled while halted: CVR {x:x}, then {y:x}", source >> 2);
        b.w(DHCSR, KEY | EN | HALT)?;
        b.w(DHCSR, KEY | EN)?;
        std::thread::sleep(Duration::from_millis(5));
        b.halt()?;
        let c = b.r(SYST + 8)?;
        std::thread::sleep(Duration::from_millis(100));
        println!(
            "  after 5 ms of running, halted: CVR {c:x}, 100 ms later {:x}",
            b.r(SYST + 8)?
        );
        for mask in [MASKINTS, 0] {
            b.w(DHCSR, KEY | EN | HALT | mask)?;
            let mut line = Vec::new();
            let mut last = b.r(SYST + 8)?;
            for _ in 0..18 {
                step(b, mask)?;
                let v = b.r(SYST + 8)?;
                line.push(format!("{}", i64::from(last) - i64::from(v)));
                last = v;
            }
            println!(
                "  18 steps, C_MASKINTS {}: CVR falls by {}",
                u32::from(mask != 0),
                line.join(" ")
            );
        }
    }
    // COUNTFLAG and the debugger's reads.
    b.w(DHCSR, KEY | EN | HALT)?;
    b.load(&im, &Start::default())?;
    b.write(SYST, &[0, 99, 0])?;
    b.w(SYST, 5)?;
    b.w(DHCSR, KEY | EN)?;
    std::thread::sleep(Duration::from_millis(1));
    b.halt()?;
    println!(
        "three reads of SYST_CSR by the debugger after wraps: {:x} {:x} {:x}",
        b.r(SYST)?,
        b.r(SYST)?,
        b.r(SYST)?
    );
    // A wrap under steps, TICKINT set.
    for mask in [MASKINTS, 0] {
        b.scrub()?;
        b.load(&im, &Start::default())?;
        b.w(DHCSR, KEY | EN | HALT | mask)?;
        b.write(SYST, &[0, 9, 0])?;
        b.w(SYST, 7)?;
        let mut line = Vec::new();
        for _ in 0..14 {
            step(b, mask)?;
            let (v, c, i, x) = (b.r(SYST + 8)?, b.r(SYST)?, b.r(ICSR)?, b.reg(0x10)?);
            line.push(format!("{v:x}/{}/{}/{}", c >> 16, i >> 26 & 1, x & 0x1FF));
        }
        println!(
            "steps over a wrap, reload 9, C_MASKINTS {}: CVR/COUNTFLAG/PENDSTSET/IPSR {}",
            u32::from(mask != 0),
            line.join(" ")
        );
    }
    b.w(DHCSR, KEY | EN | HALT)
}

pub(crate) fn options(b: &mut Board) -> Res<()> {
    b.setup()?;
    println!(
        "CPUID {:#x} ICTR {:#x} DBGMCU_IDCODE {:#x}",
        b.r(0xE000_ED00)?,
        b.r(0xE000_E004)?,
        b.r(0xE004_4000)?
    );
    b.write(NVIC, &[u32::MAX; 16])?;
    println!("NVIC_ISER0..15 after ones: {}", hex(&b.words(NVIC, 16)?));
    b.write(NVIC + 0x80, &[u32::MAX; 16])?;
    println!("NVIC_ISER0..15 after NVIC_ICER ones: {}", hex(&b.words(NVIC, 16)?));
    b.write(NVIC + 0x300, &[u32::MAX; 120])?;
    println!("NVIC_IPR0..119 after ones: {}", hex(&b.words(NVIC + 0x300, 120)?));
    b.write(NVIC + 0x300, &[0; 120])?;
    b.write(NVIC + 0x100, &[u32::MAX; 16])?;
    println!("NVIC_ISPR0..15 after ones: {}", hex(&b.words(NVIC + 0x100, 16)?));
    println!("ICSR then: {:#x}", b.r(ICSR)?);
    b.write(NVIC + 0x180, &[u32::MAX; 16])?;
    println!(
        "NVIC_ISPR0..15 after NVIC_ICPR ones: {}",
        hex(&b.words(NVIC + 0x100, 16)?)
    );
    b.write(SHPR1, &[u32::MAX; 3])?;
    println!("SHPR1..3 after ones: {}", hex(&b.words(SHPR1, 3)?));
    b.write(SHPR1, &[0; 3])?;
    b.w(VTOR, u32::MAX)?;
    println!("VTOR after ones: {:#x}", b.r(VTOR)?);
    b.w(VTOR, CODE)?;
    b.write(SYST, &[0, u32::MAX])?;
    println!("SYST_RVR after ones: {:#x}", b.r(SYST + 4)?);
    b.set_reg(0x14, 0xFF00)?;
    println!(
        "CONTROL, FAULTMASK, BASEPRI, PRIMASK after BASEPRI 0xFF: {:#x}",
        b.reg(0x14)?
    );
    b.set_reg(0x14, 0)
}

/// An access: its address, whether it stores, its bytes, and the value it stores.
type Access = (u32, bool, u32, u32);

/// The halfword of an access: `STR{B,H} r1, [r0]` or `LDR{B,H} r2, [r0]`.
fn insn(store: bool, size: u32) -> u32 {
    match (store, size) {
        (true, 4) => 0x6001,
        (true, 2) => 0x8001,
        (true, _) => 0x7001,
        (false, 4) => 0x6802,
        (false, 2) => 0x8802,
        (false, _) => 0x7802,
    }
}

/// One access from a scrubbed state with `pokes`, privileged under PRIMASK 1 or unprivileged; the register `watch` after it.
fn one(
    b: &mut Board,
    im: &[u32],
    what: &str,
    (at, store, size, v): Access,
    privileged: bool,
    pokes: &[(u32, u32)],
    watch: Option<u32>,
) -> Res<()> {
    b.scrub()?;
    let mut im = im.to_vec();
    let start = ((im[1] & !1) - CODE) as usize;
    let word = &mut im[start / 4];
    let op = insn(store, size);
    *word = if start % 4 == 0 {
        *word & 0xFFFF_0000 | op
    } else {
        *word & 0xFFFF | op << 16
    };
    let mut s = Start {
        control: u32::from(!privileged),
        primask: u32::from(privileged),
        pokes: pokes.to_vec(),
        ..Start::default()
    };
    s.pokes.push((SHCSR, 7 << 16));
    s.regs[0] = at;
    s.regs[1] = v;
    s.regs[2] = 0xA5A5_A5A5;
    b.load(&im, &s)?;
    let before = watch.map(|w| b.r(w)).transpose()?;
    let end = b.go()?;
    let o = b.collect(end)?;
    let after = match (watch, before) {
        (Some(w), Some(x)) => format!("; {w:08x} {x:x} -> {:x}", b.r(w)?),
        _ => String::new(),
    };
    let got = match o.log.as_slice() {
        [] if store => format!("of {v:x} done"),
        [] => format!("reads {:x}", o.regs[2]),
        l => format!("exception: {}", hex(l)),
    };
    let op = format!("{}{}", if store { "store" } else { "load" }, 8 * size);
    let who = if privileged { "priv" } else { "unpriv" };
    println!("{what:<30} {who:<6} {at:08x} {op:<7} {got}{after}");
    Ok(())
}

pub(crate) fn access(b: &mut Board, dir: &Path) -> Res<()> {
    b.setup()?;
    let im = image(&dir.join("access.bin"))?;
    let shpr3 = SHPR1 + 8;
    println!("-- unprivileged; an exception's words: 0xDE00 with its number, CFSR, HFSR, BFAR, the stacked pc");
    for (what, at) in [
        ("ICSR", ICSR),
        ("SHPR1", SHPR1),
        ("SHPR3", shpr3),
        ("ISER0", NVIC),
        ("ICER0", NVIC + 0x80),
        ("ISPR0", NVIC + 0x100),
        ("ICPR0", NVIC + 0x180),
        ("IPR2", NVIC + 0x308),
        ("SYST_CSR", SYST),
        ("SYST_RVR", SYST + 4),
        ("SYST_CVR", SYST + 8),
    ] {
        for store in [false, true] {
            one(b, &im, what, (at, store, 4, 0x1000_0800), false, &[], Some(at))?;
        }
    }
    for (what, at) in [
        ("SHPR3 byte", shpr3 + 2),
        ("IPR2 byte", NVIC + 0x30B),
        ("ISER0 byte", NVIC + 1),
    ] {
        for store in [false, true] {
            one(b, &im, what, (at, store, 1, 0x80), false, &[], Some(at & !3))?;
        }
    }
    println!("-- privileged, each width and lane, PRIMASK 1");
    // Its name, its address, the pokes before, the value stored, and the register read after.
    let regs: [(&str, u32, &[(u32, u32)], u32, u32); 10] = [
        ("ICSR", ICSR, &[(NVIC, 0x800), (NVIC + 0x100, 0x800)], 0x1414_1414, ICSR),
        ("SYST_CSR", SYST, &[(SYST + 4, 0x12_3456)], 0x0606_0606, SYST),
        ("SYST_RVR", SYST + 4, &[(SYST + 4, 0x12_3456)], 0xABAB_ABAB, SYST + 4),
        ("SYST_CVR", SYST + 8, &[(SYST + 4, 0x12_3456)], 0xABAB_ABAB, SYST + 8),
        ("ISER0", NVIC, &[(NVIC, 0x0102_0408)], 0xF0F0_F0F0, NVIC),
        ("ICER0", NVIC + 0x80, &[(NVIC, 0xFFFF_FFFF)], 0xF0F0_F0F0, NVIC),
        (
            "ISPR0",
            NVIC + 0x100,
            &[(NVIC + 0x100, 0x0102_0408)],
            0xF0F0_F0F0,
            NVIC + 0x100,
        ),
        (
            "ICPR0",
            NVIC + 0x180,
            &[(NVIC + 0x100, 0xFFFF_FFFF)],
            0xF0F0_F0F0,
            NVIC + 0x100,
        ),
        (
            "IPR2",
            NVIC + 0x308,
            &[(NVIC + 0x308, 0x1020_3040)],
            0xFFFF_FFFF,
            NVIC + 0x308,
        ),
        ("SHPR3", shpr3, &[(shpr3, 0x1020_0040)], 0xFFFF_FFFF, shpr3),
    ];
    for (what, at, pokes, v, watch) in regs {
        for (size, lanes) in [(4, 1), (2, 2), (1, 4)] {
            for k in 0..lanes {
                for store in [false, true] {
                    one(b, &im, what, (at + size * k, store, size, v), true, pokes, Some(watch))?;
                }
            }
        }
        for (store, size, offset) in [(false, 4, 2), (true, 4, 2), (false, 2, 1), (true, 2, 1)] {
            one(
                b,
                &im,
                &format!("{what} unaligned"),
                (at + offset, store, size, v),
                true,
                pokes,
                Some(watch),
            )?;
        }
    }
    println!("-- ICSR's bits, privileged, PRIMASK 1");
    let (sv, st) = ([(ICSR, 1u32 << 28)], [(ICSR, 1u32 << 26)]);
    let writes: [(&str, u32, &[(u32, u32)]); 11] = [
        ("PENDSVSET", 1 << 28, &[]),
        ("PENDSVCLR", 1 << 27, &sv),
        ("PENDSV set and clear", 3 << 27, &[]),
        ("PENDSV set and clear, pending", 3 << 27, &sv),
        ("PENDSTSET", 1 << 26, &[]),
        ("PENDSTCLR", 1 << 25, &st),
        ("PENDST set and clear", 3 << 25, &[]),
        ("PENDST set and clear, pending", 3 << 25, &st),
        ("PENDNMISET", 1 << 31, &[]),
        ("PENDNMICLR", 1 << 30, &[]),
        ("the read-only bits", 0x00FF_FFFF, &[]),
    ];
    for (what, v, pokes) in writes {
        one(b, &im, what, (ICSR, true, 4, v), true, pokes, Some(ICSR))?;
    }
    println!("-- no register, or none this core implements");
    for (what, at) in [
        ("SCS + 0x000", 0xE000_E000),
        ("SCS + 0x020", 0xE000_E020),
        ("ISER5", NVIC + 0x14),
        ("ISER15", NVIC + 0x3C),
        ("SCS + 0x140, after ISER15", NVIC + 0x40),
        ("IPR36", NVIC + 0x390),
        ("SCS + 0xD8C", 0xE000_ED8C),
        ("SCS + 0xF80", 0xE000_EF80),
        ("ICSR's Non-secure alias", 0xE002_ED04),
    ] {
        for privileged in [true, false] {
            for (store, size) in [(false, 4), (true, 4), (false, 1)] {
                one(b, &im, what, (at, store, size, 0xFFFF_FFFF), privileged, &[], None)?;
            }
        }
    }
    Ok(())
}

/// Every program after every other, with a scrub between and no reset, against its outcome after a reset.
pub(crate) fn mixed(b: &mut Board, dir: &Path, names: &[String]) -> Res<()> {
    let mut first = Vec::new();
    for n in names {
        b.setup()?;
        let im = image(&dir.join(format!("{n}.bin")))?;
        let o = b.case(&im, &Start::default())?;
        first.push((n, im, o));
    }
    let (mut runs, mut differ) = (0, 0);
    for (before, a, _) in &first {
        for (n, im, want) in &first {
            b.scrub()?;
            b.load(a, &Start::default())?;
            b.go()?;
            b.scrub()?;
            let o = b.case(im, &Start::default())?;
            runs += 1;
            if o != *want {
                differ += 1;
                print(&format!("{n} after {before} differs"), &o);
            }
        }
    }
    println!(
        "{runs} pairs of {} programs without a reset, {differ} differ",
        first.len()
    );
    Ok(())
}

/// A start state that the debugger sets: exceptions pending before the first instruction, and Handler mode.
pub(crate) fn start(b: &mut Board, dir: &Path) -> Res<()> {
    let nvic = image(&dir.join("nvic.bin"))?;
    let pendsv = image(&dir.join("pendsv.bin"))?;
    b.setup()?;
    let mut s = Start {
        pokes: vec![(ICSR, 1 << 28)],
        ..Start::default()
    };
    print("pendsv.s, PendSV pending at the start", &b.case(&pendsv, &s)?);
    b.scrub()?;
    s.pokes = vec![(NVIC + 0x308, 0x4000_0000), (NVIC, 1 << 11), (NVIC + 0x100, 1 << 11)];
    print(
        "nvic.s, interrupt 11 enabled and pending at the start",
        &b.case(&nvic, &s)?,
    );
    b.scrub()?;
    s.primask = 1;
    print("the same with PRIMASK 1", &b.case(&nvic, &s)?);
    b.scrub()?;
    // Handler mode: the exception's active bit in SHCSR, IPSR by the xPSR.
    b.load(
        &pendsv,
        &Start {
            pokes: vec![(SHCSR, 1 << 11)],
            ..Start::default()
        },
    )?;
    b.set_reg(0x10, 1 << 24 | 15)?;
    println!(
        "xPSR written with IPSR 15 reads {:#x}, SHCSR {:#x}, ICSR {:#x}",
        b.reg(0x10)?,
        b.r(SHCSR)?,
        b.r(ICSR)?
    );
    let end = b.go()?;
    print("pendsv.s started so", &b.collect(end)?);
    Ok(())
}

/// A case trimmed to what a program needs: 1 KiB of data and 1 KiB of stack, the registers read in blocks, and a scrub that
/// writes in blocks.
fn lean(b: &mut Board, im: &[u32]) -> Res<()> {
    b.w(AIRCR, 0x05FA_0002)?;
    b.write(SYST, &[0, 0, 0])?;
    b.w(TIM6 + 0xC, 0)?;
    b.write(NVIC + 0x80, &[u32::MAX; 4])?;
    b.write(NVIC + 0x180, &[u32::MAX; 4])?;
    b.write(NVIC + 0x300, &[0; 32])?;
    // ICSR and VTOR; SCR to SHCSR with CCR's reset value; CFSR, HFSR, and DFSR.
    b.write(ICSR, &[1 << 27 | 1 << 25, CODE])?;
    b.write(0xE000_ED10, &[0, 0x201, 0, 0, 0, 0, u32::MAX, u32::MAX, 0x1F])?;
    b.write(CODE, im)?;
    b.write(DATA, &[0; 256])?;
    b.write(STACK_TOP - 1024, &[0; 256])?;
    for n in 0..15 {
        b.set_reg(n, 0)?;
    }
    b.set_reg(10, DATA)?;
    b.set_reg(11, 0xE000_E000)?;
    for (sel, v) in [(0x10, 1 << 24), (0x11, im[0]), (0x12, 0), (0x14, 0), (15, im[1] & !1)] {
        b.set_reg(sel, v)?;
    }
    b.w(DHCSR, KEY | EN)?;
    while b.r(DHCSR)? & S_HALT == 0 {}
    for sel in (0..17).chain([0x11, 0x12, 0x14]) {
        b.reg(sel)?;
    }
    b.words(DATA, 256)?;
    b.words(STACK_TOP - 1024, 256)?;
    b.words(SYST, 3)?;
    b.words(NVIC, 4)?;
    b.words(NVIC + 0x100, 4)?;
    b.words(NVIC + 0x200, 4)?;
    b.words(NVIC + 0x300, 32)?;
    b.words(ICSR, 14)?;
    Ok(())
}

pub(crate) fn cost(b: &mut Board, dir: &Path) -> Res<()> {
    const N: u32 = 50;
    let im = image(&dir.join("pendsv.bin"))?;
    println!("the image: {} bytes; the mean of {N}", 4 * im.len());
    b.setup()?;
    let mut time = |what: &str, f: &mut dyn FnMut(&mut Board) -> Res<()>| -> Res<()> {
        let t = Instant::now();
        for _ in 0..N {
            f(b)?;
        }
        println!("{what:<50} {:.2} ms", t.elapsed().as_secs_f64() * 1e3 / f64::from(N));
        Ok(())
    };
    let windows = ((STACK_TOP - DATA) / 4) as usize;
    time("reset, scrub, fences", &mut |b| b.setup())?;
    time("scrub", &mut |b| b.scrub())?;
    time("fences", &mut |b| b.fences())?;
    time("the image's write", &mut |b| b.write(CODE, &im))?;
    time("64 KiB of the code window written", &mut |b| {
        b.write(CODE, &vec![0; 0x4000])
    })?;
    time("the data and stack windows' write, 20 KiB", &mut |b| {
        b.write(DATA, &vec![0; windows])
    })?;
    time("their read", &mut |b| b.words(DATA, windows).map(drop))?;
    time("1 KiB written", &mut |b| b.write(DATA, &[0; 256]))?;
    time("1 KiB read", &mut |b| b.words(DATA, 256).map(drop))?;
    time("a register's write", &mut |b| b.set_reg(0, 1))?;
    time("a register's read", &mut |b| b.reg(0).map(drop))?;
    time("a word's read", &mut |b| b.r(ICSR).map(drop))?;
    time("load: image, windows, registers", &mut |b| {
        b.load(&im, &Start::default())
    })?;
    time("load and run to the halt", &mut |b| {
        b.load(&im, &Start::default())?;
        b.go().map(drop)
    })?;
    time("a whole case, after a scrub", &mut |b| {
        b.scrub()?;
        b.case(&im, &Start::default()).map(drop)
    })?;
    time("a whole case trimmed, after a trimmed scrub", &mut |b| lean(b, &im))?;
    time("a whole case, after a reset", &mut |b| {
        b.setup()?;
        b.case(&im, &Start::default()).map(drop)
    })
}

/// `vectors-runner` beside a case: its image loaded and ready, a batch of one ISA vector on the `DebugMonitor` step, a
/// program run by the debugger, the runner's setup written back, and the same batch again without a reset.
pub(crate) fn runner(b: &mut Board, dir: &Path, (reset_entry, thread_entry): (u32, u32)) -> Res<()> {
    use sim_vectors_format::{Memory, Pattern};
    use vectors_protocol::{Clock, Mode, Record, header, map, msg};
    const SETUP: [(u32, usize); 6] = [
        (VTOR, 1),
        (0xE000_ED10, 2),
        (SHPR1, 3),
        (SHCSR, 1),
        (DEMCR, 1),
        (0xE000_EDC0, 2),
    ];
    b.reset_halt()?;
    b.write(map::GATE, &image(&dir.join("vectors-runner.image"))?)?;
    b.w(DEMCR, 0)?;
    b.write(map::BATCH, &[0, 0, Clock::Mhz160 as u32, 0, 0, 0])?;
    b.set_reg(0x10, 1 << 24)?;
    b.set_reg(0x14, 0)?;
    b.set_reg(15, reset_entry)?;
    b.w(DHCSR, KEY | EN | HALT | MASKINTS)?;
    b.w(DHCSR, KEY | EN | MASKINTS)?;
    let t = Instant::now();
    while b.r(DHCSR)? & S_HALT == 0 {
        if t.elapsed() > LIMIT {
            return Err("the runner isn't ready".into());
        }
    }
    println!(
        "the runner's message {:#x} (ready {:#x})",
        b.r(DCRDR)?,
        msg::make(msg::READY, 0)
    );
    // ADDS r0, r0, r1 at 0x2000_4000.
    let mut regs = [0x11; 16];
    regs[13] = 0x2001_B840;
    regs[15] = 0x2000_4000;
    let rec = Record {
        regs,
        xpsr: 1 << 24,
        msp: 0x2001_B840,
        psp: 0x2001_B984,
        primask: 0,
        faultmask: 0,
        basepri: 0,
        control: 0,
        insn: 0x1840,
        size: 2,
        pattern: Pattern {
            memory: Memory::Word(0),
            sp: false,
        },
        exclusive: None,
    };
    let batch = |b: &mut Board| -> Res<Vec<u32>> {
        b.write(map::INPUTS, &rec.to_words())?;
        b.write(
            map::BATCH,
            &[header::START, 1, Clock::Mhz160 as u32, Mode::Monitor as u32, 0, 0],
        )?;
        b.set_reg(15, thread_entry)?;
        b.set_reg(0x10, 1 << 24)?;
        b.w(DHCSR, KEY)?;
        let t = Instant::now();
        while b.r(map::BATCH)? != header::DONE {
            if t.elapsed() > LIMIT {
                let h = b.words(map::BATCH, 16)?;
                b.halt()?;
                return Err(format!("the batch isn't done: {}", hex(&h)).into());
            }
        }
        b.halt()?;
        let n = b.r(map::BATCH + 16)? as usize;
        b.words(map::OUT, n)
    };
    let first = batch(b)?;
    println!("the vector before: {}", hex(&first));
    println!(
        "  RCC_CFGR1 {:#x} (SWS 0b11, bits 3:2: PLL1, 160 MHz)",
        b.r(RCC + 0x1C)?
    );
    for (a, n) in SETUP {
        println!("  the runner's {a:08x}: {}", hex(&b.words(a, n)?));
    }
    for name in [
        "preempt",
        "fault",
        "endless",
        "line-tim6",
        "line-exti",
        "latency",
        "wraps",
        "wfi",
    ] {
        let saved: Vec<Vec<u32>> = SETUP.iter().map(|&(a, n)| b.words(a, n)).collect::<Res<_>>()?;
        let mut mpu = Vec::new();
        for n in 0..8 {
            b.w(0xE000_ED98, n)?;
            mpu.push(b.words(0xE000_ED9C, 2)?);
        }
        let extra = b.reg(0x14)?;
        b.scrub()?;
        b.fences()?;
        let o = b.case(&image(&dir.join(format!("{name}.bin")))?, &Start::default())?;
        println!("beside the runner, {name}: {}, log {}", o.end, hex(&o.log));
        b.scrub()?;
        b.w(MPU_CTRL, 0)?;
        for (n, r) in (0u32..).zip(&mpu) {
            b.w(0xE000_ED98, n)?;
            b.write(0xE000_ED9C, r)?;
        }
        b.w(0xE000_ED98, 0)?;
        for (&(a, _), v) in SETUP.iter().zip(&saved) {
            b.write(a, v)?;
        }
        b.w(MPU_CTRL, 0b011)?;
        b.set_reg(0x14, extra)?;
        // The runner takes the windows to hold its last case's pattern, zero here.
        b.write(CODE, &vec![0; 0x4000])?;
        b.write(DATA, &vec![0; ((STACK_TOP - DATA) / 4) as usize])?;
        let again = batch(b)?;
        println!(
            "  the vector after: {}",
            if again == first {
                "the same".to_owned()
            } else {
                hex(&again)
            }
        );
    }
    Ok(())
}
