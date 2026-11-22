//! A window's access rules in the walk, and the image kinds the places of the CPU's accesses teach, on a core whose
//! ports a matrix attaches: the walk keeps a rule's refusal or its whole hide per attribute value and the cells the
//! rule read, and the window runs no rule again; a change of a cell the rule read decides the next access again. The
//! place of a word access to a window gives the word its image kind where it read no attribute
//! (`DV4-attr-place-no-kind`) and no timeline; the cells it read list the kind, which ends at the flip of one, and a
//! store kind ends when a place's chain or a rule comes to read the word. The window's own steps hold a kind back
//! too: its slot out of the table, a tap that wants the access. A failed try waits as a routed
//! one does, 1, 3, 7, ... accesses before the next.

use std::cell::Cell;

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_engine::ImageKind;
use sim_periph::{Attrs, BusError, Freq, Request, Size};
use sim_periph_generic::FixedClock;
use sim_profile::Counter;
use sim_types::SimDuration;
use sim_types::image::{KIND_FORMULA, KIND_LOAD, KIND_STORE};

use crate::{
    BuildOptions, BusMatrix, Composite, Interest, Machine, Memory, MemoryBlock, Recorder, Tap,
};
use asking::Asking;
use attr_step::AttrStep;
use lock::Lock;
use nested::Nested;
use plain::Plain;
use ruled::Ruled;
use slow::Slow;
use ticker::Ticker;
use timed_step::TimedStep;
use viewed::Viewed;

/// The flash the core boots from, on C-AHB [PM0264 r8 §2.3.1 p.21].
const FLASH: u32 = 0x0800_0000;
/// A `Plain` behind `Lock`, on S-AHB.
const LOCKED: u32 = 0x4000_0000;
/// `Lock`'s own register.
const LOCK: u32 = 0x4000_1000;
/// A `Plain` behind `AttrStep`.
const ATTRED: u32 = 0x4000_2000;
/// A `Plain` behind `TimedStep`.
const TIMED: u32 = 0x4000_3000;
/// The `Ruled` model: `MODE` at 0x0, `SEC` (under its rule) at 0x4.
const RULED: u32 = 0x4000_4000;
const SEC: u32 = RULED + 4;
/// A `Plain` with nothing in front.
const OPEN: u32 = 0x4000_5000;
/// A `Plain` behind `Nested`.
const NESTED: u32 = 0x4000_6000;
/// The `Viewed` model: `DATA` at 0x0, `SEEN` (a view of it) at 0x4.
const VIEWED: u32 = 0x4000_9000;
const SEEN: u32 = VIEWED + 4;
/// The `Ticker` model: `TICKS`, a counter, at 0x0.
const TICKER: u32 = 0x4000_A000;
/// The `Slow` model: `TICKS`, a timed view, at 0x0.
const SLOW: u32 = 0x4000_B000;
/// The `Asking` model: `AT` (a direct view) at 0x0, `CNT` (a direct counter) at 0x4.
const ASKING: u32 = 0x4000_C000;
/// When `TimedStep` starts to answer [`timed_step::LATE_VALUE`] itself, in ps.
const LATE: u64 = 50_000_000;

thread_local! {
    /// The number of times `Ruled`'s rule ran on this thread, which runs the test's machine.
    static RULE_RUNS: Cell<u32> = const { Cell::new(0) };
}

/// The divider of `Ticker`'s counter on the root clock.
const TICK_DIVIDE: u32 = 1_000;

/// `DATA` at 0x0, a read-write word, and `SEEN` at 0x4, read-only.
macro_rules! view_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
            SEEN @ 0x4 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// `AT` at 0x0 and `CNT` at 0x4, read-only.
macro_rules! asking_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            AT @ 0x0 reset 0x0 { V @ 0:32 ro; }
            CNT @ 0x4 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// `TICKS` at 0x0, read-only.
macro_rules! ticker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            TICKS @ 0x0 reset 0x0 { T @ 0:32 ro; }
        } }
    };
}

/// Two read-write words: `DATA` at 0x0 and `MORE` at 0x4.
macro_rules! two_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
            MORE @ 0x4 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// One read-write word at 0x0.
macro_rules! lock_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// `MODE` at 0x0, `SEC` at 0x4, both read-write words.
macro_rules! ruled_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            MODE @ 0x0 reset 0x0 { V @ 0:32 rw; }
            SEC @ 0x4 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Two storage words.
#[sim_regs_macro::model(regs = two_regs)]
pub(crate) mod plain {
    /// The words' description.
    pub struct Plain {}

    struct Model {}
}

/// Pure middleware with a storage word of its own: it refuses every access while its `REG` is not 0 (a read of the
/// word's cell), and passes it otherwise.
#[sim_regs_macro::model(regs = lock_regs)]
pub(crate) mod lock {
    use sim_periph::BusError;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;

    /// The lock.
    pub struct Lock {}

    struct Model {}

    impl Model {
        /// Whether `REG` is not 0: a read of its cell.
        fn locked(&self) -> bool {
            *self.reg.v != 0
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            if self.locked() {
                Route::answer(Reply::err(BusError::Denied))
            } else {
                Route::pass()
            }
        }
    }
}

/// Pure middleware that decides on the attributes: it passes privileged accesses and refuses the others.
#[sim_regs_macro::model]
pub(crate) mod attr_step {
    use sim_periph::BusError;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;

    /// The middleware's description.
    pub struct AttrStep {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            if req.attrs().is_privileged() {
                Route::pass()
            } else {
                Route::answer(Reply::err(BusError::Denied))
            }
        }
    }
}

/// Pure middleware that reads a timeline: it passes every access before [`super::LATE`], and answers [`LATE_VALUE`]
/// itself from then on.
#[sim_regs_macro::model]
pub(crate) mod timed_step {
    use sim_periph::Instant;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;
    use sim_periph::time::{Now, Step};

    /// What the middleware answers from [`super::LATE`] on.
    pub(crate) const LATE_VALUE: u32 = 0x77;

    /// The middleware's description.
    pub struct TimedStep {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            let late = Step::now(false).then_at(Instant::from_ps(super::LATE), true);
            if Now::default().value(&late) {
                Route::answer(Reply::ok(LATE_VALUE))
            } else {
                Route::pass()
            }
        }
    }
}

/// A window with a rule over `SEC` that reads the attributes and `MODE`: a privileged access is allowed; an
/// unprivileged one is hidden while `MODE` is 0, allowed while it is 1, and refused otherwise. Each run of the rule
/// counts in [`super::RULE_RUNS`].
#[sim_regs_macro::model(regs = ruled_regs)]
pub(crate) mod ruled {
    use sim_periph::BusError;
    use sim_periph::access::{NeutralAttrs, RegisterAccess};

    /// The window's description.
    pub struct Ruled {}

    struct Model {}

    impl Model {
        #[access(SEC)]
        fn gate(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            super::RULE_RUNS.with(|runs| runs.set(runs.get() + 1));
            match (attrs.is_privileged(), *self.mode.v) {
                (true, _) | (false, 1) => RegisterAccess::Allow,
                (false, 0) => RegisterAccess::Hide,
                (false, _) => RegisterAccess::Refuse(BusError::Denied),
            }
        }
    }
}

/// Pure middleware that reads a cell in a cell: a cell the visit of its model can't reach, so it has no id
/// (`CellId::NONE`).
#[sim_regs_macro::model]
pub(crate) mod nested {
    use sim_periph::State;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The nested reader.
    pub struct Nested {}

    /// A cell in a cell.
    #[derive(Debug, serde::Serialize, serde::Deserialize)]
    pub(crate) struct Inner(pub(crate) State<bool>);

    impl Clone for Inner {
        fn clone(&self) -> Self {
            Self(State::new(*self.0))
        }
    }

    impl PartialEq for Inner {
        fn eq(&self, other: &Self) -> bool {
            *self.0 == *other.0
        }
    }

    struct Model {
        #[default(Inner(State::new(false)))]
        inner: State<Inner>,
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            let _ = *self.inner.0;
            Route::pass()
        }
    }
}

/// A storage word `DATA` and `SEEN`, a view of it: a `&self` read method that gives `DATA` + 1.
#[sim_regs_macro::model(regs = view_regs)]
pub(crate) mod viewed {
    /// The words' description.
    pub struct Viewed {}

    struct Model {}

    impl Model {
        #[read(SEEN)]
        fn seen(&self) -> u32 {
            *self.data.v + 1
        }
    }
}

/// `TICKS`, a counter like TIM's `CNT`: its read method returns an anchored counter of the root clock divided by
/// [`TICK_DIVIDE`](super::TICK_DIVIDE), which the image serves as a formula.
#[sim_regs_macro::model(regs = ticker_regs)]
pub(crate) mod ticker {
    use sim_periph::time::{Anchored, Clock, Counter};

    /// The counter's description.
    pub struct Ticker {}

    struct Model {}

    impl Model {
        /// The count.
        #[continuous]
        fn ticks(&self) -> Counter {
            Counter::on(Clock::root().divide(super::TICK_DIVIDE))
        }

        #[read(TICKS)]
        fn tick_count(&self) -> Anchored<Counter> {
            self.ticks()
        }
    }
}

/// `AT`, a view whose read method reads the access's attributes, and `CNT`, a counter whose read method reads the
/// access's size: both memos are direct.
#[sim_regs_macro::model(regs = asking_regs)]
pub(crate) mod asking {
    use sim_periph::time::{Anchored, Clock, Counter};

    /// The description.
    pub struct Asking {}

    struct Model {}

    impl Model {
        /// The count.
        #[continuous]
        fn ticks(&self) -> Counter {
            Counter::on(Clock::root().divide(super::TICK_DIVIDE))
        }

        #[read(AT)]
        fn at(&self, req: AskingAtRequest) -> u32 {
            u32::from(req.attrs().is_privileged())
        }

        #[read(CNT)]
        fn cnt(&self, req: AskingCntRequest) -> Anchored<Counter> {
            let _ = req.size();
            self.ticks()
        }
    }
}

/// `TICKS`, the edges of a clock with an edge every 0.7 ms (off the runs' 1 ms deadlines) as a timeline: a view with
/// an expiry, the next edge.
#[sim_regs_macro::model(regs = ticker_regs)]
pub(crate) mod slow {
    use sim_periph::time::{Clock, Counter, Timeline};

    /// The slow counter's description.
    pub struct Slow {}

    struct Model {}

    impl Model {
        /// An edge every 0.7 ms.
        #[continuous]
        fn slow(&self) -> Counter {
            Counter::on(Clock::root().divide(700_000_000))
        }

        /// A timeline, not the anchored counter, which would be a formula.
        #[read(TICKS)]
        fn ticks(&self) -> impl Timeline<Value = u32> {
            self.slow()
        }
    }
}

/// The windows of the board behind their steps.
struct Windows {
    lock: Lock,
    locked: Plain,
    attr_step: AttrStep,
    attred: Plain,
    timed_step: TimedStep,
    timed: Plain,
    ruled: Ruled,
    open: Plain,
    nested: Nested,
    nested_plain: Plain,
    viewed: Viewed,
    ticker: Ticker,
    slow: Slow,
    asking: Asking,
}

impl Windows {
    /// The windows, each at an output of `matrix` that `s_ahb` reaches.
    fn on(matrix: &BusMatrix, s_ahb: crate::BusInput<'_>) -> Self {
        let w = Self {
            lock: Lock::default(),
            locked: Plain::default(),
            attr_step: AttrStep::default(),
            attred: Plain::default(),
            timed_step: TimedStep::default(),
            timed: Plain::default(),
            ruled: Ruled::default(),
            open: Plain::default(),
            nested: Nested::default(),
            nested_plain: Plain::default(),
            viewed: Viewed::default(),
            ticker: Ticker::default(),
            slow: Slow::default(),
            asking: Asking::default(),
        };
        let window = |at: u32| matrix.output(at..at + 0x400);
        (window(LOCKED).with(w.lock.middleware()))
            .to(&w.locked)
            .from([s_ahb]);
        (window(ATTRED).with(w.attr_step.middleware()))
            .to(&w.attred)
            .from([s_ahb]);
        (window(TIMED).with(w.timed_step.middleware()))
            .to(&w.timed)
            .from([s_ahb]);
        (window(NESTED).with(w.nested.middleware()))
            .to(&w.nested_plain)
            .from([s_ahb]);
        window(LOCK).to(&w.lock).from([s_ahb]);
        window(RULED).to(&w.ruled).from([s_ahb]);
        window(OPEN).to(&w.open).from([s_ahb]);
        window(VIEWED).to(&w.viewed).from([s_ahb]);
        window(TICKER).to(&w.ticker).from([s_ahb]);
        window(SLOW).to(&w.slow).from([s_ahb]);
        window(ASKING).to(&w.asking).from([s_ahb]);
        w
    }
}

/// The board: the core's C-AHB reaches the flash, its S-AHB the windows behind their steps.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    flash: MemoryBlock,
    lock: Lock,
    locked: Plain,
    attr_step: AttrStep,
    attred: Plain,
    timed_step: TimedStep,
    timed: Plain,
    ruled: Ruled,
    open: Plain,
    nested: Nested,
    nested_plain: Plain,
    viewed: Viewed,
    ticker: Ticker,
    slow: Slow,
    asking: Asking,
    matrix: BusMatrix,
}

/// The board, built with `options` and a counting recorder.
fn board_with(mut options: BuildOptions) -> Machine {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let matrix = BusMatrix::new();
    let c_ahb = matrix.input(cpu.port(CorePort::CAhb));
    let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
    matrix
        .output(FLASH..FLASH + 0x1000)
        .to(&flash)
        .from([c_ahb]);
    let w = Windows::on(&matrix, s_ahb);
    let board = Board {
        cpu,
        hclk,
        flash,
        lock: w.lock,
        locked: w.locked,
        attr_step: w.attr_step,
        attred: w.attred,
        timed_step: w.timed_step,
        timed: w.timed,
        ruled: w.ruled,
        open: w.open,
        nested: w.nested,
        nested_plain: w.nested_plain,
        viewed: w.viewed,
        ticker: w.ticker,
        slow: w.slow,
        asking: w.asking,
        matrix,
    };
    options.profiler(Recorder::counting());
    Machine::build_with(&board, options).unwrap()
}

/// The board, with every image kind on.
fn board() -> Machine {
    board_with(BuildOptions::new())
}

/// A word access of the CPU at `addr` (a store of `data`, if any) with privilege `privileged`, issued as
/// `CoreBench::access` issues it: `System::access`, on the places of S-AHB.
fn cpu_access(
    m: &mut Machine,
    addr: u32,
    data: Option<u32>,
    privileged: bool,
) -> Result<u32, BusError> {
    m.with_cx(|sys, cx| {
        let req = Request::new(
            addr,
            Size::Word,
            data,
            sys.now(),
            Attrs::software(privileged),
        );
        sys.access(cx, &req)
    })
}

/// The kind bits of the image entry of the word at `addr` (of its store entry if `store`), 0 for a word without
/// that entry.
fn kind(m: &Machine, addr: u32, store: bool) -> u8 {
    let plain = |name: &str| m.find::<Plain>(name).unwrap().slot().index();
    let windows = [
        (LOCKED, plain("locked")),
        (LOCK, m.find::<Lock>("lock").unwrap().slot().index()),
        (ATTRED, plain("attred")),
        (TIMED, plain("timed")),
        (RULED, m.find::<Ruled>("ruled").unwrap().slot().index()),
        (OPEN, plain("open")),
        (NESTED, plain("nested_plain")),
        (VIEWED, m.find::<Viewed>("viewed").unwrap().slot().index()),
        (TICKER, m.find::<Ticker>("ticker").unwrap().slot().index()),
        (SLOW, m.find::<Slow>("slow").unwrap().slot().index()),
        (ASKING, m.find::<Asking>("asking").unwrap().slot().index()),
    ];
    let (base, slot) = *windows
        .iter()
        .find(|(base, _)| addr & !0x3FF == *base)
        .unwrap();
    let offset = addr - base;
    let images = &m.sys.sh.state.book.cache.images;
    let id = if store {
        images.store(slot, addr, offset)
    } else {
        images.view(slot, addr, offset)
    };
    id.map_or(0, |id| images.kinds(id))
}

/// The rule's runs so far.
fn rule_runs() -> u32 {
    RULE_RUNS.with(Cell::get)
}

/// `a_machine_rule_is_memoized_per_attribute_value`: on a built machine's window target, the walk keeps the rule's
/// whole hide and its refusal per attribute value and the cells the rule read, and the window runs no rule again: a
/// repeated unprivileged read of `SEC` runs the rule once while it hides `SEC`, a privileged read walks again (another
/// attribute value) and is allowed, a change of `MODE` (a cell the rule read) makes the next unprivileged read walk
/// again, and the refusal then holds without another run.
#[test]
fn a_machine_rule_is_memoized_per_attribute_value() {
    let mut m = board();
    assert_eq!(cpu_access(&mut m, SEC, Some(0x55), true), Ok(0));
    let before = rule_runs();
    let hidden = [0, 1].map(|_| cpu_access(&mut m, SEC, None, false));
    assert_eq!(hidden, [Ok(0), Ok(0)], "hidden");
    assert_eq!(rule_runs() - before, 1, "one run for both: the walk's");
    assert_eq!(cpu_access(&mut m, SEC, None, true), Ok(0x55), "allowed");
    assert_eq!(cpu_access(&mut m, RULED, Some(2), true), Ok(0));
    let before = rule_runs();
    let refused = [0, 1].map(|_| cpu_access(&mut m, SEC, None, false));
    assert_eq!(refused, [Err(BusError::Denied); 2], "refused");
    assert_eq!(rule_runs() - before, 1, "one run for both: the walk's");
}

/// `a_rule_reading_a_cell_decides_the_next_access_again` (Q30 (a)): through a place, the rule that reads `MODE` turns
/// from `Hide` to `Allow`, from `Allow` to `Hide`, and to a refusal when `MODE` changes between two unprivileged
/// accesses at the same attributes.
#[test]
fn a_rule_reading_a_cell_decides_the_next_access_again() {
    let mut m = board();
    assert_eq!(cpu_access(&mut m, SEC, Some(0x55), true), Ok(0));
    let user = |m: &mut Machine, mode: u32| {
        assert_eq!(cpu_access(m, RULED, Some(mode), true), Ok(0));
        [0, 1].map(|_| cpu_access(m, SEC, None, false))
    };
    assert_eq!(user(&mut m, 0), [Ok(0); 2], "hidden");
    assert_eq!(user(&mut m, 1), [Ok(0x55); 2], "hide to allow");
    assert_eq!(user(&mut m, 0), [Ok(0); 2], "allow to hide");
    assert_eq!(user(&mut m, 2), [Err(BusError::Denied); 2], "refused");
}

/// `a_place_that_read_an_attribute_gives_no_image_kind` (`DV4-attr-place-no-kind`): a word whose place's step read
/// the access's attributes keeps no image kind, and neither does a word under a rule, whose verdict reads them; a
/// control word whose place read none gets its load kind. The step's own answer differs by the attributes: an
/// unprivileged load is refused. In a run, the image serves the control word's loads after the first, and each load
/// of the other word reaches the model.
#[test]
fn a_place_that_read_an_attribute_gives_no_image_kind() {
    let mut m = board();
    for addr in [ATTRED, SEC, OPEN] {
        assert_eq!(cpu_access(&mut m, addr, None, true), Ok(0));
    }
    let kinds = [ATTRED, SEC, OPEN].map(|addr| kind(&m, addr, false));
    assert_eq!(
        kinds,
        [0, 0, KIND_LOAD],
        "the attribute's, the rule's, the control's"
    );
    let user = cpu_access(&mut m, ATTRED, None, false);
    assert_eq!(user, Err(BusError::Denied), "another attribute value");
    let mmio = |addr: u32| {
        let mut m = board();
        load(&mut m, &ten_loads(addr));
        m.run_for(SimDuration::from_ps(1_000_000_000)).unwrap();
        m.sys.sh.state.book.cache.counts.get(Counter::Mmio)
    };
    assert_eq!(mmio(OPEN + 4), 1, "the first load teaches the kind");
    assert_eq!(mmio(ATTRED + 4), 10, "every load reaches the model");
}

/// `a_place_with_an_expiry_gives_no_image_kind` (4.10b1f): the place of a load behind `TimedStep`, whose walk read a
/// timeline, gives the word no image kind: its loads go through the place's serve-time check, so after `LATE` the
/// next load gets `TimedStep`'s own answer. The place of a load behind `Lock`, whose step reads a cell and no
/// timeline, gives its word the load kind.
#[test]
fn a_place_with_an_expiry_gives_no_image_kind() {
    let mut m = board();
    assert_eq!(cpu_access(&mut m, TIMED, None, true), Ok(0));
    assert_eq!(cpu_access(&mut m, LOCKED, None, true), Ok(0));
    let kinds = [TIMED, LOCKED].map(|addr| kind(&m, addr, false));
    assert_eq!(kinds, [0, KIND_LOAD], "the timed place's, the control's");
    load(&mut m, &image(&[0xE7FE]));
    m.run_for(SimDuration::from_ps(LATE + 1_000_000)).unwrap();
    assert_eq!(
        cpu_access(&mut m, TIMED, None, true),
        Ok(timed_step::LATE_VALUE),
        "the serve-time check"
    );
}

/// `a_cell_change_ends_a_place_s_kind_at_once`: the load kind of a word behind `Lock`, whose place read `Lock`'s cell
/// and no attribute, ends at the store that changes the cell, before the next access; the next load walks again and
/// gets `Lock`'s refusal.
#[test]
fn a_cell_change_ends_a_place_s_kind_at_once() {
    let mut m = board();
    assert_eq!(cpu_access(&mut m, LOCKED, None, true), Ok(0));
    assert_eq!(kind(&m, LOCKED, false), KIND_LOAD);
    assert_eq!(cpu_access(&mut m, LOCK, Some(1), true), Ok(0));
    assert_eq!(kind(&m, LOCKED, false), 0, "ended at the flip");
    assert_eq!(
        cpu_access(&mut m, LOCKED, None, true),
        Err(BusError::Denied)
    );
    assert_eq!(kind(&m, LOCKED, false), 0, "a refusal teaches nothing");
}

/// `a_store_direct_word_turns_into_a_call` (a store-direct word turns into a call once a reader comes): the place of a
/// word store gives the word its store kind while no one reads the word's cell, and the kind ends once a reader
/// comes. `Lock`'s `REG`, a
/// `#[model]` middleware's own word, loses its kind at the first walk of a place behind `Lock`, whose step reads it;
/// `Ruled`'s `MODE` loses its kind at the first walk of `SEC`, whose rule alone reads it. A store kind set again is
/// not set while the reader stays.
#[test]
fn a_store_direct_word_turns_into_a_call() {
    let mut m = board();
    assert_eq!(cpu_access(&mut m, LOCK, Some(0), true), Ok(0));
    assert_eq!(cpu_access(&mut m, RULED, Some(1), true), Ok(0));
    let kinds = [LOCK, RULED].map(|addr| kind(&m, addr, true));
    assert_eq!(kinds, [KIND_STORE; 2], "no reader yet");
    assert_eq!(cpu_access(&mut m, LOCKED, None, true), Ok(0));
    assert_eq!(cpu_access(&mut m, SEC, None, false), Ok(0));
    let kinds = [LOCK, RULED].map(|addr| kind(&m, addr, true));
    assert_eq!(kinds, [0; 2], "the step's read, the rule's read");
    assert_eq!(cpu_access(&mut m, LOCK, Some(0), true), Ok(0));
    assert_eq!(kind(&m, LOCK, true), 0, "the reader stays");
}

/// A place teaches no kind where load kinds are off, for a sub-word access, or at an offset without a register; a
/// word that has its kind keeps it at the next access of its place.
#[test]
fn a_place_teaches_no_kind_where_the_image_or_the_access_can_t_take_one() {
    let mut options = BuildOptions::new();
    options.image_off(ImageKind::Load);
    let mut m = board_with(options);
    assert_eq!(cpu_access(&mut m, OPEN, None, true), Ok(0));
    assert_eq!(kind(&m, OPEN, false), 0, "load kinds off");
    let mut m = board();
    let byte = m.with_cx(|sys, cx| {
        let req = Request::new(OPEN, Size::Byte, None, sys.now(), Attrs::software(true));
        sys.access(cx, &req)
    });
    assert_eq!(byte, Ok(0));
    assert_eq!(kind(&m, OPEN, false), 0, "a byte");
    assert_eq!(cpu_access(&mut m, OPEN + 0x10, None, true), Ok(0));
    assert_eq!(kind(&m, OPEN + 0x10, false), 0, "no register");
    let twice = [0, 1].map(|_| {
        assert_eq!(cpu_access(&mut m, OPEN, None, true), Ok(0));
        kind(&m, OPEN, false)
    });
    assert_eq!(twice, [KIND_LOAD; 2], "kept");
}

/// A tapped window's word gets no kind: the image would serve the access past the tap. A failed try waits as a
/// routed one does: once the tap goes, the next access doesn't try again (a wait of 1), the one after does. A tap
/// added on a word with its kind ends the kind at once (the try read the Watch's cell).
#[test]
fn a_tap_holds_a_kind_back_and_a_failed_try_waits() {
    let mut m = board();
    let tap = Tap {
        range: OPEN..OPEN + 4,
        interest: Interest::Accesses,
        master: None,
    };
    let added = m.add_tap(tap.clone());
    assert_eq!(cpu_access(&mut m, OPEN, None, true), Ok(0));
    assert_eq!(kind(&m, OPEN, false), 0, "tapped");
    assert!(m.remove_tap(added));
    let paced = [0, 1].map(|_| {
        assert_eq!(cpu_access(&mut m, OPEN, None, true), Ok(0));
        kind(&m, OPEN, false)
    });
    assert_eq!(paced, [0, KIND_LOAD], "the wait, then the try");
    m.add_tap(tap);
    assert_eq!(kind(&m, OPEN, false), 0, "a new tap ends the kind");
}

/// A word whose window's slot is out of the table (its own handler runs) gets no kind: the register-policy layer
/// refuses the access.
#[test]
fn a_slot_out_of_the_table_teaches_no_kind() {
    let mut m = board();
    let s = m.find::<Plain>("open").unwrap().slot().index() as usize;
    let out = m.with_cx(|sys, cx| {
        let slot = crate::host::take_slot(&mut sys.sh, s);
        let req = Request::new(OPEN, Size::Word, None, sys.now(), Attrs::software(true));
        let read = sys.access(cx, &req);
        sys.sh.slots[s - 1] = slot;
        read
    });
    assert_eq!(out, Err(BusError::Denied));
    assert_eq!(kind(&m, OPEN, false), 0, "out of the table");
}

/// A word whose place read a cell the visit can't reach (`CellId::NONE`) gets no kind: no reader can be listed on
/// the cell, so the chains keep no such place.
#[test]
fn a_place_that_read_a_cell_without_an_id_gives_no_image_kind() {
    let mut m = board();
    assert_eq!(cpu_access(&mut m, NESTED, None, true), Ok(0));
    assert_eq!(kind(&m, NESTED, false), 0);
    let inner = nested::Inner(sim_periph::State::new(true));
    assert_eq!(
        inner.clone(),
        inner,
        "the cell in the cell, as the model keeps it"
    );
}

/// The machine's MMIO accesses so far.
fn mmio(m: &Machine) -> u64 {
    m.sys.sh.state.book.cache.counts.get(Counter::Mmio)
}

/// `a_place_gives_a_view_s_kind`: the word of `Viewed`'s `SEEN`, whose register has a `&self` read method, reached
/// through a place that read no attribute, gets the view of its memo once the memo is green and settled: in a run of
/// 100 loads, the later ones are served by the image and reach no model, and each gives `DATA` + 1. A store of
/// `DATA`, a cell the view read, ends the view at once.
#[test]
fn a_place_gives_a_view_s_kind() {
    let mut m = board();
    assert_eq!(cpu_access(&mut m, VIEWED, Some(4), true), Ok(0));
    load(&mut m, &warm_up(SEEN, &[]));
    m.run_for(SimDuration::from_ps(1_000_000_000)).unwrap();
    assert_eq!(kind(&m, SEEN, false), KIND_LOAD, "the view");
    assert!(mmio(&m) < 100, "the image served the later loads");
    assert_eq!(m.core::<CortexM>().unwrap().registers().r[0], 5);
    assert_eq!(cpu_access(&mut m, VIEWED, Some(8), true), Ok(0));
    assert_eq!(kind(&m, SEEN, false), 0, "ended at the store");
}

/// The program at 0x40 that loads the word at `addr` 100 times, then runs `then`, then spins: `ldr r1, =addr;
/// movs r2, #100; ldr r0, [r1]; subs r2, #1; bne .-4`, `then`, `b .`, with the literal after it (`then` holds 24
/// halfwords at most, so the literal is at 0x7C at the latest).
fn warm_up(addr: u32, then: &[u16]) -> Vec<u16> {
    let end = 0x40 + 2 * (6 + then.len());
    let literal = (end + 3) & !3;
    let pc = 0x44;
    let ldr = 0x4900 | u16::try_from((literal - pc) / 4).unwrap();
    let mut program = vec![ldr, 0x2264, 0x6808, 0x3A01, 0xD1FC];
    program.extend_from_slice(then);
    program.push(0xE7FE);
    program.resize((literal - 0x40) / 2, 0);
    program.extend([(addr & 0xFFFF) as u16, (addr >> 16) as u16]);
    image(&program)
}

/// After 100 loads of `Ticker`'s `TICKS` ([`warm_up`]), the registers `r2` to `r7`, into each of which a run of `m`
/// loads `TICKS` in turn with a different delay after each load, and the MMIO accesses of the run.
fn tick_sweep(m: &mut Machine) -> ([u32; 6], u64) {
    // Per register `ldr rX, [r1]; movs r0, #n; subs r0, #1; bne .-2`.
    let mut sweep = Vec::new();
    for (reg, delay) in (2..8).zip([3, 17, 40, 1, 99, 7]) {
        sweep.extend([0x6808 | reg, 0x2000 | delay, 0x3801, 0xD1FD]);
    }
    load(m, &warm_up(TICKER, &sweep));
    let before = mmio(m);
    m.run_for(SimDuration::from_ps(10_000_000_000)).unwrap();
    let r = m.core::<CortexM>().unwrap().registers().r;
    ([r[2], r[3], r[4], r[5], r[6], r[7]], mmio(m) - before)
}

/// `a_place_gives_a_formula_s_kind`: the word of `Ticker`'s `TICKS`, a counter like TIM's `CNT`, reached through a
/// place that read no attribute, gets its counter's formula once the memo is green and settled; the image then
/// computes the later loads (they reach no model), among them a sweep of six at different instants, each equal to
/// the model call: the same run on a machine with formulas off, whose every load reaches the model.
#[test]
fn a_place_gives_a_formula_s_kind() {
    let mut m = board();
    let (served, reached) = tick_sweep(&mut m);
    assert_eq!(kind(&m, TICKER, false), KIND_FORMULA, "the formula");
    let mut options = BuildOptions::new();
    options.image_off(ImageKind::Formula);
    let mut called = board_with(options);
    let (model, all) = tick_sweep(&mut called);
    assert_eq!(all, 106, "with formulas off every load reached the model");
    assert!(
        reached < 100,
        "the image computed the later loads: {reached}"
    );
    assert_eq!(served, model, "the formula is the model call");
    assert!(
        served.windows(2).all(|w| w[0] < w[1]),
        "a sweep: {served:?}"
    );
}

/// A timed view from a place, of `Slow`'s `TICKS` (edges every 0.7 ms as a timeline), ends the run that made it
/// when it expires by the run's deadline, as a routed one does, so the next run's budget ends at its expiry and the
/// view ends there: in a run of 5 ms that loads `TICKS` in a loop, every load gives the count the model gives (their
/// sum is the one of a machine with views off), and the image served most loads.
#[test]
fn a_timed_view_from_a_place_ends_its_run() {
    // `ldr r1, =SLOW; L: ldr r0, [r1]; adds r4, r4, r0; b L` with the literal at 0x48: r4 sums every load.
    let program = [
        0x4901,
        0x6808,
        0x1824,
        0xE7FC,
        (SLOW & 0xFFFF) as u16,
        (SLOW >> 16) as u16,
    ];
    let count = |mut m: Machine| {
        load(&mut m, &image(&program));
        m.run_for(SimDuration::from_ps(5_000_000_000)).unwrap();
        (m.core::<CortexM>().unwrap().registers().r[4], mmio(&m))
    };
    let (viewed, reached) = count(board());
    let mut options = BuildOptions::new();
    options.image_off(ImageKind::View);
    let (model, all) = count(board_with(options));
    assert_eq!(viewed, model, "the sum of every load");
    assert!(viewed > 1_000, "the clock ran: {viewed}");
    assert!(
        reached * 2 < all,
        "the image served most loads: {reached} of {all}"
    );
}

/// A direct memo gives no view and no formula from a place, and stops its word's tries until a restore:
/// `Asking`'s `AT` and `CNT`, whose read methods read the access, keep no kind over 100 loads each, and
/// every load reaches the model.
#[test]
fn a_direct_memo_gives_no_view_and_no_formula_from_a_place() {
    for addr in [ASKING, ASKING + 4] {
        let mut m = board();
        load(&mut m, &warm_up(addr, &[]));
        m.run_for(SimDuration::from_ps(1_000_000_000)).unwrap();
        assert_eq!(kind(&m, addr, false), 0, "{addr:#x}: no kind");
        assert_eq!(mmio(&m), 100, "{addr:#x}: every load reached the model");
    }
}

/// A slow-path access in a run whose budget an older timed view caps doesn't end its block: only a view the access
/// made does (`System::view` for a place). `Slow`'s view, made before the run, caps its
/// budget at its expiry; a load of the `Open` word in the run, which makes no view, ends no block.
#[test]
fn an_older_timed_view_ends_no_block() {
    let mut m = board();
    let loads = (0..200).take_while(|_| {
        assert_eq!(cpu_access(&mut m, SLOW, None, true), Ok(0));
        kind(&m, SLOW, false) == 0
    });
    assert!(loads.count() < 199, "the view, before the run");
    let expiry = m.sys.sh.state.book.cache.images.earliest().unwrap();
    let access = |addr| crate::system::CpuAccess {
        addr,
        size: Size::Word,
        data: None,
        privileged: true,
        kind: sim_types::AccessKind::Data,
        at: 5,
    };
    let ends = m.with_cx(|sys, cx| {
        sys.begin_run(expiry, 1_000);
        // A run starts with `Book::changed` clear (the run loop takes it).
        sys.sh.state.book.changed = false;
        sys.cpu_access::<crate::profiling::NoopHooks>(cx, access(OPEN))
    });
    assert_eq!(ends, (Ok(0), false), "an older view ends no block");
}

/// `DHCSR`, `DCRSR` and `DCRDR` [DDI0553 rB.z §D1.2.34 p.1513] [DDI0553 rB.z §D1.2.39 p.1531], and
/// `DCRSR.REGWnR`.
const DHCSR: u32 = 0xE000_EDF0;
const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;
const REGWNR: u32 = 1 << 16;

/// A debugger's word access at `addr` (a read, or a write of `value`).
fn debug(m: &mut Machine, addr: u32, value: Option<u32>) -> u32 {
    m.with_cx(|sys, cx| sys.debug(cx, (addr, Size::Word), value))
        .unwrap()
}

/// A step ends every timed view before the core acts, as a step may access later than its start: `Slow`'s view,
/// made before the core halts and expiring at its next edge 0.7 ms later, stays through the halt, and ends at a
/// halting step of a `nop` (`DHCSR` with `C_STEP` set and `C_HALT` clear [DDI0553 rB.z §D1.2.34 p.1513]).
#[test]
fn a_step_ends_every_timed_view() {
    let mut m = board();
    load(&mut m, &image(&[0xBF00, 0xBF00, 0xE7FE]));
    let loads = (0..200).take_while(|_| {
        assert_eq!(cpu_access(&mut m, SLOW, None, true), Ok(0));
        kind(&m, SLOW, false) == 0
    });
    assert!(loads.count() < 199, "the view, before the halt");
    let us = SimDuration::from_ps(100_000_000);
    debug(&mut m, DHCSR, Some(0xA05F_0003));
    assert_eq!(m.run_for(us).unwrap(), crate::Exit::Halted);
    assert_ne!(kind(&m, SLOW, false), 0, "halted: the view stays");
    for (reg, value) in [(15, FLASH + 0x40), (16, 0x0100_0000)] {
        debug(&mut m, DCRDR, Some(value));
        debug(&mut m, DCRSR, Some(REGWNR | reg));
    }
    debug(&mut m, DHCSR, Some(0xA05F_0005));
    assert_eq!(m.run_for(us).unwrap(), crate::Exit::Halted);
    debug(&mut m, DCRSR, Some(15));
    assert_eq!(debug(&mut m, DCRDR, None), FLASH + 0x42, "one nop ran");
    assert_eq!(kind(&m, SLOW, false), 0, "the step ended the view");
}

/// `m` with `code` at the flash: the halfwords from the flash's base, the vector table first (the core boots from
/// the flash, [`CortexMSpec::CORTEX_M33`]).
fn load(m: &mut Machine, code: &[u16]) {
    let bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    assert!(m.write_memory(FLASH, &bytes));
}

/// The code `program` at offset 0x40 of the flash behind a vector table: the reset at 0x40.
fn image(program: &[u16]) -> Vec<u16> {
    let mut halves = vec![0; 0x20];
    let reset = FLASH + 0x41;
    halves[2] = (reset & 0xFFFF) as u16;
    halves[3] = (reset >> 16) as u16;
    halves.extend_from_slice(program);
    halves
}

/// The program at 0x40 that loads the word at `addr` ten times in a loop, then spins: `ldr r1, =addr; movs r2, #10;
/// ldr r0, [r1]; subs r2, #1; bne .-4; b .` with the literal at 0x4C.
fn ten_loads(addr: u32) -> Vec<u16> {
    let (lo, hi) = ((addr & 0xFFFF) as u16, (addr >> 16) as u16);
    image(&[0x4902, 0x220A, 0x6808, 0x3A01, 0xD1FC, 0xE7FE, lo, hi])
}
