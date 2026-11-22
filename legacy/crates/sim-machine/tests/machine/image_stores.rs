//! The store kinds of the register image (mmio.md "Register image").
//!
//! The place of an aligned word store to a plain register, without cycles and reading no attribute, lets the image
//! take the word's later stores inline while no one reads the word's cell (no framework cell, place, or green memo)
//! and no memo of the model is direct. A reader that comes to the cell clears the kind before any generated code runs
//! again; the place stays, and a later store it serves retries the kind after a doubling wait. Each change of a kind
//! byte counts one `kind_flips`.

use sim_machine::{EngineConfig, ImageKind, Interest, Machine, Memory, Recorder, Tap};
use sim_periph::model::Description;

use crate::counts::FLASH;
use crate::desc::{Held, TestBoard};
use crate::image_kinds::{Asm, SRAM, modes, run, word};
use crate::image_views::{flips_and_mmio, times};
use crate::models::privileged::Privileged;
use crate::models::secure::Secure;
use crate::models::toggle::Toggle;
use sink::Sink;
use stored::Stored;

/// The [`Stored`] model's window and its alias.
const STORED: u32 = 0x4000_3000;
const ALIAS: u32 = 0x4000_3800;
/// The store that toggles the [`Toggle`] of [`toggled_machine`].
const TOGGLE: u32 = STORED + crate::models::TOGGLE_AT;
/// The window of a [`Stored`] model behind a [`Secure`] front.
const SECURE: u32 = 0x4000_5000;
/// The window of a [`Stored`] model behind a [`Privileged`] front.
const PRIVILEGED: u32 = 0x4000_4000;

/// The registers' offsets.
const CFG: u16 = 0x0;
const SHOWN: u16 = 0x4;
const ARM: u16 = 0x8;
const LOW: u16 = 0xC;
const ATTRS: u16 = 0x10;

/// The registers of [`stored::Stored`]: `CFG` (0x0) a storage word, `SHOWN` (0x4) shows `CFG` through a `&self` read
/// method, a write of `ARM` (0x8) arms the trigger (a write of 0 disarms), `LOW` (0xC) a storage word whose bits 8 to
/// 31 are read-only, and `ATTRS` (0x10) reads the access's privilege (its memo is direct).
macro_rules! store_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CFG @ 0x0 reset 0x0 { V @ 0:32 rw; }
            SHOWN @ 0x4 reset 0x0 { V @ 0:32 rw; }
            ARM @ 0x8 reset 0x0 { V @ 0:32 rw; }
            LOW @ 0xC reset 0xAAAA_5555 { V @ 0:8 rw; HIGH @ 8:24 ro; }
            ATTRS @ 0x10 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// The store kinds' registers. A write of `ARM` arms a trigger 20 edges of its clock later, a write of 0 disarms the
/// model; while armed, the output `level` reads `CFG` and is high while it is not 0.
#[sim_regs_macro::model(regs = store_regs)]
pub mod stored {
    use sim_periph::model::Effects;
    use sim_periph::{Clock, FieldWrite, Level, Polled, State};

    use crate::models::due;

    /// The model's description.
    pub struct Stored {}

    struct Model {
        pub clock: Polled<Clock>,
        /// The edge count of the clock at which the trigger arms the model.
        rise: State<Option<u64>>,
        armed: State<bool>,
    }

    impl Model {
        /// While armed, high while `CFG` is not 0.
        #[must_use]
        pub fn level(&self) -> Level {
            Level::from(*self.armed && *self.cfg.v != 0)
        }

        #[on(due(*self.clock, *self.rise))]
        fn rise(&mut self) {
            *self.armed = true;
            *self.rise = None;
        }

        #[read(SHOWN.V)]
        fn shown(&self) -> u32 {
            *self.cfg.v
        }

        #[write(ARM.V)]
        fn arm(&mut self, fx: &mut Effects, req: FieldWrite<StoredArm, u32>) {
            if req.written() == 0 {
                *self.armed = false;
            } else {
                let clock = *self.clock;
                *self.rise = Some(fx.value(&clock) + 20);
            }
        }

        #[read(ATTRS)]
        fn attrs(&self, req: StoredAttrsRequest) -> u32 {
            u32::from(req.attrs().is_privileged())
        }
    }

    impl Model {
        /// Armed by the trigger.
        pub(crate) fn armed(&self) -> bool {
            *self.armed
        }

        /// The words of `LOW` and `CFG`.
        pub(crate) fn words(&self) -> [u32; 2] {
            let low = u32::from(*self.low.v) | *self.low.high << 8;
            [low, *self.cfg.v]
        }
    }
}

/// Counts the changes of its level input.
#[sim_regs_macro::model]
pub mod sink {
    use sim_periph::{Level, Sampled, State};

    /// The sink's description.
    pub struct Sink {}

    struct Model {
        pub level: Sampled<Level>,
        changes: State<u32>,
    }

    impl Model {
        #[on(level)]
        fn level_changed(&mut self) {
            *self.changes += 1;
        }
    }

    impl Model {
        /// The changes of `level` so far.
        pub(crate) fn changes(&self) -> u32 {
            *self.changes
        }
    }
}

/// The test machine in `mode`, counting, with a [`Stored`] model at [`STORED`] on the core's clock, views off (so a
/// read of `SHOWN` reaches the model), `extra` declaring more parts with the model, and `code` in flash.
fn machine(
    mode: EngineConfig,
    extra: impl FnOnce(&mut TestBoard, &Held<Stored>),
    code: &Asm,
) -> Machine {
    machine_placed(
        mode,
        |d| d.mapped("stored", Stored::default(), STORED, 0x400),
        extra,
        code,
    )
}

/// [`machine`], with the [`Stored`] model at [`STORED`] behind a [`Toggle`] (its toggling store at [`TOGGLE`]).
fn toggled_machine(
    mode: EngineConfig,
    extra: impl FnOnce(&mut TestBoard, &Held<Stored>),
    code: &Asm,
) -> Machine {
    let behind_toggle = |d: &mut TestBoard| {
        let toggle = d.part("toggle", Toggle::default());
        let stored = ("stored", Stored::default());
        d.behind(stored, STORED, 0x400, toggle.middleware())
    };
    machine_placed(mode, behind_toggle, extra, code)
}

/// [`machine`], with the [`Stored`] model placed by `place`.
fn machine_placed(
    mode: EngineConfig,
    place: impl FnOnce(&mut TestBoard) -> Held<Stored>,
    extra: impl FnOnce(&mut TestBoard, &Held<Stored>),
    code: &Asm,
) -> Machine {
    let (mut d, hclk) = TestBoard::clocked(100_000_000);
    d.jit(mode);
    d.profiler(Recorder::counting());
    d.image_off(ImageKind::View);
    d.memory("flash", FLASH, 0x2000, Memory::flash);
    d.memory("sram", SRAM, 0x2000, Memory::ram);
    let stored = place(&mut d);
    hclk.clock().to(stored.clock());
    extra(&mut d, &stored);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &code.image()));
    m
}

/// A fixed clock of 1 MHz, the part `name`, as the clock of `behind`.
fn clock(d: &mut TestBoard, name: &str, behind: &Held<Stored>) {
    d.clock(name, 1_000_000).clock().to(behind.clock());
}

/// Code that sets `r0` to [`STORED`] and `r5` to [`SRAM`].
fn start() -> Asm {
    let mut code = Asm::default();
    code.mov32(0, STORED).mov32(5, SRAM);
    code
}

/// `n` stores of `value` to the register at `offset` of the window in `r0`.
fn stores(code: &mut Asm, n: u32, (offset, value): (u16, u16)) {
    code.movs(2, value);
    times(code, n, |c| {
        c.str(2, 0, offset);
    });
}

/// The model `name`.
fn stored<'m>(m: &'m Machine, name: &str) -> &'m <Stored as Description>::Model {
    m.model(m.find::<Stored>(name).unwrap())
}

/// The changes the [`Sink`] saw.
fn changes(m: &Machine) -> u32 {
    m.model(m.find::<Sink>("sink").unwrap()).changes()
}

/// A store-direct word becomes a call when a memo starts to read it, and direct again once the memo went red
/// (the store its place served to the model retries the kind at once), and a red memo that read the word evaluates
/// with the value stored inline: five stores of `CFG`, the first through the model (its place's walk), the others
/// inline; a read of `SHOWN` records the read method's memo on `CFG` (the kind clears); five stores of 2 and 3,
/// the first through the model (the memo goes red, the kind comes back), the others inline; a read of `SHOWN` gives 3.
#[test]
fn a_store_direct_word_turns_a_call_while_a_memo_reads_it_and_direct_after() {
    let mut code = start();
    stores(&mut code, 5, (CFG, 1));
    code.ldr(1, 0, SHOWN).str(1, 5, 0);
    stores(&mut code, 1, (CFG, 2));
    stores(&mut code, 4, (CFG, 3));
    code.ldr(1, 0, SHOWN).str(1, 5, 4);
    for mode in modes() {
        let mut m = machine(mode, |_, _| {}, &code);
        run(&mut m, 20_000);
        assert_eq!([0, 4].map(|k| word(&m, SRAM + k)), [1, 3], "{mode:?}");
        let (flips, mmio) = flips_and_mmio(&mut m);
        assert_eq!(flips, 4, "{mode:?}: set, cleared by the memo, set, cleared");
        assert_eq!(mmio, 1 + 1 + 1 + 1, "{mode:?}: CFG, SHOWN, CFG, SHOWN");
    }
}

/// A [`Sink`] on the output `level` of `stored`.
fn sink(d: &mut TestBoard, stored: &Held<Stored>) {
    let sink = d.part("sink", Sink::default());
    stored.level().to(sink.level());
}

/// A memo recorded in a timer reaction between two runs clears the store kind of a word it read before the next
/// run: the trigger arms the model, whose output then reads `CFG`, so the store of 0 after it reaches the model and
/// the output falls. The sink sees the rise and the fall.
#[test]
fn a_memo_recorded_in_a_timer_reaction_clears_the_store_kind_before_the_next_run() {
    let mut code = start();
    stores(&mut code, 3, (CFG, 1));
    code.movs(1, 1).str(1, 0, ARM);
    times(&mut code, 200, |c| {
        c.ldr(1, 5, 0);
    });
    stores(&mut code, 3, (CFG, 0));
    for mode in modes() {
        let mut m = machine(mode, sink, &code);
        run(&mut m, 40_000);
        assert_eq!(changes(&m), 2, "{mode:?}: the rise and the fall");
        assert!(stored(&m, "stored").armed(), "{mode:?}");
    }
}

/// A model with two windows (an alias): a reader gained on a word clears the store kinds of both windows' slots, so
/// a store through either reaches the model afterwards.
#[test]
fn a_reader_of_a_word_clears_the_store_kinds_of_every_alias() {
    let mut code = start();
    code.mov32(4, ALIAS);
    code.movs(2, 1)
        .str(2, 0, CFG)
        .str(2, 0, CFG)
        .str(2, 4, CFG)
        .str(2, 4, CFG);
    code.ldr(1, 0, SHOWN);
    code.movs(2, 5).str(2, 4, CFG);
    code.ldr(1, 0, SHOWN).str(1, 5, 0);
    let alias = |d: &mut TestBoard, stored: &Held<Stored>| {
        (d.bus.output(ALIAS..ALIAS + 0x400)).to(&**stored);
    };
    for mode in modes() {
        let mut m = machine(mode, alias, &code);
        run(&mut m, 20_000);
        assert_eq!(word(&m, SRAM), 5, "{mode:?}");
        let (flips, mmio) = flips_and_mmio(&mut m);
        assert_eq!(
            flips,
            2 + 2 + 1 + 1,
            "{mode:?}: both set, both cleared, set and cleared"
        );
        assert_eq!(mmio, 2 + 1 + 1 + 1, "{mode:?}");
    }
}

/// A model with a direct memo has no store kind: a read of `ATTRS` turns its read method's memo direct, which
/// clears the set store kind of `CFG`, and the stores after it all reach the model.
#[test]
fn a_memo_that_turns_direct_clears_every_store_kind_of_its_model() {
    let mut code = start();
    stores(&mut code, 3, (CFG, 1));
    code.ldr(1, 0, ATTRS);
    stores(&mut code, 10, (CFG, 2));
    for mode in modes() {
        let mut m = machine(mode, |_, _| {}, &code);
        run(&mut m, 20_000);
        assert_eq!(stored(&m, "stored").words()[1], 2, "{mode:?}");
        let (flips, mmio) = flips_and_mmio(&mut m);
        assert_eq!(flips, 2, "{mode:?}: set, cleared");
        assert_eq!(mmio, 1 + 1 + 10, "{mode:?}");
    }
}

/// A register with a read method (`SHOWN`) or a write method (`ARM`) never gets a store kind, and with store kinds
/// off neither does a storage word: every store reaches the model.
#[test]
fn registers_with_methods_and_store_kinds_off_set_no_store_kind() {
    let mut code = start();
    stores(&mut code, 5, (SHOWN, 1));
    stores(&mut code, 5, (ARM, 1));
    let off = |d: &mut TestBoard, _: &Held<Stored>| d.image_off(ImageKind::Store);
    for mode in modes() {
        let mut m = machine(mode, |_, _| {}, &code);
        run(&mut m, 20_000);
        assert_eq!(flips_and_mmio(&mut m), (0, 10), "{mode:?}");
        let mut code = start();
        stores(&mut code, 5, (CFG, 1));
        let mut m = machine(mode, off, &code);
        run(&mut m, 20_000);
        assert_eq!(flips_and_mmio(&mut m), (0, 5), "{mode:?}: stores off");
    }
}

/// An inline store is masked: the read-only bits of `LOW` keep their value (`0x1234_5678` under the writable `0xFF`
/// over `0xAAAA_5555` gives `0xAAAA_5578`), at a constant and at a run-time address; a snapshot holds the stored
/// words.
#[test]
fn inline_stores_are_masked_and_a_snapshot_holds_them() {
    for constant in [false, true] {
        let mut code = start();
        code.mov32(2, 0x1234_5678);
        code.str(2, 0, LOW).split();
        if constant {
            code.mov32(0, STORED);
        }
        code.str(2, 0, LOW).str(2, 0, LOW);
        code.movs(2, 9)
            .str(2, 0, CFG)
            .str(2, 0, CFG)
            .movs(2, 11)
            .str(2, 0, CFG);
        for mode in modes() {
            let mut m = machine(mode, |_, _| {}, &code);
            run(&mut m, 20_000);
            let words = |m: &Machine| stored(m, "stored").words();
            assert_eq!(words(&m), [0xAAAA_5578, 11], "{mode:?} constant {constant}");
            assert_eq!(
                flips_and_mmio(&mut m).0,
                2,
                "{mode:?}: the store kinds of LOW and CFG, set at their places; the stores after them inline"
            );
            let snapshot = m.snapshot().unwrap();
            let mut fresh = machine(mode, |_, _| {}, &Asm::default());
            fresh.restore(&snapshot).unwrap();
            assert_eq!(words(&fresh), [0xAAAA_5578, 11], "{mode:?}: the snapshot");
        }
    }
}

/// A store kind only from a place whose walk read no attribute: stores of `CFG` through a front that reads the
/// security domain set none, at the place's first store and at every retry on a hit; each reaches the model.
#[test]
fn a_place_that_read_the_security_domain_sets_no_store_kind() {
    let mut code = Asm::default();
    code.mov32(0, SECURE);
    stores(&mut code, 200, (CFG, 1));
    let secure = |d: &mut TestBoard, _: &Held<Stored>| {
        let front = d.part("front", Secure::default());
        let behind = d.behind(
            ("secure", Stored::default()),
            SECURE,
            0x400,
            front.middleware(),
        );
        clock(d, "secure_clk", &behind);
    };
    for mode in modes() {
        let mut m = machine(mode, secure, &code);
        run(&mut m, 40_000);
        assert_eq!(flips_and_mmio(&mut m), (0, 200), "{mode:?}");
    }
}

/// Code that waits until the host writes 1 to the word at `SRAM + 8`.
fn wait_for_host(code: &mut Asm) {
    wait_for_host_at(code, 8);
}

/// Code that waits until the host writes 1 to the word at `SRAM + offset`.
fn wait_for_host_at(code: &mut Asm, offset: u16) {
    let poll = code.here();
    code.ldr(1, 5, offset).dec(1).bne(poll);
}

/// A store kind set by a retry on a hit lists its entry on the cells the place's walk read, so a tap added in a run
/// of its own, and a flip of the place through the [`Toggle`] cell its walk read, make the next store reach the
/// chain's new answer. The place is made again while a reader holds the word, so it sets no kind: three stores of
/// `CFG` set the kind at the place (flip 1); the trigger arms the model, whose output then reads `CFG` (the kind
/// clears, flip 2); a toggle drops the place; a store of 2 makes the place again while the output reads the word (no
/// kind, counted at a pause for the host); the disarm ends that reader; the stores of 3 retry on the hit and set the
/// kind (flip 3). Then the 100 stores of 4 take the kind, or a tap added on the word sees each; a toggle clears the
/// kind (flip 4); the store of 6 makes the place again and sets the kind (flip 5), and the load of `CFG` after it
/// sets the load kind (flip 6) and reads 6. With the tap, the tap clears the store kind (flip 4), the tap sees the
/// 101 stores, and no place under it sets a kind.
#[test]
fn a_store_kind_set_on_a_hit_ends_at_a_tap_and_at_a_flip_of_its_place() {
    let code = flipped_place_program();
    for tap in [false, true] {
        for mode in modes() {
            let mut m = toggled_machine(mode, sink, &code);
            run(&mut m, 20_000);
            let flips = flips_and_mmio(&mut m).0;
            assert_eq!(
                (changes(&m), flips),
                (1, 2),
                "{mode:?}: the place made under the reader set no kind"
            );
            assert!(m.write_memory(SRAM + 12, &1u32.to_le_bytes()));
            run(&mut m, 20_000);
            assert_eq!(changes(&m), 2, "{mode:?}: armed, disarmed");
            let flips = flips_and_mmio(&mut m).0;
            assert_eq!(flips, 3, "{mode:?}: set, cleared, set again on the hit");
            after_the_hit(&mut m, mode, tap);
        }
    }
}

/// The second half of [`a_store_kind_set_on_a_hit_ends_at_a_tap_and_at_a_flip_of_its_place`], with a tap on the
/// word if `tap`: the 100 stores of 4, the toggle, the store of 6 and the load of `CFG`.
fn after_the_hit(m: &mut Machine, mode: EngineConfig, tap: bool) {
    if tap {
        m.add_tap(Tap {
            range: STORED..STORED + 4,
            interest: Interest::Accesses,
            master: None,
        });
    }
    assert!(m.write_memory(SRAM + 8, &1u32.to_le_bytes()));
    run(m, 40_000);
    assert_eq!(word(m, SRAM), 6, "{mode:?} tap {tap}: the last store");
    let flips = flips_and_mmio(m).0;
    assert_eq!(flips, if tap { 4 } else { 6 }, "{mode:?} tap {tap}");
    let hits = m.take_tap_hits();
    let stores = hits.iter().filter(|h| h.request.data.is_some()).count();
    let seen = if tap { 101 } else { 0 };
    assert_eq!(stores, seen, "{mode:?}: the tap saw every store");
}

/// The program of [`a_store_kind_set_on_a_hit_ends_at_a_tap_and_at_a_flip_of_its_place`], `r3` the toggle.
fn flipped_place_program() -> Asm {
    let mut code = start();
    code.mov32(3, TOGGLE);
    stores(&mut code, 3, (CFG, 1));
    code.movs(1, 1).str(1, 0, ARM);
    times(&mut code, 200, |c| {
        c.ldr(1, 5, 0);
    });
    code.str(1, 3, 0); // the toggle
    stores(&mut code, 1, (CFG, 2));
    wait_for_host_at(&mut code, 12);
    code.movs(1, 0).str(1, 0, ARM); // disarm
    stores(&mut code, 3, (CFG, 3));
    wait_for_host(&mut code);
    stores(&mut code, 100, (CFG, 4));
    code.str(1, 3, 0); // the toggle
    code.movs(2, 6).str(2, 0, CFG);
    code.ldr(1, 0, CFG).str(1, 5, 0);
    code
}

/// The front case of the load kinds with stores: privileged stores of `CFG` behind a front that reads the privilege
/// set no store kind, so an unprivileged store afterwards still faults, at a constant and at a run-time address.
#[test]
fn a_place_that_read_the_privilege_sets_no_store_kind_and_unprivileged_stores_still_fault() {
    for constant in [false, true] {
        let mut code = Asm::default();
        code.mov32(0, PRIVILEGED).mov32(5, SRAM);
        stores(&mut code, 5, (CFG, 1));
        code.movs(1, 1).str(1, 5, 0).unprivileged().split();
        if constant {
            code.mov32(0, PRIVILEGED);
        }
        code.str(1, 0, CFG).movs(1, 2).str(1, 5, 0);
        let privileged = |d: &mut TestBoard, _: &Held<Stored>| {
            let front = d.part("front", Privileged::default());
            let stored = ("privileged", Stored::default());
            let behind = d.behind(stored, PRIVILEGED, 0x400, front.middleware());
            clock(d, "privileged_clk", &behind);
        };
        for mode in modes() {
            let mut m = machine(mode, privileged, &code);
            run(&mut m, 20_000);
            assert_eq!(flips_and_mmio(&mut m).0, 0, "{mode:?}");
            assert_eq!(
                word(&m, SRAM),
                1,
                "{mode:?} constant {constant}: the store faulted"
            );
        }
    }
}

/// The hand-over of a store kind allocates nothing in steady state: every pass stores `CFG` (its kind comes back at
/// the first store its place serves) and reads `SHOWN` five times (its memo clears the kind, and its green answers
/// keep it memoized). The warm-up translates every block and forms the loop's region.
#[test]
fn a_store_kind_its_clear_and_its_retry_allocate_nothing() {
    let mut code = start();
    let pass = code.here();
    code.inc(4).str(4, 0, CFG).str(4, 0, CFG);
    for _ in 0..5 {
        code.ldr(1, 0, SHOWN);
    }
    code.movs(1, 1).bne(pass);
    let mut m = machine(EngineConfig::compile_first(), |_, _| {}, &code);
    run(&mut m, 5_000_000);
    let (flips, blocks) = (flips_and_mmio(&mut m).0, m.jit_cache_size());
    let info = allocation_counter::measure(|| run(&mut m, 100_000));
    assert_eq!(info.count_total, 0);
    assert_eq!(m.jit_cache_size(), blocks, "the window translated no block");
    assert!(
        flips_and_mmio(&mut m).0 > flips + 20,
        "store kinds come and go"
    );
}
