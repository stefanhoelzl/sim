//! The register images over every model of the Bench and the Full board (the `#[model]` rule that a reset writes
//! a block's words in its own image, sim-periph `tests/model_image.rs`). A probe turns every RCC bus clock on,
//! writes all ones into every word of every other model's window and a list of the core's registers, then every RCC
//! word but the reset registers, forces every RCC peripheral reset, and requests a system reset through the core's
//! `AIRCR.SYSRESETREQ`, which resets the core, the RCC and the models on the system reset line. Inside the reset
//! pulse every model has been restored to its reset state: each image the instance registered at build still serves
//! the model, and holds the words of a freshly built board, but for the named words a reset keeps. One bus cycle
//! k = 250 ns at the 4 MHz reset clock.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::sync::Arc;

use sim_board_stm32u585::{Bench, Board, Full};
use sim_machine::{EngineConfig, Machine};
use sim_periph::{Instant, SimDuration};
use sim_periph_stm32::u585;
use sim_semihost::MemConsole;
use sim_types::image::ImagePage;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

const FLASH: u32 = 0x0800_0000;
const RCC: u32 = u585::RCC.base.get();
const CORE: u32 = 0xE000_0000;
const K: u64 = 250_000;
/// The RCC's reset registers: AHB1, AHB2 (two), AHB3, APB1 (two), APB2, APB3 (RM0456 r7 §11.8.24 to §11.8.31); the
/// enable registers of the same buses lie 0x28 above them (§11.8.32 to §11.8.39).
const RSTRS: [u32; 8] = [0x60, 0x64, 0x68, 0x6C, 0x74, 0x78, 0x7C, 0x80];
const ENRS: u32 = 0x28;

/// The core's registers the probe writes, with the values: `VTOR`, `SHPR3`, `DEMCR.TRCENA`, `FP_CTRL` (KEY and
/// ENABLE), and `FP_COMP0` (a breakpoint at `0x2000_0000`, which the code never reaches). Not every word of the
/// core's window: all ones there pend every exception with a `VTOR` into the void (a lockup), and set vector catches
/// that halt the core under semihosting's `C_DEBUGEN`.
const CORE_WRITES: [(u32, u32); 5] = [
    (0xED08, FLASH + 0x400),
    (0xED20, 0xC0C0_0000),
    (DEMCR, 1 << 24),
    (FP_CTRL, 0x3),
    (FP_COMP0, 0x2000_0001),
];
const DEMCR: u32 = 0xEDFC;
const FP_CTRL: u32 = 0x2000;
const FP_COMP0: u32 = 0x2008;

/// The words a system reset keeps, each written by the probe: (slot, offset, the bits kept). The core's, a Warm reset
/// (debug.md §7; DDI0553 rB.z §B1.1 p.61): `DEMCR`, whose one written bit `TRCENA` has a Cold-reset value only, and
/// `FP_COMP0`, kept whole, and `FP_CTRL.ENABLE` (Cold reset 0, DDI0553 rB.z §D1.2.109 p.1655). The written `KEY`
/// bit is write-only and reads 0 (§D1.2.109 p.1655): it holds no state, so the reset gives it the fresh word's 0.
/// `DHCSR` keeps no word of its own: its write method keeps the debug state in the core, its read method makes the
/// value from it, so its stored word stays the reset value 0 on a fresh board and after the reset. The PWR's
/// `CR3.FSTEN` (bit 2), while the reset clears `REGSEL` (PWR-013-cr3-reset-fsten), and the PWR's backup domain words
/// `BDCR1` (BREN, MONEN) and `BDCR2` (VBE, VBRS), kept whole ("System reset: not affected", RM0456 r7 §10.10.9
/// p.456, §10.10.10 p.457; PWR-035-system-reset-keeps). The RCC's `CR.HSEBYP` (bit 18) and `CR.HSEEXT` (bit 20): a
/// power-on reset clears them, a system reset leaves them (RM0456 r7 §11.8.1 p.512; RCC-010-system-reset); the
/// probe's all-ones write takes both, because `HSEON` is 0 before it (§11.8.1 p.513). On the Full board, whose PWR
/// drives the RCC's `dbp`, also the RCC's `BDCR` (RCC-010-system-reset), which the probe writes at [`T_BDCR`]
/// (`LSEON`), once the PWR's `DBPR.DBP` lets it; the Bench leaves `dbp` unwired, so its `BDCR` takes no write. On
/// the Full board also the DBGMCU stub's read-write and write-only words (`CR`, the six freeze registers, and
/// `DBG_AUTH_HOST`), kept whole: the DBGMCU registers are not reset by a system reset, only by a power-on reset
/// (RM0456 r7 §75.12.4 p.3616), so the DBGMCU is off the
/// reset line ([`FULL_KEPT`]). Every other model with a registered image, the EXTI stub among them (RM0456 r7
/// §11.3.2 p.484), is on the reset line, so no other word is kept.
const KEPT: [Kept; 7] = [
    ("core.cpu", DEMCR, u32::MAX),
    ("core.cpu", FP_CTRL, 1),
    ("core.cpu", FP_COMP0, u32::MAX),
    ("pwr", 0x08, 1 << 2),
    ("pwr", 0x20, u32::MAX),
    ("pwr", 0x24, u32::MAX),
    ("rcc", 0x00, 1 << 20 | 1 << 18),
];
const BDCR: u32 = 0xF0;
/// The words the Full board keeps besides [`KEPT`]: the RCC's `BDCR`, and the DBGMCU's `CR`, `APB1LFZR`,
/// `APB1HFZR`, `APB2FZR`, `APB3FZR`, `AHB1FZR`, `AHB3FZR` and `DBG_AUTH_HOST` (RM0456 r7 §75.12.4 pp.3616, 3622).
const FULL_KEPT: [Kept; 9] = [
    ("rcc", BDCR, u32::MAX),
    ("dbgmcu", 0x04, u32::MAX),
    ("dbgmcu", 0x08, u32::MAX),
    ("dbgmcu", 0x0C, u32::MAX),
    ("dbgmcu", 0x10, u32::MAX),
    ("dbgmcu", 0x14, u32::MAX),
    ("dbgmcu", 0x20, u32::MAX),
    ("dbgmcu", 0x28, u32::MAX),
    ("dbgmcu", 0x100, u32::MAX),
];

/// A word a reset keeps: its slot's name, its offset in the slot's window, and the bits kept.
type Kept = (&'static str, u32, u32);

/// The words of every registered image, by slot name.
type Words = (String, Vec<u32>);

const T_EN: u64 = 4 * K;
const T_WRITE: u64 = 8 * K;
const T_BDCR: u64 = 10 * K;
const T_BEFORE: u64 = 12 * K;
const T_FORCE: u64 = 16 * K;
const T_SYSRESETREQ: u64 = 20 * K;
/// Inside the system reset pulse (20 µs from the request).
const T_HELD: u64 = 40 * K;

/// The probe: writes at exact instants, in their order within an instant.
struct Script(Vec<(u64, u32, u32)>);

impl Script {
    fn wake_after(&self, t: &mut dyn DebugAccess) {
        let now = t.now().as_ps();
        if let Some(&(at, _, _)) = self.0.iter().find(|(at, _, _)| *at > now) {
            t.wake_at(Instant::from_ps(at));
        }
    }
}

impl Probe for Script {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => self.wake_after(t),
            DebugEvent::Wake => {
                let now = t.now().as_ps();
                for &(_, addr, value) in self.0.iter().filter(|(at, _, _)| *at == now) {
                    // A word without a register answers with a bus error, as on silicon; the others are written.
                    let _ = t.write(Addr::new(addr), &value.to_le_bytes());
                }
                self.wake_after(t);
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

/// A model with a registered image: its slot's name and its first window, `(base, size)`.
type Window = (String, u32, u32);

/// The models of `m` with a registered image, but the core and the RCC, by their first window.
fn windows(m: &Machine) -> Vec<Window> {
    let imaged: Vec<String> = (m.registered_images().into_iter())
        .filter(|(name, images)| !images.is_empty() && !matches!(*name, "core.cpu" | "rcc"))
        .map(|(name, _)| name.to_owned())
        .collect();
    (m.parts())
        .filter(|part| imaged.iter().any(|name| name == part.name))
        .map(|part| {
            let w = part.windows().next().unwrap();
            (part.name.to_owned(), w.base, w.size)
        })
        .collect()
}

/// Every word of `base..base + size` at `at`, all ones; `but` skips the offsets it holds.
fn every_word(
    at: u64,
    (base, size): (u32, u32),
    but: &[u32],
) -> impl Iterator<Item = (u64, u32, u32)> + '_ {
    (0..size / 4)
        .map(|w| 4 * w)
        .filter(|offset| !but.contains(offset))
        .map(move |offset| (at, base + offset, u32::MAX))
}

/// Every RCC bus clock on, every word of every model in `windows` and of the RCC written (but `BDCR`, whose
/// all-ones value holds `BDRST`, written `LSEON` at [`T_BDCR`], and the reset registers, last, at [`T_FORCE`]), the
/// core's [`CORE_WRITES`], and the system reset request.
fn script(windows: &[Window]) -> Script {
    let mut ops: Vec<_> = RSTRS
        .iter()
        .map(|&r| (T_EN, RCC + r + ENRS, u32::MAX))
        .collect();
    for (_, base, size) in windows {
        ops.extend(every_word(T_WRITE, (*base, *size), &[]));
    }
    ops.extend(
        CORE_WRITES
            .iter()
            .map(|&(offset, value)| (T_WRITE, CORE + offset, value)),
    );
    let rcc = u585::RCC.size;
    let not_now: Vec<u32> = RSTRS.iter().copied().chain([BDCR]).collect();
    ops.extend(every_word(T_WRITE, (RCC, rcc), &not_now));
    ops.push((T_BDCR, RCC + BDCR, 1));
    ops.extend(RSTRS.iter().map(|&r| (T_FORCE, RCC + r, u32::MAX)));
    ops.push((T_SYSRESETREQ, 0xE000_ED0C, 0x05FA_0004));
    Script(ops)
}

/// A board made by `make` with `probe`, its flash holding the vectors and a branch to itself.
fn board(make: Make, probe: Script) -> Board<MemConsole> {
    let mut board = make(probe);
    let mut image: Vec<u8> = [0x2001_0000, FLASH + 0x11, FLASH + 0x11, FLASH + 0x11]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    image.extend(0xE7FE_u16.to_le_bytes());
    assert!(board.machine().write_memory(FLASH, &image));
    board
}

/// A board description with a probe.
type Make = fn(Script) -> Board<MemConsole>;

fn bench(probe: Script) -> Board<MemConsole> {
    Board::with_probe(
        Bench::new(),
        MemConsole::new(),
        EngineConfig::default(),
        probe,
    )
    .0
}

fn full(probe: Script) -> Board<MemConsole> {
    Board::with_probe(
        Full::new(),
        MemConsole::new(),
        EngineConfig::default(),
        probe,
    )
    .0
}

fn run_to(m: &mut Machine, at_ps: u64) {
    let d = SimDuration::from_ps(at_ps - m.now().as_ps());
    assert_eq!(m.run_for(d).unwrap(), sim_machine::Exit::TimeReached);
}

/// The registered images by slot name, as allocations (cloned handles).
fn allocations(m: &Machine) -> Vec<(String, Vec<Arc<[ImagePage]>>)> {
    let images = m.registered_images().into_iter();
    images
        .map(|(name, images)| (name.to_owned(), images.to_vec()))
        .collect()
}

/// Every word of every registered image, by slot name.
fn words(m: &Machine) -> Vec<(String, Vec<u32>)> {
    let image_words = |images: &[Arc<[ImagePage]>]| -> Vec<u32> {
        let pages = images.iter().flat_map(|pages| pages.iter());
        pages
            .flat_map(|page| (0..1024).map(|w| page.word(w)))
            .collect()
    };
    let images = m.registered_images().into_iter();
    images
        .map(|(name, images)| (name.to_owned(), image_words(images)))
        .collect()
}

/// Every slot still holds the images it registered at build (`built`).
fn same_allocations(m: &Machine, built: &[(String, Vec<Arc<[ImagePage]>>)]) {
    let held = allocations(m);
    assert_eq!(held.len(), built.len());
    for ((name, now), (_, then)) in held.iter().zip(built) {
        let same = now
            .iter()
            .zip(then)
            .all(|(now, then)| Arc::ptr_eq(now, then));
        assert!(
            same && now.len() == then.len(),
            "{name}: the image registered at build"
        );
    }
}

/// The first word where `held` and `fresh` differ: (word, held, fresh).
fn first_difference(held: &[u32], fresh: &[u32]) -> Option<(usize, u32, u32)> {
    let first = held.iter().zip(fresh).position(|(h, f)| h != f);
    first.map(|w| (w, held[w], fresh[w]))
}

/// The words of slot `name` in `words`.
fn slot_words<'w>(words: &'w mut [(String, Vec<u32>)], name: &str) -> &'w mut Vec<u32> {
    &mut words.iter_mut().find(|(n, _)| n == name).unwrap().1
}

/// Checks the words a reset keeps ([`KEPT`]: `held` after the reset holds the kept bits of `written` before it), and
/// sets each in `held` to its `fresh` value.
fn named_words(held: &mut [Words], (written, fresh): (&[Words], &[Words]), kept: &[Kept]) {
    let (mut written, mut fresh) = (written.to_vec(), fresh.to_vec());
    for &(name, offset, bits) in KEPT.iter().chain(kept) {
        let w = offset as usize / 4;
        let (before, new) = (
            slot_words(&mut written, name)[w],
            slot_words(&mut fresh, name)[w],
        );
        assert_ne!(
            before & bits,
            new & bits,
            "{name}: the probe wrote the word at {offset:#x}"
        );
        let kept = before & bits | new & !bits;
        let after = &mut slot_words(held, name)[w];
        assert_eq!(
            *after, kept,
            "{name}: the reset keeps the word at {offset:#x}"
        );
        *after = new;
    }
}

fn check(desc: Make, kept: &[Kept]) {
    let fresh = words(board(desc, Script(Vec::new())).machine());
    let mut a = board(
        desc,
        script(&windows(board(desc, Script(Vec::new())).machine())),
    );
    let built = allocations(a.machine());
    let blocks = built.iter().filter(|(_, images)| images.len() == 1).count();
    assert!(blocks > 5, "{blocks} models with a register block");
    let single = built.iter().all(|(_, images)| images.len() <= 1);
    assert!(single, "at most one block per model");
    run_to(a.machine(), T_BEFORE);
    let written = words(a.machine());
    for ((name, written), (_, fresh)) in written.iter().zip(&fresh) {
        let changed = written.is_empty() || first_difference(written, fresh).is_some();
        assert!(
            changed,
            "{name}: the probe's writes reach its registered image"
        );
    }
    run_to(a.machine(), T_HELD);
    same_allocations(a.machine(), &built);
    let mut held = words(a.machine());
    assert_eq!(held.len(), fresh.len());
    named_words(&mut held, (&written, &fresh), kept);
    for ((name, held), (_, fresh)) in held.iter().zip(&fresh) {
        assert_eq!(
            first_difference(held, fresh),
            None,
            "{name}: every image holds a fresh model's words (word, held, fresh)"
        );
    }
}

#[test]
fn a_reset_keeps_every_registered_image_of_the_bench_with_the_models_words() {
    check(bench, &[]);
}

#[test]
fn a_reset_keeps_every_registered_image_of_the_full_board_with_the_models_words() {
    check(full, &FULL_KEPT);
}
