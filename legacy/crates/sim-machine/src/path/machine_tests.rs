//! A built machine answers a master port through its chains: a memory target from guest memory after the deferred
//! writers' catch-up, a window target behind its register-policy layer, and its access rules, a
//! pure step that refuses while its cell is set, and an acting step that runs as a handler of its slot, at the
//! master's instant. A place lasts until a cell its walk read changes (the flip marks it, and the next access
//! drops it first), or until the next change of a timeline value a step or a rule read, and a restore empties every
//! place.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::__private::Parts;
use sim_periph::access::{BusError, MasterPort, Neutral, NeutralAttrs, Request};
use sim_periph::model::{Description, Reply};
use sim_periph::{Freq, Instant, Size, Warning};
use sim_periph_generic::FixedClock;
use sim_types::track::{Row, Table};

use super::Targeted;
use crate::{BuildError, BusMatrix, BusTarget, Composite, Machine, Memory, MemoryBlock};

macro_rules! latch_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { LO @ 0:16 rw; HI @ 16:16 rw; }
        } }
    };
}

/// A latch: one register that keeps what the bus writes; its high half is hidden from unprivileged software.
#[sim_regs_macro::model(regs = latch_regs)]
pub mod latch {
    use sim_periph::BusError;
    use sim_periph::access::{NeutralAttrs, RegisterAccess};

    /// The latch.
    pub struct Latch {}

    struct Model {}

    impl Model {
        #[access(DATA.HI)]
        fn privileged_high(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            if attrs.is_privileged() {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Hide
            }
        }
    }
}

/// One read-write word at 0x0.
macro_rules! word_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A guard: pure middleware that refuses every access while its `REG` is not 0.
#[sim_regs_macro::model(regs = word_regs)]
pub mod guard {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;
    use sim_periph::{BusError, FieldWrite, State};

    /// The guard.
    pub struct Guard {}

    struct Model {
        on: State<u32>,
    }

    impl Model {
        #[write(REG.V)]
        fn set(&mut self, req: FieldWrite<GuardReg, u32>) {
            *self.on = req.written();
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            if *self.on == 0 {
                Route::pass()
            } else {
                Route::answer(Reply::err(BusError::Denied))
            }
        }
    }
}

/// A counter: acting middleware that counts the accesses through it and keeps whether the last one came at or after
/// [`LATE`] (a timeline's value at its instant); it warns on each while its `REG` is not 0.
#[sim_regs_macro::model(regs = word_regs)]
pub mod counter {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;
    use sim_periph::time::Step;
    use sim_periph::{FieldWrite, Instant, State};

    /// The counter.
    pub struct Counter {}

    struct Model {
        count: State<u32>,
        late: State<bool>,
        warns: State<u32>,
    }

    impl Model {
        #[write(REG.V)]
        fn set(&mut self, req: FieldWrite<CounterReg, u32>) {
            *self.warns = req.written();
        }

        /// The accesses counted so far.
        pub(crate) fn count(&self) -> u32 {
            *self.count
        }

        /// Whether the last access counted came at or after `LATE`.
        pub(crate) fn late(&self) -> bool {
            *self.late
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
        ) -> Route<Neutral> {
            *self.count += 1;
            let late =
                Step::now(false).then_at(Instant::from_ps(crate::path::machine::tests::LATE), true);
            *self.late = fx.value(&late);
            if *self.warns != 0 {
                fx.warn(crate::path::machine::tests::WARNING);
            }
            Route::pass()
        }
    }
}

/// A deferred writer: a write of `REG` other than 0 covers the first 16 bytes of [`PLAIN_RAM`] as a destination; it
/// counts its catch-ups. Its master port is an input of the board's matrix, which leads it to `PLAIN_RAM` through a
/// list with no step: a deferred writer covers only bytes all its ports lead there (`MachineRegisterHost::led`).
#[sim_regs_macro::model(regs = word_regs)]
pub mod writer {
    use sim_periph::middleware::MasterPorts;
    use sim_periph::{Bus, CatchUpRequest, Covered, Deferral, FieldWrite, State};

    /// The writer.
    pub struct Writer {}

    struct Model {
        deferral: Deferral,
        ups: State<u32>,
    }

    impl Model {
        #[write(REG.V)]
        fn cover(&mut self, req: FieldWrite<WriterReg, u32>) {
            if req.written() != 0 {
                let ram = crate::path::machine::tests::PLAIN_RAM;
                self.deferral.cover([Covered::destination(ram..ram + 16)]);
            }
        }

        #[catch_up]
        fn catch_up(&mut self, _: CatchUpRequest, _: &mut dyn Bus) {
            *self.ups += 1;
        }

        /// The catch-ups so far.
        pub(crate) fn ups(&self) -> u32 {
            *self.ups
        }
    }

    impl MasterPorts for Model {
        type Port = ();
    }
}

/// Pure middleware that reads a cell in a cell: a cell the visit of its model can't reach, so it has no id.
#[sim_regs_macro::model(regs = word_regs)]
pub mod nested {
    use sim_periph::State;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The nested reader.
    pub struct Nested {}

    /// A cell in a cell.
    #[derive(Debug, serde::Serialize, serde::Deserialize)]
    pub(crate) struct Inner(State<bool>);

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

/// A model without registers.
#[sim_regs_macro::model]
pub mod bare {
    /// The bare model.
    pub struct Bare {}

    struct Model {}
}

/// A plain word: storage only, so its image takes kinds.
#[sim_regs_macro::model(regs = word_regs)]
pub mod plain {
    /// The plain word.
    pub struct Plain {}

    struct Model {}
}

/// A master with one port.
#[sim_regs_macro::model]
pub mod dev {
    use sim_periph::middleware::MasterPorts;

    /// The master.
    pub struct Dev {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = ();
    }
}

/// Middleware that writes no cell, so it acts nowhere: its request step refuses every access once a timeline says
/// shut, from [`SHUT_AT`], and passes before; it counts its runs outside its model ([`WALKS`]): a count in a cell
/// would make it act.
#[sim_regs_macro::model]
pub mod shut {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::Step;
    use sim_periph::{BusError, Instant};

    /// The shutter.
    pub struct Shut {}

    struct Model {}

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
        ) -> Route<Neutral> {
            crate::path::machine::tests::walked();
            let at = Instant::from_ps(crate::path::machine::tests::SHUT_AT);
            if fx.value(&Step::now(false).then_at(at, true)) {
                Route::answer(Reply::err(BusError::Denied))
            } else {
                Route::pass()
            }
        }
    }
}

/// Middleware that writes no cell, so it acts nowhere: its request step reads a clock of 1 µs edges and passes; it
/// counts its runs outside its model ([`WALKS`]).
#[sim_regs_macro::model]
pub mod ticker {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;
    use sim_periph::time::Clock;
    use sim_periph::time::check::anchor;

    /// The ticker.
    pub struct Ticker {}

    struct Model {}

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
        ) -> Route<Neutral> {
            crate::path::machine::tests::walked();
            let _ = fx.value(&anchor(Clock::root().divide(1_000_000)));
            Route::pass()
        }
    }
}

thread_local! {
    /// The runs of the request steps of [`Shut`] and [`Ticker`] on this thread: a count outside their models' cells.
    static WALKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The runs of [`Strict`]'s rule on this thread.
    static STRICT_RUNS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The runs of [`Strict`]'s rule on this thread so far.
fn strict_runs() -> u32 {
    STRICT_RUNS.with(std::cell::Cell::get)
}

/// Counts a run of a request step of [`Shut`] or [`Ticker`].
fn walked() {
    WALKS.with(|w| w.set(w.get() + 1));
}

/// A word with an access check that refuses a nonsecure access (`Denied`) and a rule that refuses an unprivileged one
/// (`BadAccess`): the check, then the rule decide.
#[sim_regs_macro::model(regs = word_regs, check = Model::check)]
pub mod strict {
    use sim_periph::access::{NeutralAttrs, RegisterAccess};
    use sim_periph::regs::{AccessDir, RegId};
    use sim_periph::{Attrs, BusError};
    use sim_types::mem::Domain;

    /// The strict word.
    pub struct Strict {}

    struct Model;

    impl Model {
        /// Secure accesses only, and none while the word holds [`super::STRICT_LOCKED`]: a check that reads a cell.
        fn check(&self, _: Option<RegId>, attrs: Attrs, _: AccessDir) -> Result<(), BusError> {
            if attrs.security == Domain(0) && *self.reg.v != super::STRICT_LOCKED {
                Ok(())
            } else {
                Err(BusError::Denied)
            }
        }

        /// Privileged accesses only; each run counts in [`super::STRICT_RUNS`].
        #[access(REG)]
        fn privileged(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            super::STRICT_RUNS.with(|runs| runs.set(runs.get() + 1));
            if attrs.is_privileged() {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Refuse(BusError::BadAccess)
            }
        }
    }
}

/// The runs of the request steps of [`Shut`] and [`Ticker`] on this thread so far.
fn walks() -> u32 {
    WALKS.with(std::cell::Cell::get)
}

use bare::Bare;
use counter::Counter;
use dev::Dev;
use guard::Guard;
use latch::Latch;
use nested::Nested;
use plain::Plain;
use shut::Shut;
use strict::Strict;
use ticker::Ticker;
use writer::Writer;

/// The instant, in ps, from which the counter's accesses are late.
const LATE: u64 = 5_000;

/// The counter's warning.
const WARNING: Warning = Warning::Unmapped { offset: 7 };

const SRAM: u32 = 0x2000_0000;
/// RAM behind no middleware, which the writer covers.
const PLAIN_RAM: u32 = 0x2001_0000;
const FLASH: u32 = 0x0;
const LATCH: u32 = 0x4000_0000;
const GUARD: u32 = 0x4000_1000;
const COUNTER: u32 = 0x4000_2000;
const WRITER: u32 = 0x4000_6000;
/// The latch behind the counter.
const COUNTED: u32 = 0x4000_7000;
/// The shield, a second guard, in front of the flash.
const SHIELD: u32 = 0x4000_8000;
/// The latch behind the nested reader.
const NESTED: u32 = 0x4000_9000;
/// The page behind the shutter.
const SHUT: u32 = 0x4000_A000;
/// The page behind the ticker.
const TICKER: u32 = 0x4000_B000;
/// The strict word.
const STRICT: u32 = 0x4000_C000;
/// The value of the strict word that makes its check refuse every access.
const STRICT_LOCKED: u32 = 0xDEAD;

/// 1 µs in ps.
const US: u64 = 1_000_000;

/// The instant, in ps, from which the shutter refuses: 1 µs.
const SHUT_AT: u64 = US;

/// The board: a core and a master on a bus matrix with outputs to every memory and window: the SRAM behind the
/// counter, the flash behind the shield, the latch behind the guard and, at [`COUNTED`], behind the counter and, at
/// [`NESTED`], behind the nested reader; a page of RAM behind the shutter at [`SHUT`], and one behind the ticker at
/// [`TICKER`].
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    sram: MemoryBlock,
    plain: MemoryBlock,
    flash: MemoryBlock,
    latch: Latch,
    guard: Guard,
    shield: Guard,
    nested: Nested,
    counter: Counter,
    writer: Writer,
    shut: Shut,
    shut_page: MemoryBlock,
    ticker: Ticker,
    tick_page: MemoryBlock,
    strict: Strict,
    dev: Dev,
    matrix: BusMatrix,
}

/// A core on a 1 MHz clock, both of its ports inputs of `matrix`.
fn core(matrix: &BusMatrix) -> (CortexM, FixedClock) {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    matrix.input(cpu.port(CorePort::CAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    (cpu, hclk)
}

/// `d` at an output of `matrix` over its word at `at`.
fn at_output<D: Description + BusTarget>(d: &D, matrix: &BusMatrix, at: u32) {
    matrix.output(at..at + 4).to(d);
}

/// `latch` at three outputs of `matrix`: behind the guard at [`LATCH`], behind the counter at [`COUNTED`], and
/// behind the nested reader at [`NESTED`].
fn latch_outputs(
    latch: &Latch,
    matrix: &BusMatrix,
    (guard, counter, nested): (&Guard, &Counter, &Nested),
) {
    matrix
        .output(LATCH..LATCH + 4)
        .with(guard.middleware())
        .to(latch);
    matrix
        .output(COUNTED..COUNTED + 4)
        .with(counter.middleware())
        .to(latch);
    matrix
        .output(NESTED..NESTED + 4)
        .with(nested.middleware())
        .to(latch);
}

/// Two pages of RAM that only outputs of `matrix` place: behind the shutter at [`SHUT`] and behind the ticker at
/// [`TICKER`].
fn timeline_outputs(matrix: &BusMatrix, (shut, ticker): (&Shut, &Ticker)) -> [MemoryBlock; 2] {
    let pages = [(); 2].map(|()| MemoryBlock::new(Memory::ram(0x1000)));
    matrix
        .output(SHUT..SHUT + 0x1000)
        .with(shut.middleware())
        .to(&pages[0]);
    matrix
        .output(TICKER..TICKER + 0x1000)
        .with(ticker.middleware())
        .to(&pages[1]);
    pages
}

/// The board built, and the master port of `dev`.
fn board() -> (Machine, MasterPort) {
    let matrix = BusMatrix::new();
    let (cpu, hclk) = core(&matrix);
    let sram = MemoryBlock::new(Memory::ram(0x1000));
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let (latch, guard, counter) = (Latch::default(), Guard::default(), Counter::default());
    let (shield, nested) = (Guard::default(), Nested::default());
    let (writer, dev, strict) = (Writer::default(), Dev::default(), Strict::default());
    let (shut, ticker) = (Shut::default(), Ticker::default());
    matrix.input(dev.port(()));
    matrix.input(writer.port(()));
    let plain = MemoryBlock::new(Memory::ram(0x1000));
    matrix.output(PLAIN_RAM..PLAIN_RAM + 0x1000).to(&plain);
    matrix
        .output(SRAM..SRAM + 0x1000)
        .with(counter.middleware())
        .to(&sram);
    matrix
        .output(FLASH..FLASH + 0x1000)
        .with(shield.middleware())
        .to(&flash);
    latch_outputs(&latch, &matrix, (&guard, &counter, &nested));
    at_output(&guard, &matrix, GUARD);
    at_output(&shield, &matrix, SHIELD);
    at_output(&nested, &matrix, NESTED + 0x100);
    at_output(&counter, &matrix, COUNTER);
    at_output(&writer, &matrix, WRITER);
    at_output(&strict, &matrix, STRICT);
    let [shut_page, tick_page] = timeline_outputs(&matrix, (&shut, &ticker));
    let handle = dev.port(());
    let board = Board {
        cpu,
        hclk,
        sram,
        plain,
        flash,
        latch,
        guard,
        shield,
        nested,
        counter,
        writer,
        shut,
        shut_page,
        ticker,
        tick_page,
        strict,
        dev,
        matrix,
    };
    let machine = Machine::build(&board).unwrap();
    let port = machine.port(&handle).unwrap();
    (machine, port)
}

/// The board's master's accesses at `at`.
struct Master {
    m: Machine,
    port: MasterPort,
}

impl Master {
    /// The board, its flash holding a vector table whose reset handler loops in place.
    fn new() -> Self {
        let (mut m, port) = board();
        let idle = [SRAM + 0x1000, FLASH + 9, 0xE7FE];
        assert!(m.write_memory(FLASH, &idle.map(u32::to_le_bytes).concat()));
        Self { m, port }
    }

    /// Ends the instant of the accesses so far: the core idles for 1 µs.
    fn settle(&mut self) {
        let us = sim_periph::SimDuration::from_ns(1_000).unwrap();
        assert!(self.m.run_for(us).is_ok());
    }

    /// `req` from the master at the machine's time.
    fn access(&mut self, req: Request<Neutral>) -> Reply<u32, BusError> {
        let now = self.m.now();
        self.m.chain_access(&req.issued_by(self.port), now)
    }

    fn read(&mut self, addr: u32) -> Reply<u32, BusError> {
        self.access(Request::read(addr))
    }

    fn write(&mut self, addr: u32, data: u32) -> Reply<u32, BusError> {
        self.access(Request::write(addr, data))
    }

    /// A read of `addr` from the master at `ps`, its own instant, whatever the machine's time.
    fn read_at(&mut self, addr: u32, ps: u64) -> Reply<u32, BusError> {
        let req = Request::read(addr).issued_by(self.port);
        self.m.chain_access(&req, Instant::from_ps(ps))
    }

    /// The model of the part `name`.
    fn model<D: Description>(&self, name: &str) -> &D::Model {
        self.m.model(self.m.find::<D>(name).unwrap())
    }

    /// The slot of the part `name`.
    fn slot<D: Description>(&self, name: &str) -> usize {
        self.m.find::<D>(name).unwrap().slot().index() as usize
    }

    /// Whether a place of the master's port holds `req`.
    fn holds(&mut self, req: &Request<Neutral>) -> bool {
        let req = req.clone().issued_by(self.port);
        let port = self.port;
        self.m
            .with_chains(Instant::ZERO, |chains, _| chains.holds(port, &req))
    }

    /// Drops the places a flip marked stale, as the next access does first.
    fn take_marks(&mut self) {
        self.m.with_chains(Instant::ZERO, |chains, parts| {
            (parts.host.sh.state.book.cache).take_places(|marked| chains.drop_marked(marked));
        });
    }

    /// Writes `v` to the guard's register, and ends the instant: the flip of its cell marks the places that read it.
    fn guard(&mut self, v: u32) {
        assert_eq!(self.write(GUARD, v), Reply::ok(0));
        self.settle();
    }

    /// The warnings taken, each with its slot.
    fn warned(&mut self) -> Vec<(usize, Warning)> {
        let warned = self.m.take_warnings().kept;
        (warned.iter())
            .map(|w| (w.slot.index() as usize, w.warning))
            .collect()
    }

    /// Whether slot `s` is touched in the current instant.
    fn touched(&mut self, s: usize) -> bool {
        self.m.with_chains(Instant::ZERO, |_, parts| {
            parts.host.sh.state.book.touched.contains(s)
        })
    }

    /// The reads of the places of the master's port that hold `addr`.
    fn reads(&mut self, addr: u32) -> Vec<sim_types::track::Read> {
        let port = self.port;
        self.m
            .with_chains(Instant::ZERO, |chains, _| chains.reads(port, addr))
    }

    /// The master's `req` while slot `s` is out of the table (its own handler runs).
    fn access_with_slot_out(&mut self, s: usize, req: Request<Neutral>) -> Reply<u32, BusError> {
        let req = req.issued_by(self.port);
        self.m.with_chains(Instant::ZERO, |chains, parts| {
            let slot = crate::host::take_slot(parts.host.sh, s);
            let reply = crate::system::access_chains(chains, parts, &req)
                .into_reply()
                .unwrap();
            parts.host.sh.slots[s - 1] = slot;
            reply
        })
    }
}

#[test]
fn a_built_machine_answers_a_master_port_through_its_chain() {
    let mut x = Master::new();
    assert_eq!(x.write(LATCH, 0xAAAA_5555), Reply::ok(0));
    assert_eq!(x.read(LATCH), Reply::ok(0xAAAA_5555));
    let user = |r: Request<Neutral>| r.with_attrs(NeutralAttrs::UNPRIVILEGED);
    assert_eq!(
        x.access(user(Request::read(LATCH))),
        Reply::ok(0x5555),
        "the rule hides HI"
    );
    assert_eq!(
        x.access(user(Request::write(LATCH, 0x1111_2222))),
        Reply::ok(0)
    );
    assert_eq!(
        x.read(LATCH),
        Reply::ok(0xAAAA_2222),
        "an unprivileged write leaves HI"
    );
    assert_eq!(
        x.read(0x6000_0000),
        Reply::err(BusError::Unmapped),
        "the default slave"
    );
    let other = MasterPort::from_parts(0, 3);
    let req = Request::read(LATCH).issued_by(other);
    assert_eq!(
        x.m.chain_access(&req, Instant::ZERO),
        Reply::err(BusError::Unmapped),
        "a port no input attaches"
    );
}

#[test]
fn a_memory_target_answers_from_the_guest_memory() {
    let mut x = Master::new();
    assert_eq!(x.write(SRAM + 8, 0x1234_5678), Reply::ok(0));
    let mut bytes = [0; 4];
    assert!(x.m.read_memory(SRAM + 8, &mut bytes));
    assert_eq!(
        bytes,
        0x1234_5678_u32.to_le_bytes(),
        "guest memory holds the chain's write"
    );
    assert!(x.m.write_memory(SRAM + 0x20, &[1, 2, 3, 4]));
    let byte = Request::read(SRAM + 0x22).with_size(Size::Byte, Size::Byte.lanes_at(SRAM + 0x22));
    assert_eq!(
        x.access(byte),
        Reply::ok(3),
        "the chain sees the bytes written to guest memory"
    );
    assert!(x.m.write_memory(FLASH + 0x40, &[9, 0, 0, 0]));
    assert_eq!(x.read(FLASH + 0x40), Reply::ok(9));
    assert_eq!(
        x.write(FLASH + 0x40, 1),
        Reply::err(BusError::Denied),
        "flash takes no store"
    );
    assert_eq!(x.read(FLASH + 0x40), Reply::ok(9));
}

#[test]
fn a_chain_read_of_granted_bytes_catches_up_the_writer() {
    let mut x = Master::new();
    assert_eq!(
        x.write(WRITER, 1),
        Reply::ok(0),
        "the writer covers PLAIN_RAM's first 16 bytes"
    );
    let ups = x.model::<Writer>("writer").ups();
    let at = Instant::from_ps(10);
    let read = |a| Request::read(a).issued_by(x.port);
    let outside = x.m.chain_access(&read(PLAIN_RAM + 0x100), at);
    assert_eq!(
        (outside, x.model::<Writer>("writer").ups()),
        (Reply::ok(0), ups),
        "uncovered bytes"
    );
    let covered = x.m.chain_access(&read(PLAIN_RAM + 4), at);
    assert_eq!(
        (covered, x.model::<Writer>("writer").ups()),
        (Reply::ok(0), ups + 1),
        "the writer caught up before the read of its bytes"
    );
}

#[test]
fn an_acting_step_runs_as_a_handler_of_its_slot() {
    let mut x = Master::new();
    let s = x.slot::<Counter>("counter");
    assert_eq!(
        [x.write(COUNTED, 7), x.write(COUNTER, 1)],
        [Reply::ok(0); 2]
    );
    x.settle();
    assert!(!x.touched(s), "the instant that touched the counter ended");
    assert_eq!(x.read(COUNTED), Reply::ok(7));
    assert!(
        x.touched(s),
        "the step's effects were booked for its slot (the shared `lend` touches it first)"
    );
    assert_eq!(
        x.model::<Counter>("counter").count(),
        2,
        "each access ran the step"
    );
    let row = Table::Slot(Row::try_from(u32::try_from(s).unwrap()).unwrap());
    let reads = x.reads(COUNTED);
    assert!(
        reads.iter().any(|r| r.table == row),
        "the step's reads are under its slot's row: {reads:?}"
    );
    x.settle();
    assert_eq!(
        x.warned(),
        [(s, WARNING)],
        "its effects collected after it, as its slot's"
    );
    let out = x.access_with_slot_out(s, Request::read(COUNTED));
    let back = (x.read(COUNTED), x.model::<Counter>("counter").count());
    assert_eq!(
        (out, back),
        (Reply::err(BusError::Denied), (Reply::ok(7), 3)),
        "a slot out of the table: its step can't run; the place stays a call, so the step runs again"
    );
}

#[test]
fn a_pure_step_answers_through_a_chain() {
    let mut x = Master::new();
    assert_eq!(x.read(LATCH), Reply::ok(0), "the guard passes");
    x.guard(1);
    assert_eq!(
        x.read(LATCH),
        Reply::err(BusError::Denied),
        "the guard answers"
    );
    x.guard(0);
    assert_eq!(x.read(LATCH), Reply::ok(0), "the guard passes again");
}

#[test]
fn a_cell_change_drops_the_machine_s_places() {
    let mut x = Master::new();
    let (latch, flash) = (Request::read(LATCH), Request::read(FLASH + 0x40));
    assert!(x.m.write_memory(FLASH + 0x40, &[9, 0, 0, 0]));
    assert_eq!(
        [x.access(latch.clone()), x.access(flash.clone())],
        [Reply::ok(0), Reply::ok(9)]
    );
    x.guard(1);
    assert_eq!(x.access(flash.clone()), Reply::ok(9));
    assert_eq!(
        [x.holds(&latch), x.holds(&flash)],
        [false, true],
        "the guard's change dropped the latch's place; the flash's place read the shield's cell"
    );
}

/// The core runs first: its reset's accesses, also on the chains, come before the flip, so the next access after the
/// flip is the master's.
#[test]
fn a_flipped_place_is_dropped_before_the_next_access() {
    let mut x = Master::new();
    x.settle();
    let latch = Request::read(LATCH);
    assert_eq!(x.read(LATCH), Reply::ok(0));
    assert_eq!(x.read(LATCH), Reply::ok(0));
    assert!(x.holds(&latch), "an access before any flip drops nothing");
    x.guard(1);
    assert!(x.holds(&latch), "the flip only marks the place");
    assert_eq!(
        x.read(LATCH),
        Reply::err(BusError::Denied),
        "the next access dropped it first and walked again"
    );
    assert!(x.holds(&latch), "the walk's own place");
}

#[test]
fn a_place_that_read_a_cell_without_an_id_is_not_kept() {
    let mut x = Master::new();
    assert_eq!(x.read(NESTED), Reply::ok(0));
    assert!(
        !x.holds(&Request::read(NESTED)),
        "no reader can be listed on the nested cell"
    );
}

/// A board whose interconnect output leads to a model without registers.
#[derive(Composite)]
struct BareBoard {
    cpu: CortexM,
    hclk: FixedClock,
    bare: Bare,
    dev: Dev,
    matrix: BusMatrix,
}

#[test]
fn an_output_to_an_unresolvable_target_is_a_build_error() {
    let matrix = BusMatrix::new();
    let (cpu, hclk) = core(&matrix);
    let (bare, dev) = (Bare::default(), Dev::default());
    matrix.input(dev.port(()));
    matrix.output(LATCH..LATCH + 4).to(&bare);
    let board = BareBoard {
        cpu,
        hclk,
        bare,
        dev,
        matrix,
    };
    let built = Machine::build(&board);
    assert!(
        matches!(&built, Err(BuildError::Unmapped(name)) if name == "bare"),
        "{:?}",
        built.err()
    );
}

/// Where the tests of the targets only an output places put them, and another address.
const OUT: u32 = 0x3000_0000;
const OTHER: u32 = 0x3000_1000;

/// A board whose memory and plain word each test places: a core and a master on a bus matrix.
#[derive(Composite)]
struct OutputBoard {
    cpu: CortexM,
    hclk: FixedClock,
    sram: MemoryBlock,
    plain: Plain,
    dev: Dev,
    matrix: BusMatrix,
}

impl OutputBoard {
    /// The board, its 4 KiB memory and its plain word placed nowhere yet.
    fn new() -> Self {
        let matrix = BusMatrix::new();
        let (cpu, hclk) = core(&matrix);
        let dev = Dev::default();
        matrix.input(dev.port(()));
        Self {
            cpu,
            hclk,
            sram: MemoryBlock::new(Memory::ram(0x1000)),
            plain: Plain::default(),
            dev,
            matrix,
        }
    }

    /// The board built, with its master's accesses.
    fn build(self) -> Result<Master, BuildError> {
        let handle = self.dev.port(());
        let m = Machine::build(&self)?;
        let port = m.port(&handle).unwrap();
        Ok(Master { m, port })
    }
}

#[test]
fn a_memory_behind_only_a_bus_matrix_gets_its_region() {
    let board = OutputBoard::new();
    board.matrix.output(OUT..OUT + 0x1000).to(&board.sram);
    let mut x = board.build().unwrap();
    assert_eq!(x.write(OUT + 8, 0x1234_5678), Reply::ok(0));
    assert_eq!(x.read(OUT + 8), Reply::ok(0x1234_5678));
    let mut bytes = [0; 4];
    assert!(x.m.read_memory(OUT + 8, &mut bytes));
    assert_eq!(
        bytes,
        0x1234_5678_u32.to_le_bytes(),
        "the region is at the output's address"
    );
    let board = OutputBoard::new();
    board.matrix.output(OUT..OUT + 0x800).to(&board.sram);
    let built = board.build();
    assert!(
        matches!(&built, Err(BuildError::Placement(name)) if name == "sram"),
        "an output of another size: {:?}",
        built.err()
    );
}

#[test]
fn a_memory_at_two_outputs_of_different_bases_is_a_build_error() {
    let board = OutputBoard::new();
    board.matrix.output(OUT..OUT + 0x1000).to(&board.sram);
    board.matrix.output(OTHER..OTHER + 0x1000).to(&board.sram);
    let built = board.build();
    assert!(
        matches!(&built, Err(BuildError::MemoryAlias(name)) if name == "sram"),
        "{:?}",
        built.err()
    );
}

#[test]
fn a_model_behind_only_a_bus_matrix_gets_its_window_and_image() {
    let board = OutputBoard::new();
    board.matrix.output(OUT..OUT + 4).to(&board.plain);
    let mut x = board.build().unwrap();
    assert_eq!(x.write(OUT, 0xAAAA_5555), Reply::ok(0));
    assert_eq!(x.read(OUT), Reply::ok(0xAAAA_5555));
    assert!(x.m.image_at(OUT).is_some(), "its image at the output");
    let board = OutputBoard::new();
    board.matrix.output(OUT..OUT + 8).to(&board.plain);
    let x = board.build().unwrap();
    let plain = x.m.parts().find(|p| p.name == "plain").unwrap();
    let windows: Vec<_> = plain.windows().map(|w| (w.base, w.size)).collect();
    assert_eq!(windows, [(OUT, 8)], "the output gives the window its size");
}

#[test]
fn the_window_target_hides_the_given_bits() {
    let mut x = Master::new();
    assert_eq!(x.write(LATCH, 0xAAAA_5555), Reply::ok(0));
    let latch = x.slot::<Latch>("latch");
    let req = Request::read(0).issued_by(x.port);
    let answers = x.m.with_chains(Instant::ZERO, |_, parts| {
        let target = parts
            .parts
            .targets
            .iter()
            .position(|t| matches!(t, Targeted::Window { window, .. } if window.slot == latch));
        let target = target.unwrap();
        [0, 0x00FF_FF00].map(|hidden| parts.answer(target, &req, hidden))
    });
    assert_eq!(answers, [Reply::ok(0xAAAA_5555), Reply::ok(0xAA00_0055)]);
}

/// A place whose walk ran no rule leaves the rules to the window: an unprivileged read of the latch while its slot is
/// out of the table is refused, and the place it left, which holds no verdict, gets the high half hidden by the
/// window's own rule once the slot is back.
#[test]
fn a_place_without_a_verdict_leaves_the_rules_to_the_window() {
    let mut x = Master::new();
    assert_eq!(x.write(LATCH, 0xAAAA_5555), Reply::ok(0));
    let s = x.slot::<Latch>("latch");
    let user = Request::read(LATCH).with_attrs(NeutralAttrs::UNPRIVILEGED);
    let out = x.access_with_slot_out(s, user.clone());
    assert_eq!(out, Reply::err(BusError::Denied), "out of the table");
    assert!(x.holds(&user), "the place it left");
    assert_eq!(
        x.access(user),
        Reply::ok(0x5555),
        "the window's rule hides the high half"
    );
}

/// The chains decide in this order: the model's access check, then the rules. An unprivileged nonsecure read of the
/// strict word, which both refuse, gets the check's refusal; an unprivileged secure one, which the check lets
/// through, the rule's.
#[test]
fn the_check_then_the_rules_decide() {
    let mut x = Master::new();
    let read =
        |x: &mut Master, attrs: NeutralAttrs| x.access(Request::read(STRICT).with_attrs(attrs));
    let secure = NeutralAttrs::UNPRIVILEGED;
    let nonsecure = NeutralAttrs {
        security: sim_types::mem::Domain(1),
        ..secure
    };
    let denied = BusError::Denied;
    assert_eq!(
        read(&mut x, nonsecure),
        Reply::err(denied),
        "the check's refusal"
    );
    assert_eq!(
        read(&mut x, secure),
        Reply::err(BusError::BadAccess),
        "the rule's refusal"
    );
    assert_eq!(
        read(&mut x, NeutralAttrs::PRIVILEGED),
        Reply::ok(0),
        "both let it through"
    );
    check_after_a_kept_refusal(&mut x, secure);
}

/// [`the_check_then_the_rules_decide`] after the place kept the rule's refusal of `secure` accesses: the next two
/// reads on the chains get the kept refusal and run no rule (the window runs no rule again where the place kept its
/// verdict). A write of [`STRICT_LOCKED`] then gives the check's refusal (the place read the cell the check reads).
fn check_after_a_kept_refusal(x: &mut Master, secure: NeutralAttrs) {
    let chained = |x: &mut Master| x.access(Request::read(STRICT).with_attrs(secure));
    let (refused, runs) = (BusError::BadAccess, strict_runs());
    let kept = [0, 1].map(|_| chained(x));
    assert_eq!(kept, [Reply::err(refused); 2], "refused again");
    assert_eq!(strict_runs() - runs, 0, "the kept refusal: no run");
    assert_eq!(x.write(STRICT, STRICT_LOCKED), Reply::ok(0));
    assert_eq!(chained(x), Reply::err(BusError::Denied), "the check's cell");
}

#[test]
fn a_chain_access_runs_at_the_masters_instant() {
    let mut x = Master::new();
    let req = Request::read(COUNTED).issued_by(x.port);
    let mut late = |at| {
        assert_eq!(x.m.chain_access(&req, at), Reply::ok(0));
        x.model::<Counter>("counter").late()
    };
    let seen = [late(Instant::ZERO), late(Instant::from_ps(LATE))];
    assert_eq!(seen, [false, true], "the step ran at the master's instant");
    assert_eq!(x.m.now(), Instant::ZERO, "not the system's");
}

#[test]
fn a_machine_with_chains_is_send() {
    /// `t`, whose type is `Send`: a compile-time check, as `tests/machine/description.rs` `a_machine_is_send`.
    fn send<T: Send>(t: T) -> T {
        t
    }
    let mut x = send(Master::new());
    assert_eq!(
        [x.write(LATCH, 3), x.read(LATCH)],
        [Reply::ok(0), Reply::ok(3)]
    );
}

#[test]
fn a_place_serve_allocates_nothing() {
    let mut x = Master::new();
    let accesses = [
        Request::read(LATCH),
        Request::read(SRAM),
        Request::read(COUNTED),
    ];
    for req in &accesses {
        assert!(x.access(req.clone()).into_result().is_ok());
    }
    sim_engine::set_attribution(true);
    for _ in 0..100 {
        for req in &accesses {
            let _ = std::hint::black_box(x.access(req.clone()));
        }
    }
    let allocs = sim_engine::take_allocs();
    sim_engine::set_attribution(false);
    assert_eq!(allocs.count, 0, "{allocs:?}");
}

/// The allocations of `run`, on this thread.
fn allocs_of<R>(run: impl FnOnce() -> R) -> u64 {
    sim_engine::set_attribution(true);
    let _ = std::hint::black_box(run());
    let allocs = sim_engine::take_allocs();
    sim_engine::set_attribution(false);
    allocs.count
}

#[test]
fn a_place_walk_allocates_nothing() {
    let mut x = Master::new();
    let mut replies = Vec::new();
    let mut allocs = 0;
    for i in 0..40 {
        x.guard(i % 2);
        let mut reply = Reply::ok(1);
        let counted = allocs_of(|| reply = x.read(LATCH));
        replies.push(reply);
        if i >= 8 {
            allocs += counted;
        }
    }
    let walked = [Reply::ok(0), Reply::err(BusError::Denied)];
    assert!(
        replies
            .iter()
            .zip(walked.iter().cycle())
            .all(|(r, w)| r == w),
        "each read walked a new place after the guard's change dropped the last: {replies:?}"
    );
    assert_eq!(allocs, 0);
}

/// The ticker's place of each read at a whole µs goes at the next edge of its clock, where the next read walks
/// again: in steady state that allocates nothing.
#[test]
fn a_place_dropped_at_its_expiry_allocates_nothing() {
    let mut x = Master::new();
    let start = walks();
    let mut allocs = 0;
    for i in 0..40 {
        let mut reply = Reply::ok(1);
        let counted = allocs_of(|| reply = x.read_at(TICKER, i * US));
        assert_eq!(reply, Reply::ok(0), "at {i} µs");
        if i >= 8 {
            allocs += counted;
        }
    }
    assert_eq!(
        walks() - start,
        40,
        "each read walked: the place before went at its expiry"
    );
    assert_eq!(allocs, 0);
}

#[test]
fn a_flip_of_places_allocates_nothing() {
    let mut x = Master::new();
    let latch = Request::read(LATCH);
    let mut allocs = 0;
    for i in 0..40 {
        assert_eq!(x.write(GUARD, i % 2), Reply::ok(0));
        let counted = allocs_of(|| {
            x.settle();
            x.take_marks();
        });
        assert!(
            !x.holds(&latch),
            "the flip marked the latch's place, the take dropped it"
        );
        assert_eq!(x.read(LATCH).into_result().is_ok(), i % 2 == 0);
        if i >= 8 {
            allocs += counted;
        }
    }
    assert_eq!(allocs, 0);
}

/// A restore changes the cells it restores: the places that read one go before the next access, though the
/// engine cache forgets what it learned (the marks stay, `Cache::clear`).
#[test]
fn a_restore_drops_the_places_that_read_a_cell_it_changed() {
    let mut x = Master::new();
    x.guard(0);
    assert_eq!(x.read(LATCH), Reply::ok(0), "the guard passes");
    x.settle();
    let snapshot = x.m.snapshot().unwrap();
    x.guard(1);
    assert_eq!(
        x.read(LATCH),
        Reply::err(BusError::Denied),
        "a new place: the guard answers"
    );
    x.m.restore(&snapshot).unwrap();
    assert_eq!(
        x.read(LATCH),
        Reply::ok(0),
        "the restored guard passes again, from a fresh walk"
    );
}

/// A place lasts until the next change of a timeline value its step read, and goes there: the shutter's place of
/// the read at 0 still serves at 1 µs - 1 ps, and the read at 1 µs walks again and gets the refusal.
#[test]
fn a_place_goes_at_its_steps_timeline_expiry() {
    let mut x = Master::new();
    let start = walks();
    assert_eq!(x.read_at(SHUT, 0), Reply::ok(0), "the shutter passes");
    assert_eq!(walks() - start, 1, "the first access walks");
    assert_eq!(x.read_at(SHUT, SHUT_AT - 1), Reply::ok(0));
    assert_eq!(walks() - start, 1, "the place serves before its expiry");
    assert_eq!(
        x.read_at(SHUT, SHUT_AT),
        Reply::err(BusError::Denied),
        "at its expiry the place goes and the walk sees the shutter shut"
    );
    assert_eq!(walks() - start, 2);
}

/// A step that read a timeline with no next change leaves a place that stays: the shutter's place from 1 µs on.
#[test]
fn a_place_whose_timeline_never_changes_stays() {
    let mut x = Master::new();
    let start = walks();
    for ps in [SHUT_AT, 2 * SHUT_AT, 1_000_000 * SHUT_AT] {
        assert_eq!(
            x.read_at(SHUT, ps),
            Reply::err(BusError::Denied),
            "at {ps} ps"
        );
    }
    assert_eq!(walks() - start, 1, "one walk: the place stays");
    assert!(x.holds(&Request::read(SHUT)));
}

/// Places aren't snapshot state: a restore empties the place stores, so the shutter's place of a read at 2 µs,
/// which read no cell and has no expiry, doesn't answer the read at 0.5 µs after the restore to a snapshot taken
/// at 0, before the shutter's change.
#[test]
fn a_restore_before_a_timeline_change_walks_again() {
    let mut x = Master::new();
    assert_eq!(x.m.now(), Instant::ZERO);
    let snapshot = x.m.snapshot().unwrap();
    assert_eq!(x.read_at(SHUT, 2 * SHUT_AT), Reply::err(BusError::Denied));
    assert!(
        x.holds(&Request::read(SHUT)) && x.reads(SHUT).is_empty(),
        "a place that read no cell"
    );
    x.m.restore(&snapshot).unwrap();
    let start = walks();
    assert_eq!(
        x.read_at(SHUT, SHUT_AT / 2),
        Reply::ok(0),
        "the shutter passes before 1 µs"
    );
    assert_eq!(walks() - start, 1, "from a fresh walk");
}

/// A board whose core runs from RAM an output of its matrix places, and whose memory `code` only an output that the
/// other master alone reaches places.
#[derive(Composite)]
struct FetchBoard {
    cpu: CortexM,
    hclk: FixedClock,
    ram: MemoryBlock,
    code: MemoryBlock,
    dev: Dev,
    matrix: BusMatrix,
}

/// The vector table of the M33 at reset (`CortexMSpec::CORTEX_M33`).
const VTOR: u32 = 0x0800_0000;

/// The core's reset handler is at [`OUT`], in a memory at an output only the other master reaches: the CPU doesn't
/// reach it, so the fetch there is a bus fault, and the `HardFault` handler in the RAM the CPU reaches at the M33's
/// vector table ([`VTOR`]) runs: it sets `r0`.
#[test]
fn a_cpu_fetch_at_a_memory_its_ports_do_not_reach_faults() {
    let matrix = BusMatrix::new();
    let (cpu, hclk) = core(&matrix);
    let (ram, code) = (
        MemoryBlock::new(Memory::ram(0x1000)),
        MemoryBlock::new(Memory::ram(0x1000)),
    );
    matrix.output(VTOR..VTOR + 0x1000).to(&ram);
    let dev = Dev::default();
    let from_dev = matrix.input(dev.port(()));
    matrix.output(OUT..OUT + 0x1000).to(&code).from([from_dev]);
    let board = FetchBoard {
        cpu,
        hclk,
        ram,
        code,
        dev,
        matrix,
    };
    let mut m = Machine::build(&board).unwrap();
    let vectors = [VTOR + 0x1000, OUT | 1, 0, VTOR + 0x41]
        .map(u32::to_le_bytes)
        .concat();
    assert!(m.write_memory(VTOR, &vectors));
    let fault = [0x2001_u16, 0xE7FE].map(u16::to_le_bytes).concat(); // movs r0, #1; b .
    assert!(m.write_memory(VTOR + 0x40, &fault));
    let idle = 0xE7FE_u16.to_le_bytes(); // b .
    assert!(m.write_memory(OUT, &idle), "the code is in guest memory");
    let ms = sim_periph::SimDuration::from_ns(1_000_000).unwrap();
    let ran = m.run_for(ms);
    let r = m.core::<CortexM>().unwrap().registers().r;
    assert!(ran.is_ok());
    assert_eq!(r[0], 1, "the HardFault handler ran: {r:x?}");
}
