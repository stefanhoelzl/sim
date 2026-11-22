//! The load kinds of the register image (mmio.md "Register image"): the place of an aligned word load to a
//! storage register, without cycles and reading no attribute, lets the image serve the word's later loads without
//! the machine, until a cell its walk read changes (a front's cell, the Watch); a register the layout forbids, a
//! walk that read an attribute, a front that rewrites the address, the core's window, and the kinds turned off set
//! none. Each change of a kind byte counts one `kind_flips`.

use sim_machine::{EngineConfig, ImageKind, Interest, Machine, Memory, Recorder, Tap};
use sim_periph::SimDuration;
use sim_profile::Counter;

use crate::counts::{FLASH, mov32};
use crate::desc::TestBoard;
use crate::models::privileged::Privileged;
use crate::models::toggle::Toggle;
use pair::Pair;
use plain::Plain;
use swap::Swap;

pub(crate) const SRAM: u32 = 0x2000_0000;
/// The [`Plain`] models' windows.
const PLAIN: u32 = 0x4000_1000;
const OTHER: u32 = 0x4000_1400;
/// The window of a [`Toggled`](toggled::Toggled) word behind a [`Toggle`], and the store that toggles it.
const TOGGLED: u32 = 0x4000_0000;
const TOGGLE: u32 = TOGGLED + crate::models::TOGGLE_AT;
/// The window of a [`Plain`] model behind a [`Privileged`] front.
const GUARDED: u32 = 0x4000_2000;
/// The window of a [`Pair`] model behind a [`Swap`] front.
const SWAPPED: u32 = 0x4000_2800;
/// `SCB_CPUID` in the core's window.
const CPUID: u32 = 0xE000_ED00;

/// The registers of [`Plain`]: `DATA` (0x0) a storage word, `ACTED` (0x4) a register with a read method, `SET`
/// (0x8) a register whose write method stores the written value plus one into `DATA`.
macro_rules! words_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
            ACTED @ 0x4 reset 0x0 { V @ 0:32 rw; }
            SET @ 0x8 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A model with a storage word, a read method (`ACTED`, which counts its reads), and a write method (`SET`).
#[sim_regs_macro::model(regs = words_regs)]
pub mod plain {
    use sim_periph::{FieldWrite, State};

    /// The model's description.
    pub struct Plain {}

    struct Model {
        reads: State<u32>,
    }

    impl Model {
        /// A read action: counts the reads, and reads their count.
        #[read(ACTED.V)]
        fn acted(&mut self) -> u32 {
            *self.reads += 1;
            *self.reads
        }

        #[write(SET.V)]
        fn set(&mut self, req: FieldWrite<PlainSet, u32>) {
            *self.data.v = req.written() + 1;
        }
    }

    impl Model {
        /// The reads of `ACTED` so far.
        pub(crate) fn reads(&self) -> u32 {
            *self.reads
        }
    }
}

/// A storage word (`REG`).
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod toggled {
    /// The model's description.
    pub struct Toggled {}

    struct Model;
}

/// The registers of [`Pair`]: `FIRST` (0x0) and `SECOND` (0x4), two storage words.
macro_rules! pair_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            FIRST @ 0x0 reset 0x0 { V @ 0:32 rw; }
            SECOND @ 0x4 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Two storage words.
#[sim_regs_macro::model(regs = pair_regs)]
pub mod pair {
    /// The model's description.
    pub struct Pair {}

    struct Model {}

    impl Model {
        /// `FIRST` and `SECOND`.
        pub(crate) fn words(&self) -> [u32; 2] {
            [*self.first.v, *self.second.v]
        }
    }
}

/// A front that swaps the first two words of the window at [`SWAPPED`], as pure middleware: its forward reads only
/// the address and holds for good, so a walk through it reads no attribute.
#[sim_regs_macro::model]
pub mod swap {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The front's description.
    pub struct Swap {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            if req.addr() & 0x3FF < 8 {
                Route::forward(req.with_addr(req.addr() ^ 4))
            } else {
                Route::pass()
            }
        }
    }
}

/// Thumb code, assembled by hand.
#[derive(Default)]
pub(crate) struct Asm(Vec<u16>);

impl Asm {
    pub(crate) fn mov32(&mut self, rd: u16, value: u32) -> &mut Self {
        self.0.extend(mov32(rd, value));
        self
    }

    /// `movs rd, #imm`.
    pub(crate) fn movs(&mut self, rd: u16, imm: u16) -> &mut Self {
        self.0.push(0x2000 | rd << 8 | imm);
        self
    }

    /// `ldr rt, [rn, #offset]`.
    pub(crate) fn ldr(&mut self, rt: u16, rn: u16, offset: u16) -> &mut Self {
        self.0.push(0x6800 | (offset / 4) << 6 | rn << 3 | rt);
        self
    }

    /// `str rt, [rn, #offset]`.
    pub(crate) fn str(&mut self, rt: u16, rn: u16, offset: u16) -> &mut Self {
        self.0.push(0x6000 | (offset / 4) << 6 | rn << 3 | rt);
        self
    }

    /// `ldrh rt, [rn, #offset]`.
    pub(crate) fn ldrh(&mut self, rt: u16, rn: u16, offset: u16) -> &mut Self {
        self.0.push(0x8800 | (offset / 2) << 6 | rn << 3 | rt);
        self
    }

    /// `adds rd, rn, rm`.
    pub(crate) fn add(&mut self, rd: u16, rn: u16, rm: u16) -> &mut Self {
        self.0.push(0x1800 | rm << 6 | rn << 3 | rd);
        self
    }

    /// `adds rd, #1`.
    pub(crate) fn inc(&mut self, rd: u16) -> &mut Self {
        self.0.push(0x3001 | rd << 8);
        self
    }

    /// `subs rd, #1`.
    pub(crate) fn dec(&mut self, rd: u16) -> &mut Self {
        self.0.push(0x3801 | rd << 8);
        self
    }

    /// Where the next instruction goes, for [`Asm::bne`].
    pub(crate) fn here(&self) -> usize {
        self.0.len()
    }

    /// `bne` to the instruction at `to`.
    pub(crate) fn bne(&mut self, to: usize) -> &mut Self {
        let back = i32::try_from(to).unwrap() - i32::try_from(self.0.len() + 2).unwrap();
        self.0.push(0xD100 | u16::try_from(back & 0xFF).unwrap());
        self
    }

    /// `msr CONTROL, r1` with `r1 = 1` and an `isb`: thread mode turns unprivileged.
    pub(crate) fn unprivileged(&mut self) -> &mut Self {
        self.movs(1, 1);
        self.0.extend([0xF381, 0x8814, 0xF3BF, 0x8F6F]);
        self
    }

    /// `b .+2`: the next instruction starts a block.
    pub(crate) fn split(&mut self) -> &mut Self {
        self.0.push(0xE7FF);
        self
    }

    /// The image at [`FLASH`]: the vectors (the stack in SRAM, the reset at the code, a hard fault to the end),
    /// the code, and a `wfi` loop at its end.
    pub(crate) fn image(&self) -> Vec<u8> {
        let mut code = self.0.clone();
        let end = FLASH + 0x40 + 2 * u32::try_from(code.len()).unwrap();
        code.extend([0xBF30, 0xE7FD]); // wfi; b wfi
        let vectors = [SRAM + 0x1000, FLASH + 0x41, 0, end + 1];
        let mut image: Vec<u8> = vectors.iter().flat_map(|w| w.to_le_bytes()).collect();
        image.resize(0x40, 0);
        image.extend(code.iter().flat_map(|h| h.to_le_bytes()));
        image
    }
}

/// The test machine in `mode`, counting, with `extra` declaring its parts, and `code` in flash.
fn machine(mode: EngineConfig, extra: impl FnOnce(&mut TestBoard), code: &Asm) -> Machine {
    let (mut d, _) = TestBoard::clocked(100_000_000);
    d.jit(mode);
    d.profiler(Recorder::counting());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x2000, Memory::ram);
    extra(&mut d);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &code.image()));
    m
}

/// A [`Plain`] model at [`PLAIN`].
fn plain(d: &mut TestBoard) {
    d.mapped("plain", Plain::default(), PLAIN, 0x400);
}

/// A [`Toggled`](toggled::Toggled) word at [`TOGGLED`] behind a [`Toggle`].
fn toggled_word(d: &mut TestBoard) {
    let toggle = d.part("toggle", Toggle::default());
    let toggled = ("toggled", toggled::Toggled::default());
    d.behind(toggled, TOGGLED, 0x400, toggle.middleware());
}

/// The word at `addr`.
pub(crate) fn word(m: &Machine, addr: u32) -> u32 {
    let mut bytes = [0; 4];
    assert!(m.read_memory(addr, &mut bytes));
    u32::from_le_bytes(bytes)
}

pub(crate) fn run(m: &mut Machine, ns: u64) {
    m.run_for(SimDuration::from_ns(ns).unwrap()).unwrap();
}

pub(crate) fn modes() -> [EngineConfig; 2] {
    [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    ]
}

/// A storage word behind a [`Toggle`] is direct after its first load and its first store, both kinds clear when the
/// front's cell changes (its place's walk read the cell), and each is set again by the next learn: the store of `0x55`
/// sets the store kind and the first load the load kind (two flips), the toggle clears both (two flips), the store of
/// 0 and the load after it set them again (two flips), and the store of `0x55` and the two loads after it take the
/// kinds. Each load reads what was stored.
#[test]
fn a_storage_word_behind_a_toggle_is_direct_until_the_fronts_cell_changes_and_direct_again() {
    let mut code = Asm::default();
    code.mov32(3, TOGGLE).mov32(0, TOGGLED).mov32(5, SRAM);
    code.movs(1, 0x55).str(1, 0, 0);
    code.ldr(2, 0, 0).ldr(2, 0, 0).str(2, 5, 0);
    code.str(1, 3, 0); // the toggle
    code.movs(1, 0).str(1, 0, 0);
    code.ldr(2, 0, 0).str(2, 5, 4);
    code.movs(1, 0x55).str(1, 0, 0);
    code.ldr(2, 0, 0).ldr(2, 0, 0).str(2, 5, 8);
    for mode in modes() {
        let mut m = machine(mode, toggled_word, &code);
        run(&mut m, 10_000);
        let read = [0, 4, 8].map(|k| word(&m, SRAM + k));
        assert_eq!(read, [0x55, 0, 0x55], "{mode:?}");
        assert_eq!(m.profiler().counts()[Counter::KindFlips], 6, "{mode:?}");
    }
}

/// `n` passes of `body`, counted down in `r6`.
pub(crate) fn passes(code: &mut Asm, n: u16, body: impl Fn(&mut Asm)) {
    code.movs(6, n);
    let pass = code.here();
    body(code);
    code.dec(6).bne(pass);
}

/// The counts of a run of 20 µs of `code` in `mode` on a machine with the parts `extra` declares.
fn counts(
    mode: EngineConfig,
    extra: impl FnOnce(&mut TestBoard),
    code: &Asm,
) -> sim_profile::RunCounts {
    let mut m = machine(mode, extra, code);
    run(&mut m, 20_000);
    m.profiler().counts()
}

/// Loads of a register with a read method (`ACTED`) set no kind: each reaches the model.
#[test]
fn a_register_the_layout_forbids_to_load_gets_no_kind() {
    let mut code = Asm::default();
    code.mov32(0, PLAIN);
    passes(&mut code, 5, |c| {
        c.ldr(1, 0, 4);
    });
    for mode in modes() {
        let mut m = machine(mode, plain, &code);
        run(&mut m, 20_000);
        let counts = m.profiler().counts();
        assert_eq!(
            (counts[Counter::KindFlips], counts[Counter::Mmio]),
            (0, 5),
            "{mode:?}"
        );
        let plain = m.find::<Plain>("plain").unwrap();
        assert_eq!(m.model(plain).reads(), 5, "{mode:?}");
    }
}

/// Two words of two windows (512 bytes apart and more) are both direct at once: the second's first load, which sets
/// its kind, leaves the first's.
#[test]
fn two_words_of_two_windows_are_both_direct() {
    let mut code = Asm::default();
    code.mov32(0, PLAIN).mov32(1, OTHER);
    passes(&mut code, 5, |c| {
        c.ldr(2, 0, 0).ldr(2, 1, 0);
    });
    let both = |d: &mut TestBoard| {
        plain(d);
        d.mapped("other", Plain::default(), OTHER, 0x400);
    };
    for mode in modes() {
        let counts = counts(mode, both, &code);
        assert_eq!(
            [Counter::KindFlips, Counter::Mmio].map(|c| counts[c]),
            [2, 2],
            "{mode:?}"
        );
    }
}

/// The register image off for loads: no load kind is set, and each of the firmware's loads of the storage word
/// reaches the model.
#[test]
fn with_load_kinds_off_every_load_reaches_the_model() {
    let mut code = Asm::default();
    code.mov32(0, PLAIN);
    passes(&mut code, 5, |c| {
        c.ldr(1, 0, 0);
    });
    for mode in modes() {
        let off = |d: &mut TestBoard| {
            plain(d);
            d.image_off(ImageKind::Load);
        };
        let counts = counts(mode, off, &code);
        assert_eq!(
            (counts[Counter::KindFlips], counts[Counter::Mmio]),
            (0, 5),
            "{mode:?}"
        );
        let on = counts_on(mode, &code);
        assert_eq!(
            (on.0, on.1),
            (1, 1),
            "{mode:?}: the kind serves the other four"
        );
    }
}

/// The kind flips and `mmio` of [`counts`] with load kinds on and a [`Plain`] model.
fn counts_on(mode: EngineConfig, code: &Asm) -> (u64, u64) {
    let counts = counts(mode, plain, code);
    (counts[Counter::KindFlips], counts[Counter::Mmio])
}

/// A tap added after a block baked the image path of a word load (a constant address in the JIT) sees every load
/// after it: the tap changes the Watch, which the place's walk read, so the word's kind clears and the baked kind
/// test fails.
#[test]
fn a_tap_added_after_a_block_baked_the_image_path_sees_every_access() {
    let mut code = Asm::default();
    code.mov32(5, SRAM).movs(2, 0);
    passes(&mut code, 200, |c| {
        c.mov32(0, PLAIN).ldr(1, 0, 0).inc(2).str(2, 5, 0);
    });
    let mut m = machine(EngineConfig::compile_first(), plain, &code);
    run(&mut m, 2_000);
    let before = word(&m, SRAM);
    assert!(before > 1, "the loads take the image by now");
    let counts = m.profiler().counts();
    assert_eq!(
        (counts[Counter::KindFlips], counts[Counter::Mmio]),
        (1, 1),
        "the kind set at the first load, the only call"
    );
    m.add_tap(Tap {
        range: PLAIN..PLAIN + 4,
        interest: Interest::Accesses,
        master: None,
    });
    run(&mut m, 20_000);
    let after = word(&m, SRAM);
    assert_eq!(after, 200, "every pass ran");
    let hits = m.take_tap_hits();
    assert_eq!(hits.len(), usize::try_from(after - before).unwrap());
    assert!(hits.iter().all(|h| h.request.addr() == PLAIN));
}

/// A restore clears every kind (its funnel forgets every place): the next load learns the place again and sets the
/// kind again.
#[test]
fn a_restore_clears_every_kind() {
    let mut code = Asm::default();
    code.mov32(0, PLAIN);
    passes(&mut code, 200, |c| {
        c.ldr(1, 0, 0);
    });
    for mode in modes() {
        let mut m = machine(mode, plain, &code);
        run(&mut m, 1_000);
        let counts = |m: &mut Machine| {
            let c = m.profiler().counts();
            (c[Counter::KindFlips], c[Counter::Mmio])
        };
        let set = counts(&mut m);
        assert_eq!(set.0, 1, "{mode:?}");
        let snapshot = m.snapshot().unwrap();
        m.restore(&snapshot).unwrap();
        assert_eq!(counts(&mut m), (2, set.1), "{mode:?}: cleared");
        run(&mut m, 20_000);
        assert_eq!(counts(&mut m), (3, set.1 + 1), "{mode:?}: learned again");
    }
}

/// A load of a direct storage word after a write method stored into it, in the same run, reads the stored value.
#[test]
fn a_storage_read_after_a_write_method_stored_into_it_sees_the_write() {
    let mut code = Asm::default();
    code.mov32(0, PLAIN).mov32(5, SRAM);
    code.movs(1, 7).str(1, 0, 8);
    code.ldr(2, 0, 0).ldr(2, 0, 0).str(2, 5, 0);
    code.movs(1, 9).str(1, 0, 8);
    code.ldr(2, 0, 0).str(2, 5, 4);
    code.split().ldr(2, 0, 0).str(2, 5, 8);
    for mode in modes() {
        let mut m = machine(mode, plain, &code);
        run(&mut m, 10_000);
        let read = [0, 4, 8].map(|k| word(&m, SRAM + k));
        assert_eq!(read, [8, 10, 10], "{mode:?}");
        assert_eq!(m.profiler().counts()[Counter::KindFlips], 1, "{mode:?}");
    }
}

/// A [`Plain`] model behind a [`Privileged`] front at [`GUARDED`].
fn guarded(d: &mut TestBoard) {
    let front = d.part("front", Privileged::default());
    d.behind(
        ("guarded", Plain::default()),
        GUARDED,
        0x400,
        front.middleware(),
    );
}

/// A route whose walk read an attribute sets no kind, whatever the word allows: privileged loads of a storage word
/// behind a front that reads the privilege set none, so an unprivileged load afterwards still faults, at a constant
/// and at a run-time address, in both tiers. Without the rule the kind would serve the unprivileged load.
#[test]
fn a_route_that_read_the_privilege_sets_no_kind_and_unprivileged_loads_still_fault() {
    for constant in [false, true] {
        let mut code = Asm::default();
        code.mov32(0, GUARDED).mov32(5, SRAM);
        passes(&mut code, 5, |c| {
            c.ldr(1, 0, 0);
        });
        code.movs(1, 1).str(1, 5, 0).unprivileged().split();
        if constant {
            code.mov32(0, GUARDED);
        }
        code.ldr(1, 0, 0).movs(1, 2).str(1, 5, 0);
        for mode in modes() {
            let mut m = machine(mode, guarded, &code);
            run(&mut m, 20_000);
            assert_eq!(m.profiler().counts()[Counter::KindFlips], 0, "{mode:?}");
            assert_eq!(
                word(&m, SRAM),
                1,
                "{mode:?} constant {constant}: the load faulted"
            );
        }
    }
}

/// A front that rewrites the address (it swaps the window's two words) sets no kind on either word: its walk does
/// not pass the access untouched, so it keeps no place (the generic path), and a kind at the CPU's address would
/// serve the other word. Every access reaches the model through the swap: two stores of word 0 (0x11, then 0x33)
/// reach `SECOND`, two loads of word 0 read it, two loads of word 1 read `FIRST`; six calls, no kind flip. The unit
/// tests of the image entries show that an access names the entry of the word it reaches, never the word at the
/// address.
#[test]
fn a_front_that_swaps_two_words_sets_no_kind_and_every_access_reaches_the_swapped_word() {
    let mut code = Asm::default();
    code.mov32(0, SWAPPED).mov32(5, SRAM);
    code.movs(1, 0x11).str(1, 0, 0).movs(1, 0x33).str(1, 0, 0);
    code.ldr(2, 0, 0).ldr(2, 0, 0).str(2, 5, 0);
    code.ldr(2, 0, 4).ldr(2, 0, 4).str(2, 5, 4);
    let swapped = |d: &mut TestBoard| {
        let swap = d.part("swap", Swap::default());
        d.behind(("pair", Pair::default()), SWAPPED, 0x400, swap.middleware());
    };
    for mode in modes() {
        let mut m = machine(mode, swapped, &code);
        run(&mut m, 10_000);
        let read = [0, 4].map(|k| word(&m, SRAM + k));
        assert_eq!(
            read,
            [0x33, 0],
            "{mode:?}: word 0 reads SECOND, word 1 FIRST"
        );
        let pair = m.model(m.find::<Pair>("pair").unwrap());
        let words = pair.words();
        assert_eq!(words, [0, 0x33], "{mode:?}: the stores reached SECOND");
        let counts = m.profiler().counts();
        assert_eq!(
            (counts[Counter::KindFlips], counts[Counter::Mmio]),
            (0, 6),
            "{mode:?}: every access a call"
        );
    }
}

/// The core's window gets no kind: its loads keep their call path.
#[test]
fn loads_of_the_cores_window_set_no_kind() {
    let mut code = Asm::default();
    code.mov32(0, CPUID);
    passes(&mut code, 5, |c| {
        c.ldr(1, 0, 0);
    });
    for mode in modes() {
        let counts = counts(mode, |_| {}, &code);
        assert_eq!(counts[Counter::KindFlips], 0, "{mode:?}");
        assert!(counts[Counter::Mmio] >= 5, "{mode:?}");
    }
}

/// A learn that sets a kind and the flip that clears it allocate nothing in steady state: every pass toggles the
/// [`Toggle`] in front of a storage word, which clears the word's kind (its place's walk read the toggle's cell), and
/// loads the word twice, which learns its place again and sets its kind. The warm-up translates every block and forms
/// the loop's region.
#[test]
fn a_learn_that_sets_a_kind_and_the_flip_that_clears_it_allocate_nothing() {
    let mut code = Asm::default();
    code.mov32(3, TOGGLE).mov32(0, TOGGLED);
    let pass = code.here();
    code.str(1, 3, 0).ldr(2, 0, 0).ldr(2, 0, 0);
    code.movs(1, 1).bne(pass);
    let mut m = machine(EngineConfig::compile_first(), toggled_word, &code);
    run(&mut m, 500_000);
    let (flips, blocks) = (
        m.profiler().counts()[Counter::KindFlips],
        m.jit_cache_size(),
    );
    let info = allocation_counter::measure(|| run(&mut m, 5_000));
    assert_eq!(info.count_total, 0);
    assert_eq!(m.jit_cache_size(), blocks, "the window translated no block");
    assert!(
        m.profiler().counts()[Counter::KindFlips] > flips + 10,
        "the kind is set and cleared in every pass"
    );
}
