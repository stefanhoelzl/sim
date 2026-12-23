//! The spike of the board's programs (README.md): the debugger alone loads a program into the code window, sets the start
//! state, runs it with halting debug, and collects the outcome at its BKPT. No code of a runner takes part, but in the
//! check that `vectors-runner` goes on beside such a case (`runner`).

use probe_rs::probe::list::Lister;
use probe_rs::{MemoryInterface, Permissions, Session};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod questions;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const DHCSR: u32 = 0xE000_EDF0;
const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;
const DEMCR: u32 = 0xE000_EDFC;
const AIRCR: u32 = 0xE000_ED0C;
const VTOR: u32 = 0xE000_ED08;
const ICSR: u32 = 0xE000_ED04;
const SHPR1: u32 = 0xE000_ED18;
const SHCSR: u32 = 0xE000_ED24;
const CFSR: u32 = 0xE000_ED28;
const DFSR: u32 = 0xE000_ED30;
const MPU_CTRL: u32 = 0xE000_ED94;
const SYST: u32 = 0xE000_E010;
const NVIC: u32 = 0xE000_E100;
const RCC: u32 = 0x4602_0C00;
const TIM6: u32 = 0x4000_1000;
const EXTI: u32 = 0x4602_2000;

const KEY: u32 = 0xA05F << 16;
const EN: u32 = 1;
const HALT: u32 = 2;
const STEP: u32 = 4;
const MASKINTS: u32 = 8;
const S_HALT: u32 = 1 << 17;
const S_SLEEP: u32 = 1 << 18;
const S_LOCKUP: u32 = 1 << 19;
const S_RESET: u32 = 1 << 25;

const CODE: u32 = 0x2000_0000;
const DATA: u32 = 0x2001_8000;
const STACK_TOP: u32 = 0x2001_D000;
/// A program's end or a stuck one.
const LIMIT: Duration = Duration::from_millis(300);

struct Board {
    session: Session,
}

/// The start state: R0 to R12, CONTROL, PRIMASK, and words to write after the setup.
#[derive(Clone, Default)]
struct Start {
    regs: [u32; 13],
    control: u32,
    primask: u32,
    pokes: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Outcome {
    /// `bkpt n`, `lockup`, `sleep`, or `stuck`.
    end: String,
    pc: u32,
    ipsr: u32,
    /// R0 to R12, SP, LR, MSP, PSP, CONTROL and the masks.
    regs: Vec<u32>,
    log: Vec<u32>,
    scs: BTreeMap<String, u32>,
    /// The nonzero bytes of the data and stack windows past the log.
    changed: usize,
}

impl Board {
    fn open() -> Res<Self> {
        let info = Lister::new()
            .list_all()
            .into_iter()
            .find(|p| p.vendor_id == 0x0483 && p.product_id == 0x374E)
            .ok_or("no STLINK-V3E")?;
        let mut probe = info.open()?;
        probe.set_speed(24_000)?;
        let session = probe.attach("STM32U575ZITxQ", Permissions::default())?;
        let mut b = Self { session };
        // The oracle's guard: TZEN 0 and RDP level 0, read before any write.
        let optr = b.r(0x4002_2040)?;
        if optr >> 31 != 0 || optr & 0xFF != 0xAA {
            return Err(format!("refused: FLASH_OPTR {optr:#010x}").into());
        }
        Ok(b)
    }

    fn r(&mut self, a: u32) -> Res<u32> {
        Ok(self.session.core(0)?.read_word_32(u64::from(a))?)
    }

    fn words(&mut self, a: u32, n: usize) -> Res<Vec<u32>> {
        let mut w = vec![0; n];
        self.session.core(0)?.read_32(u64::from(a), &mut w)?;
        Ok(w)
    }

    fn w(&mut self, a: u32, v: u32) -> Res<()> {
        self.write(a, &[v])
    }

    fn write(&mut self, a: u32, v: &[u32]) -> Res<()> {
        let mut c = self.session.core(0)?;
        c.write_32(u64::from(a), v)?;
        Ok(c.flush()?)
    }

    fn reg(&mut self, sel: u32) -> Res<u32> {
        self.w(DCRSR, sel)?;
        let s = self.words(DHCSR, 3)?;
        if s[0] & (1 << 16) == 0 {
            return Err(format!("register {sel:#x}: no S_REGRDY, DHCSR {:#010x}", s[0]).into());
        }
        Ok(s[2])
    }

    fn set_reg(&mut self, sel: u32, v: u32) -> Res<()> {
        self.w(DCRDR, v)?;
        self.w(DCRSR, 1 << 16 | sel)
    }

    fn halt(&mut self) -> Res<()> {
        self.w(DHCSR, KEY | EN | HALT)?;
        let t = Instant::now();
        while self.r(DHCSR)? & S_HALT == 0 {
            if t.elapsed() > LIMIT {
                return Err("the core doesn't halt".into());
            }
        }
        Ok(())
    }

    fn reset_halt(&mut self) -> Res<()> {
        self.w(DHCSR, KEY | EN | HALT)?;
        self.w(DEMCR, 1)?;
        let _ = self.w(AIRCR, 0x05FA_0004);
        let t = Instant::now();
        let mut seen = false;
        loop {
            let d = self.r(DHCSR).unwrap_or(0);
            seen |= d & S_RESET != 0;
            if seen && d & S_RESET == 0 && d & S_HALT != 0 {
                break;
            }
            if t.elapsed() > LIMIT {
                return Err("no halt after the reset".into());
            }
        }
        self.w(DEMCR, 1 << 24)
    }

    /// The oracle's release: a reset of the halted core, halting debug off, the flash image running.
    fn release(&mut self) -> Res<()> {
        self.halt()?;
        self.w(DEMCR, 0)?;
        let _ = self.w(AIRCR, 0x05FA_0004);
        std::thread::sleep(Duration::from_millis(20));
        self.w(DHCSR, KEY)?;
        std::thread::sleep(Duration::from_millis(20));
        let d = self.r(DHCSR)?;
        if d & (S_HALT | S_LOCKUP) != 0 {
            return Err(format!("the core didn't run after the release: {d:#010x}").into());
        }
        Ok(())
    }

    /// Sets back what a program can leave, without a reset: the active state and IPSR by VECTCLRACTIVE, SysTick, the two
    /// peripherals, the NVIC, the pending bits, SCR, the SHPRs, SHCSR, and the fault status.
    fn scrub(&mut self) -> Res<()> {
        self.w(AIRCR, 0x05FA_0002)?;
        self.write(SYST, &[0, 0, 0])?;
        let clocks = self.r(RCC + 0x9C)?;
        self.w(RCC + 0x9C, clocks | 1 << 4)?;
        self.w(TIM6 + 0xC, 0)?;
        self.w(TIM6 + 0x10, 0)?;
        self.w(EXTI + 0x80, 0)?;
        self.w(EXTI + 0xC, 1)?;
        self.write(NVIC + 0x80, &[u32::MAX; 5])?;
        self.write(NVIC + 0x180, &[u32::MAX; 5])?;
        self.write(NVIC + 0x300, &[0; 36])?;
        self.w(ICSR, 1 << 27 | 1 << 25)?;
        self.w(0xE000_ED10, 0)?;
        self.write(SHPR1, &[0; 3])?;
        self.w(SHCSR, 0)?;
        let f = self.words(CFSR, 2)?;
        self.write(CFSR, &f)?;
        self.w(DFSR, 0x1F)
    }

    /// The fences: the code window read-only, the data and stack windows, and the two peripherals; no background region, on
    /// in every handler (HFNMIENA). The System Control Space needs none.
    fn fences(&mut self) -> Res<()> {
        self.w(MPU_CTRL, 0)?;
        self.write(0xE000_EDC0, &[0x00FF, 0])?; // Attr0 normal, Attr1 device
        let mut regions = vec![
            (CODE | 0b11 << 1, (CODE + 0xFFFF) & !31 | 1),
            (DATA | 0b01 << 1, (STACK_TOP - 1) & !31 | 1),
            (TIM6 | 0b011, (TIM6 + 0x3FF) & !31 | 1 << 1 | 1),
            (EXTI | 0b011, (EXTI + 0x3FF) & !31 | 1 << 1 | 1),
        ];
        regions.resize(8, (0, 0));
        for (n, (rb, rl)) in (0u32..).zip(regions) {
            self.w(0xE000_ED98, n)?;
            self.write(0xE000_ED9C, &[rb, rl])?;
        }
        self.w(MPU_CTRL, 0b011)
    }

    /// Loads `image`, clears the windows, and sets the start state, the core halted.
    fn load(&mut self, image: &[u32], s: &Start) -> Res<()> {
        self.write(CODE, image)?;
        self.write(DATA, &vec![0; ((STACK_TOP - DATA) / 4) as usize])?;
        self.w(VTOR, CODE)?;
        for &(a, v) in &s.pokes {
            self.w(a, v)?;
        }
        for (n, v) in (0u32..).zip(s.regs) {
            self.set_reg(n, v)?;
        }
        self.set_reg(10, DATA)?;
        self.set_reg(11, 0xE000_E000)?;
        self.set_reg(14, 0xFFFF_FFFF)?;
        self.set_reg(0x10, 1 << 24)?;
        self.set_reg(0x11, image[0])?;
        self.set_reg(0x12, image[0] - 0x1000)?;
        self.set_reg(0x1E, 0)?;
        self.set_reg(0x1F, 0)?;
        self.set_reg(0x14, s.control << 24 | s.primask)?;
        self.set_reg(15, image[1] & !1)
    }

    /// Runs from the halted state to a halt, a lockup, a sleep that lasts, or the limit; the core halted after it.
    fn go(&mut self) -> Res<String> {
        // Two writes: C_MASKINTS may not change in the write that clears C_HALT.
        self.w(DHCSR, KEY | EN | HALT)?;
        self.w(DHCSR, KEY | EN)?;
        let t = Instant::now();
        loop {
            let d = self.r(DHCSR)?;
            if d & S_HALT != 0 {
                let pc = self.reg(15)?;
                let h = self.r(pc & !3)?;
                let h = if pc & 2 == 0 { h } else { h >> 16 };
                return Ok(format!("bkpt {:#x}", h & 0xFF));
            }
            if d & S_LOCKUP != 0 {
                self.halt()?;
                return Ok("lockup".into());
            }
            if t.elapsed() > LIMIT {
                self.halt()?;
                return Ok(if d & S_SLEEP != 0 { "sleep" } else { "stuck" }.into());
            }
        }
    }

    fn collect(&mut self, end: String) -> Res<Outcome> {
        let pc = self.reg(15)?;
        let ipsr = self.reg(0x10)? & 0x1FF;
        let mut regs = Vec::new();
        for sel in (0..15).chain([0x11, 0x12, 0x14]) {
            regs.push(self.reg(sel)?);
        }
        let top = regs[10].clamp(DATA, STACK_TOP);
        let mem = self.words(DATA, ((STACK_TOP - DATA) / 4) as usize)?;
        let n = ((top - DATA) / 4) as usize;
        let mut scs = BTreeMap::new();
        for (name, a, n) in [
            ("ISER", NVIC, 5),
            ("ISPR", NVIC + 0x100, 5),
            ("IABR", NVIC + 0x200, 5),
            ("IPR", NVIC + 0x300, 36),
            ("ICSR", ICSR, 1),
            ("SHPR", SHPR1, 3),
            ("SHCSR", SHCSR, 1),
            ("CFSR", CFSR, 1),
            ("HFSR", CFSR + 4, 1),
            ("DFSR", DFSR, 1),
            ("SYST_CSR", SYST, 1),
            ("SYST_RVR", SYST + 4, 1),
        ] {
            for (k, v) in self.words(a, n)?.into_iter().enumerate() {
                if v != 0 {
                    scs.insert(if n > 1 { format!("{name}{k}") } else { name.into() }, v);
                }
            }
        }
        Ok(Outcome {
            end,
            pc,
            ipsr,
            regs,
            changed: mem[n..]
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .filter(|b| *b != 0)
                .count(),
            log: mem[..n].to_vec(),
            scs,
        })
    }

    fn case(&mut self, image: &[u32], s: &Start) -> Res<Outcome> {
        self.load(image, s)?;
        let end = self.go()?;
        self.collect(end)
    }

    /// The board as a session of cases needs it: a reset, the clock of TIM6, the fences.
    fn setup(&mut self) -> Res<()> {
        self.reset_halt()?;
        self.scrub()?;
        self.fences()
    }
}

fn hex(v: &[u32]) -> String {
    v.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(" ")
}

fn print(name: &str, o: &Outcome) {
    println!(
        "{name}: {} at {:#x}, IPSR {}, {} bytes past the log",
        o.end, o.pc, o.ipsr, o.changed
    );
    println!("    log   {}", hex(&o.log));
    println!("    regs  {}", hex(&o.regs));
    let scs: Vec<String> = o.scs.iter().map(|(k, v)| format!("{k}={v:x}")).collect();
    println!("    scs   {}", scs.join(" "));
}

fn image(p: &Path) -> Res<Vec<u32>> {
    let mut b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    b.resize(b.len().next_multiple_of(4), 0);
    Ok(b.chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect())
}

/// Each program `repeat` times: its outcome, and how many of the others differ; every other run starts from a reset, the
/// rest from a scrub alone.
fn programs(b: &mut Board, dir: &Path, names: &[String], repeat: usize) -> Res<()> {
    let mut all: Vec<String> = names.to_vec();
    if all.is_empty() {
        all = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".bin").map(str::to_owned))
            .filter(|n| n != "access")
            .collect();
        all.sort();
    }
    for name in all {
        let im = image(&dir.join(format!("{name}.bin")))?;
        let mut first: Option<Outcome> = None;
        let mut differ = Vec::new();
        for n in 0..repeat {
            if n % 2 == 0 {
                b.setup()?;
            } else {
                b.scrub()?;
            }
            let o = b.case(&im, &Start::default())?;
            match &first {
                None => {
                    print(&name, &o);
                    first = Some(o);
                }
                Some(f) if *f != o => differ.push((n, o)),
                Some(_) => {}
            }
        }
        println!("    {repeat} runs, {} differ from the first", differ.len());
        if let Some((n, o)) = differ.first() {
            print(&format!("    run {n} of {name}"), o);
        }
    }
    Ok(())
}

fn main() -> Res<()> {
    let mut a = std::env::args().skip(1);
    let cmd = a
        .next()
        .ok_or("usage: board-programs programs|mixed|start|systick|options|access|cost|runner DIR [ARGS]")?;
    let dir = PathBuf::from(a.next().ok_or("the directory of the programs' images")?);
    let rest: Vec<String> = a.collect();
    let mut b = Board::open()?;
    let r = match cmd.as_str() {
        "programs" => {
            let n = rest.first().and_then(|n| n.parse().ok()).unwrap_or(2);
            programs(&mut b, &dir, rest.get(1..).unwrap_or_default(), n)
        }
        "systick" => questions::systick(&mut b),
        "options" => questions::options(&mut b),
        "mixed" => questions::mixed(&mut b, &dir, &rest),
        "start" => questions::start(&mut b, &dir),
        "access" => questions::access(&mut b, &dir),
        "cost" => questions::cost(&mut b, &dir),
        "runner" => {
            let entry = |n: usize| -> Res<u32> {
                let hex = rest.get(n).ok_or("the runner's reset_entry and thread_entry")?;
                Ok(u32::from_str_radix(hex, 16)? & !1)
            };
            entry(0)
                .and_then(|r| Ok((r, entry(1)?)))
                .and_then(|e| questions::runner(&mut b, &dir, e))
        }
        c => Err(format!("unknown command {c}").into()),
    };
    // Whatever the experiment gave, the board is released.
    let release = b.release();
    println!("released: {release:?}");
    r.and(release)
}
