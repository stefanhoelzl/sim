//! The views of the register image (mmio.md "Register image"): after a routed word read of a register whose `&self`
//! read method's memo is green and settled, the image serves the memo's value from the register's view slot without
//! a model call, until a cell the memo read or the place's walk read changes (the register's cells, a front's
//! cell, the Watch) or the memo's expiry; a walk that read an attribute, a halfword read, a direct memo, and views
//! turned off make none. Each change of a kind byte counts one `kind_flips`.

use std::cell::Cell;

use sim_machine::{EngineConfig, ImageKind, Interest, Machine, Memory, Recorder, Tap};
use sim_profile::Counter;

use crate::counts::FLASH;
use crate::desc::TestBoard;
use crate::image_kinds::{Asm, SRAM, modes, run, word};
use crate::models::privileged::Privileged as PrivilegedFront;
use crate::models::secure::Secure as SecureFront;
use crate::models::toggle::Toggle;
use lock::Lock;
use viewed::Viewed;

/// The [`Viewed`] model's window.
const VIEWED: u32 = 0x4000_3000;
/// The store that toggles the [`Toggle`] of [`toggled_machine`].
const TOGGLE: u32 = VIEWED + crate::models::TOGGLE_AT;
/// The windows of [`Viewed`] models behind a privileged and a secure front.
const PRIVILEGED: u32 = 0x4000_4000;
const SECURE: u32 = 0x4000_5000;

/// The registers' offsets.
const FLAG: u16 = 0x0;
const TICKS: u16 = 0x4;
const SET: u16 = 0x8;
const ATTRS: u16 = 0xC;

thread_local! {
    /// The calls of the read method of `FLAG` of every [`Viewed`] model on this thread since the last [`machine`].
    static CALLS: Cell<u32> = const { Cell::new(0) };
}

/// The registers of [`Viewed`]: `FLAG` (0x0) shows `flag` through a `&self` read method, `TICKS` (0x4) the count of a
/// 100 kHz clock (its memo green until the next edge), a write of `SET` (0x8) stores `flag`, and `ATTRS` (0xC) reads
/// the access's privilege (its memo is direct).
macro_rules! view_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            FLAG @ 0x0 reset 0x0 { V @ 0:32 rw; }
            TICKS @ 0x4 reset 0x0 { V @ 0:32 rw; }
            SET @ 0x8 reset 0x0 { V @ 0:32 rw; }
            ATTRS @ 0xC reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Its read method of `FLAG` counts its calls in [`CALLS`].
#[sim_regs_macro::model(regs = view_regs)]
pub mod viewed {
    use sim_periph::{Clock, Counter, FieldWrite, State, Timeline};

    use super::CALLS;

    /// The model's description.
    pub struct Viewed {}

    struct Model {
        flag: State<u32>,
    }

    impl Model {
        /// The edges of a clock of 100 kHz: an edge every 10 µs.
        #[continuous]
        fn slow(&self) -> Counter {
            Counter::on(Clock::root().divide(10_000_000))
        }

        #[read(FLAG.V)]
        fn flag_value(&self) -> u32 {
            CALLS.with(|calls| calls.set(calls.get() + 1));
            *self.flag
        }

        /// A timeline, not the anchored counter, which would be a formula, not a timed view.
        #[read(TICKS.V)]
        fn ticks(&self) -> impl Timeline<Value = u32> {
            self.slow()
        }

        #[write(SET.V)]
        fn set(&mut self, req: FieldWrite<ViewedSet, u32>) {
            *self.flag = req.written();
        }

        #[read(ATTRS)]
        fn attrs(&self, req: ViewedAttrsRequest) -> u32 {
            u32::from(req.attrs().is_privileged())
        }
    }
}

/// A front that passes every access while it is open and refuses each once closed, as acting middleware: a store to
/// [`CLOSE`] of the window behind it closes it (the store goes no further). Its route reads its own cell, no
/// attribute.
#[sim_regs_macro::model]
pub mod lock {
    use sim_periph::access::{Kind, Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::{BusError, State};

    use super::CLOSE;

    /// The front's description.
    pub struct Lock {}

    struct Model {
        closed: State<bool>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            if *self.closed {
                return Route::answer(Reply::err(BusError::Denied));
            }
            if req.addr() & 0x3FF == u32::from(CLOSE) && req.kind() == Kind::Write {
                *self.closed = true;
                return Route::answer(Reply::ok(0));
            }
            Route::pass()
        }
    }
}

/// The test machine in `mode`, counting, with a [`Viewed`] model at [`VIEWED`], `extra` declaring more parts, and
/// `code` in flash. It sets [`CALLS`] to 0.
fn machine(mode: EngineConfig, extra: impl FnOnce(&mut TestBoard), code: &Asm) -> Machine {
    machine_placed(
        mode,
        |d| {
            d.mapped("viewed", Viewed::default(), VIEWED, 0x400);
        },
        extra,
        code,
    )
}

/// [`machine`], with the [`Viewed`] model at [`VIEWED`] behind a [`Toggle`] (its toggling store at [`TOGGLE`]).
fn toggled_machine(mode: EngineConfig, code: &Asm) -> Machine {
    let behind_toggle = |d: &mut TestBoard| {
        let toggle = d.part("toggle", Toggle::default());
        let viewed = ("viewed", Viewed::default());
        d.behind(viewed, VIEWED, 0x400, toggle.middleware());
    };
    machine_placed(mode, behind_toggle, |_| {}, code)
}

/// [`machine`], with the [`Viewed`] model placed by `place`.
fn machine_placed(
    mode: EngineConfig,
    place: impl FnOnce(&mut TestBoard),
    extra: impl FnOnce(&mut TestBoard),
    code: &Asm,
) -> Machine {
    CALLS.with(|calls| calls.set(0));
    let (mut d, _) = TestBoard::clocked(100_000_000);
    d.jit(mode);
    d.profiler(Recorder::counting());
    d.memory("flash", FLASH, 0x2000, Memory::flash);
    d.memory("sram", SRAM, 0x2000, Memory::ram);
    place(&mut d);
    extra(&mut d);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &code.image()));
    m
}

/// Code that sets `r0` to [`VIEWED`] and `r5` to [`SRAM`].
fn start() -> Asm {
    let mut code = Asm::default();
    code.mov32(0, VIEWED).mov32(5, SRAM);
    code
}

/// `n` passes of `body`, counted down in `r7`.
pub(crate) fn times(code: &mut Asm, n: u32, body: impl Fn(&mut Asm)) {
    code.mov32(7, n);
    let pass = code.here();
    body(code);
    code.dec(7).bne(pass);
}

/// `n` word reads of the register at `offset` of the window in `r0`, the last into `r1`.
fn reads(code: &mut Asm, n: u32, offset: u16) {
    times(code, n, |c| {
        c.ldr(1, 0, offset);
    });
}

/// A write of `value` to `SET` of the window in `r0`.
fn set(code: &mut Asm, value: u16) {
    code.movs(2, value).str(2, 0, SET);
}

/// The kind flips and `mmio` of `m`.
pub(crate) fn flips_and_mmio(m: &mut Machine) -> (u64, u64) {
    let counts = m.profiler().counts();
    (counts[Counter::KindFlips], counts[Counter::Mmio])
}

/// The calls of the read method of `FLAG` since the last [`machine`] (of the one [`Viewed`] model the code reads).
fn calls() -> u32 {
    CALLS.with(Cell::get)
}

/// A view serves the green memo's value without a model call: of 200 reads of `FLAG`, the first 31 reach the model
/// while the wait doubles (tries at reads 1, 3, 7, and 15), then the view made at the try of the 31st serves every
/// read after it. A write of a cell the memo read (`SET`) clears the view (a kind
/// flip), and the next read reaches the model and reads the new value; the read method ran once per value.
#[test]
fn a_view_serves_a_green_memo_until_a_cell_it_read_changes() {
    let mut code = start();
    set(&mut code, 7);
    reads(&mut code, 200, FLAG);
    code.str(1, 5, 0);
    set(&mut code, 9);
    reads(&mut code, 200, FLAG);
    code.str(1, 5, 4);
    for mode in modes() {
        let mut m = machine(mode, |_| {}, &code);
        run(&mut m, 50_000);
        assert_eq!([0, 4].map(|k| word(&m, SRAM + k)), [7, 9], "{mode:?}");
        let (flips, mmio) = flips_and_mmio(&mut m);
        assert_eq!(flips, 3, "{mode:?}: set, cleared at the write, set again");
        assert!(mmio < 100, "{mode:?}: {mmio} reads reached the model");
        assert_eq!(calls(), 2, "{mode:?}: one call per value");
    }
}

/// The view comes only after the memo answered 16 reads green since its recording, at the first try after it: the
/// tries come at reads 1, 3, 7, 15, and 31 (the wait doubles; the first read, whose walk keeps the place, tries
/// too: `learn_place_kind`), so 30 reads make no view and 31 do.
#[test]
fn a_view_comes_after_16_green_answers_at_the_next_try() {
    for (n, view) in [(30, false), (31, true)] {
        let mut code = start();
        set(&mut code, 7);
        reads(&mut code, n, FLAG);
        for mode in modes() {
            let mut m = machine(mode, |_| {}, &code);
            run(&mut m, 20_000);
            let (flips, mmio) = flips_and_mmio(&mut m);
            assert_eq!(flips, u64::from(view), "{mode:?} {n} reads");
            assert_eq!(mmio, 1 + u64::from(n), "{mode:?}: the write and every read");
        }
    }
}

/// A view that is never read again is never recomputed: writes of the cell its memo read clear it, and the read method
/// runs only when a read reaches the model.
#[test]
fn a_view_never_read_again_is_never_recomputed() {
    let mut code = start();
    set(&mut code, 7);
    reads(&mut code, 100, FLAG);
    times(&mut code, 50, |c| set(c, 8));
    for mode in modes() {
        let mut m = machine(mode, |_| {}, &code);
        run(&mut m, 20_000);
        assert_eq!(flips_and_mmio(&mut m).0, 2, "{mode:?}: set and cleared");
        assert_eq!(calls(), 1, "{mode:?}");
    }
}

/// A timed view (a read method that reads a 100 kHz clock) serves its value until the clock's next edge: the run
/// ends at the first cycle at or after the expiry and the view ends there, so the read at the edge reaches the
/// model. Every read gives the value the model gives with views off (their sum is the same), and the image served
/// most of them.
#[test]
fn a_timed_view_ends_at_its_expiry_and_every_read_gives_the_models_value() {
    let mut code = start();
    code.movs(4, 0);
    times(&mut code, 6_000, |c| {
        c.ldr(1, 0, TICKS).add(4, 4, 1);
    });
    code.str(4, 5, 0).str(1, 5, 4);
    for mode in modes() {
        let off = |d: &mut TestBoard| d.image_off(ImageKind::View);
        let mut viewed = machine(mode, |_| {}, &code);
        let mut called = machine(mode, off, &code);
        run(&mut viewed, 1_000_000);
        run(&mut called, 1_000_000);
        let (sum, last) = (word(&called, SRAM), word(&called, SRAM + 4));
        assert!(last >= 5, "{mode:?}: the reads span {last} edges");
        assert_eq!(
            [0, 4].map(|k| word(&viewed, SRAM + k)),
            [sum, last],
            "{mode:?}"
        );
        let (flips, mmio) = flips_and_mmio(&mut viewed);
        assert!(
            flips >= 2 * u64::from(last) - 2,
            "{mode:?}: a view per edge, {flips}"
        );
        assert!(mmio * 4 < flips_and_mmio(&mut called).1, "{mode:?}: {mmio}");
    }
}

/// The register image off for views: no view is made, and every read of a register with a read method reaches
/// the model.
#[test]
fn with_views_off_every_read_of_a_register_with_a_read_method_reaches_the_model() {
    let mut code = start();
    set(&mut code, 7);
    reads(&mut code, 200, FLAG);
    for mode in modes() {
        let off = |d: &mut TestBoard| d.image_off(ImageKind::View);
        let mut m = machine(mode, off, &code);
        run(&mut m, 20_000);
        assert_eq!(
            flips_and_mmio(&mut m),
            (0, 201),
            "{mode:?}: the write and every read"
        );
        assert_eq!(calls(), 1, "{mode:?}: the memo still answers");
    }
}

/// A tap added after a block baked the image path of a view (a constant address in the JIT) sees every read after
/// it: the Watch, which the place's walk read, lists the view's entry too (copied from the place's in the machine's
/// table), so the view ends and the baked kind test fails.
#[test]
fn a_tap_added_after_a_block_baked_a_views_image_path_sees_every_read() {
    let mut code = start();
    set(&mut code, 7);
    code.movs(2, 0);
    times(&mut code, 400, |c| {
        c.mov32(0, VIEWED).ldr(1, 0, FLAG).inc(2).str(2, 5, 0);
    });
    let mut m = machine(EngineConfig::compile_first(), |_| {}, &code);
    run(&mut m, 8_000);
    let before = word(&m, SRAM);
    let flips = flips_and_mmio(&mut m).0;
    assert!(
        before > 40 && flips == 1,
        "a view serves the reads by now: {before} {flips}"
    );
    m.add_tap(Tap {
        range: VIEWED..VIEWED + 4,
        interest: Interest::Accesses,
        master: None,
    });
    run(&mut m, 100_000);
    let after = word(&m, SRAM);
    assert_eq!(after, 400, "every pass ran");
    let hits = m.take_tap_hits();
    // The first run may end between a pass's read and its record: then that read came before the tap.
    let passes = usize::try_from(after - before).unwrap();
    assert!(
        hits.len() == passes || hits.len() + 1 == passes,
        "{} hits of {passes} passes",
        hits.len()
    );
    assert!(hits.iter().all(|h| h.request.addr() == VIEWED));
}

/// A [`Viewed`] model behind a secure front at [`SECURE`].
fn secure(d: &mut TestBoard) {
    let front = d.part("front", SecureFront::default());
    d.behind(
        ("secure", Viewed::default()),
        SECURE,
        0x400,
        front.middleware(),
    );
}

/// A [`Viewed`] model behind a privileged front at [`PRIVILEGED`].
fn privileged(d: &mut TestBoard) {
    let front = d.part("front", PrivilegedFront::default());
    let viewed = ("privileged", Viewed::default());
    d.behind(viewed, PRIVILEGED, 0x400, front.middleware());
}

/// A view only from a place whose walk read no attribute: reads of `FLAG` through a front that reads the security
/// domain make none, each reaching the model.
#[test]
fn a_route_that_read_the_security_domain_makes_no_view() {
    let mut code = Asm::default();
    code.mov32(0, SECURE);
    reads(&mut code, 200, FLAG);
    for mode in modes() {
        let mut m = machine(mode, secure, &code);
        run(&mut m, 20_000);
        assert_eq!(flips_and_mmio(&mut m), (0, 200), "{mode:?}");
    }
}

/// The front case of the load kinds with a view: privileged reads of `FLAG` behind a front that reads the
/// privilege make no view, so an unprivileged read afterwards still faults, at a constant and at a run-time
/// address, in both tiers.
#[test]
fn a_route_that_read_the_privilege_makes_no_view_and_unprivileged_reads_still_fault() {
    for constant in [false, true] {
        let mut code = Asm::default();
        code.mov32(0, PRIVILEGED).mov32(5, SRAM);
        reads(&mut code, 200, FLAG);
        code.movs(1, 1).str(1, 5, 0).unprivileged().split();
        if constant {
            code.mov32(0, PRIVILEGED);
        }
        code.ldr(1, 0, FLAG).movs(1, 2).str(1, 5, 0);
        for mode in modes() {
            let mut m = machine(mode, privileged, &code);
            run(&mut m, 40_000);
            assert_eq!(flips_and_mmio(&mut m).0, 0, "{mode:?}");
            assert_eq!(
                word(&m, SRAM),
                1,
                "{mode:?} constant {constant}: the read faulted"
            );
        }
    }
}

/// Halfword reads of a viewed register make no view: only a word read tries one.
#[test]
fn halfword_reads_make_no_view() {
    let mut code = start();
    set(&mut code, 7);
    times(&mut code, 200, |c| {
        c.ldrh(1, 0, FLAG);
    });
    for mode in modes() {
        let mut m = machine(mode, |_| {}, &code);
        run(&mut m, 20_000);
        assert_eq!(
            flips_and_mmio(&mut m),
            (0, 201),
            "{mode:?}: the write and every read"
        );
    }
}

/// A direct memo gives no view: `ATTRS`' memo, direct for good, makes none in 400 reads, nor in 100 after a toggle of
/// the [`Toggle`] in front flips its place and the place is learned again. A read method's memo has no red streak:
/// `FLAG` read once per change stays memoized, so the 400 reads without a change after it make its view.
#[test]
fn a_direct_memo_gives_no_view_and_a_read_method_red_at_every_read_gets_one() {
    let mut code = start();
    code.mov32(3, TOGGLE);
    reads(&mut code, 400, ATTRS);
    code.str(1, 3, 0); // the toggle
    reads(&mut code, 100, ATTRS);
    code.movs(1, 0).str(1, 5, 0);
    times(&mut code, 20, |c| {
        c.inc(4).str(4, 0, SET).ldr(1, 0, FLAG);
    });
    reads(&mut code, 400, FLAG);
    code.movs(1, 1).str(1, 5, 0);
    for mode in modes() {
        let mut m = toggled_machine(mode, &code);
        let flips_at = |m: &mut Machine, done: u32| {
            while word(m, SRAM) != done {
                run(m, 1_000);
            }
            flips_and_mmio(m).0
        };
        assert!(m.write_memory(SRAM, &[0xFF; 4]));
        assert_eq!(
            flips_at(&mut m, 0),
            0,
            "{mode:?}: no view of the direct memo"
        );
        assert_eq!(
            flips_at(&mut m, 1),
            1,
            "{mode:?}: the view of the read method red at every read"
        );
    }
}

/// A view's creation, its expiry, a try on a hit, and a clear allocate nothing in steady state: every pass reads
/// the timed `TICKS` until views come and go with the clock's edges, and writes `SET` between reads of `FLAG`, so its
/// view is cleared and made again. The warm-up translates every block and forms the loop's region.
#[test]
fn views_their_tries_expiries_and_clears_allocate_nothing() {
    let mut code = start();
    let pass = code.here();
    reads(&mut code, 100, TICKS);
    code.inc(4).str(4, 0, SET);
    reads(&mut code, 40, FLAG);
    code.movs(1, 1).bne(pass);
    let mut m = machine(EngineConfig::compile_first(), |_| {}, &code);
    run(&mut m, 1_000_000);
    let (flips, blocks) = (flips_and_mmio(&mut m).0, m.jit_cache_size());
    let info = allocation_counter::measure(|| run(&mut m, 100_000));
    assert_eq!(info.count_total, 0);
    assert_eq!(m.jit_cache_size(), blocks, "the window translated no block");
    assert!(flips_and_mmio(&mut m).0 > flips + 20, "views come and go");
}

/// The window behind the [`Lock`] front, and the offset in it whose store closes the front.
const LOCKED: u32 = 0x4000_7000;
const CLOSE: u16 = 0x10;

/// A view made through a front whose route reads the front's cell ends when that cell changes, so the read after
/// the front closed faults instead of reading the view.
#[test]
fn a_view_through_a_front_ends_when_the_fronts_cell_changes() {
    let mut code = Asm::default();
    code.mov32(0, LOCKED).mov32(5, SRAM);
    set(&mut code, 7);
    reads(&mut code, 100, FLAG);
    code.str(1, 5, 0);
    code.movs(1, 1).str(1, 0, CLOSE); // close
    code.ldr(1, 0, FLAG).movs(1, 2).str(1, 5, 0);
    let locked = |d: &mut TestBoard| {
        let front = d.part("front", Lock::default());
        d.behind(
            ("locked", Viewed::default()),
            LOCKED,
            0x400,
            front.middleware(),
        );
    };
    for mode in modes() {
        let mut m = machine(mode, locked, &code);
        run(&mut m, 40_000);
        assert_eq!(
            flips_and_mmio(&mut m).0,
            2,
            "{mode:?}: set, and cleared at the close"
        );
        assert_eq!(
            word(&m, SRAM),
            7,
            "{mode:?}: the read after the close faulted"
        );
    }
}
