//! The harness (testing.md "The harness machine"): a regular machine with the test core in slot 0 and the parts a
//! test places, for the requirement tests of a model.
//!
//! ```text
//!  HarnessBuilder ── .at(addr, placeable) ──► the description: TestCorePart, the test bus, the interconnect
//!        │        ── .with(range, position) ►   (an output to each placed part, behind its middleware),
//!        │        ── .join(description) ───►   the placed parts and the joined ones
//!        │                                          │ Machine::build_with
//!        ▼                                          ▼
//!  Harness ── access / on ──► Machine::test_access (a port of the test core, on the interconnect's chains)
//!          ── drive / clock / push ──► Machine::stimulate (a source: a host call of the input log)
//!          ── drive (a pin) ──► Machine::pin_set (the test core's party on the pin's wire)
//!          ── output / history ──► the recorders' histories in the test core (slot 0)
//!          ── output (a pin) ──► Machine::pin_level (the resolution of the pin's wire)
//!          ── accesses ──► the log the placed memories share (a test memory each)
//! ```
//!
//! The test core's ports and the master ports of every placed or joined part are the inputs of the harness's
//! interconnect, a [`BusMatrix`]. The test core's executor
//! ([`TestExecutor`]) runs no code; the sources are host calls of the machine's input log
//! ([`ports`]); the recorders are the test core's (`sim_periph::__private::TestCore`), which the build puts on every
//! output of a placed part that a typed handle was taken of; the parties are host pins, which the build joins to every
//! unconnected pin pair a typed handle was taken of ([`parties`]); a placed memory is a part of its own ([`memory`]).

mod core;
mod drive;
mod handles;
mod memory;
mod parties;
mod ports;

use std::borrow::Borrow;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use sim_periph::__private::{Recorded, TestCore, history};
use sim_periph::access::{MasterPort, MemorySystem, Neutral, NeutralAttrs, Request};
use sim_periph::describe::{
    ConnectorHandle, InputHandle, OutputHandle, PartState, PinHandle, WiredConnector,
};
use sim_periph::middleware::MemoryAccessMiddlewareMut;
use sim_periph::model::Connector;
use sim_periph::model::{Description, ModelDef, PortIndex, Reply, Stream, StreamItem};
use sim_periph::{
    BusError, Clock, Freq, Instant, MiddlewareHandle, PortHandle, Response, SimDuration, Size,
    SlotId, Warning, described,
};

pub(crate) use self::core::{HarnessCore, IdleCore, IdleExecutor, TestExecutor, with_parts};
pub use drive::Driven;
use drive::Scheduled;
pub use handles::{DrivenPort, ReadPort};
pub use memory::Accessed;
pub(crate) use memory::{Bytes, Log, Sparse, TestMemory};
pub(crate) use parties::HostPin;
pub(crate) use ports::{
    ClockSource, Settle, Source, Stimulus, StreamSource, TestAccess, ValueSource,
};

use crate::builder::Memory;
use crate::interconnect::{BusMatrix, BusOutput};
use sim_types::image::{ImagePage, MappedLayout, PAGE_WORDS};

use crate::description::{
    BuildOptions, Component, Flatten, Register, TestCorePart, TestPort, Wired,
};
use crate::error::{BuildError, SnapshotError};
use crate::held::TestId;
use crate::machine::{Machine, Snapshot};

/// The register image of a placed part with its layout as its window maps it.
type WindowImage = (Arc<[ImagePage]>, MappedLayout);

/// A harness being described: the parts a test places, each at its address ([`Harness::default`]).
#[must_use]
pub struct HarnessBuilder {
    parts: Vec<(u32, Box<dyn sealed::Placement>)>,
    /// The joined `#[model]` parts without registers ([`HarnessBuilder::join`]).
    joined: Vec<Box<dyn sealed::Placement>>,
    /// The first join of a description with registers: the build's error.
    refused: Option<BuildError>,
    /// The middleware positions in front of the placed parts, in the order they were put ([`HarnessBuilder::with`]).
    with: Vec<With>,
    /// The reference configuration ([`HarnessBuilder::per_beat`]).
    per_beat: bool,
    /// What the placed memories record ([`Harness::accesses`]).
    log: Log,
}

/// A middleware position in front of the placed parts with an address in `range`: how it goes on an output.
struct With {
    range: Range<u32>,
    put: Put,
}

/// How a middleware position goes on an output of the harness's interconnect.
type Put = Box<dyn for<'a> Fn(BusOutput<'a>) -> BusOutput<'a>>;

impl std::fmt::Debug for HarnessBuilder {
    /// The addresses and names of the placed parts, then the names of the joined ones; the parts are type-erased.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts = self.parts.iter().map(|(addr, p)| (*addr, p.name()));
        let joined = self.joined.iter().map(|p| p.name());
        f.debug_list().entries(parts).entries(joined).finish()
    }
}

impl HarnessBuilder {
    /// Places `part` at `addr`: a model's registers (its description) or a memory ([`Memory::new`]). A memory is test
    /// memory of its size, any multiple of 4 bytes, read and write whatever its kind: it records every access it serves
    /// ([`Harness::accesses`]), and a deferred writer may defer into it; an address no placement covers answers as
    /// unmapped (a bus error). A part's range ends at or below `0xFFFF_FFFF`, exclusive, as an interconnect output's
    /// does ([`BusMatrix::output`](crate::BusMatrix::output)), so no part covers the last byte of the address space:
    /// [`HarnessBuilder::build`] refuses one that would ([`BuildError::Placement`]).
    pub fn at(mut self, addr: u32, part: impl Placeable) -> Self {
        let placement = part.placement(addr, &self.log);
        self.parts.push((addr, placement));
        self
    }

    /// Puts the middleware at `position` (`ramcfg.s1()`) in front of the placed parts in `range`, behind the middleware
    /// put there before, so the test core's accesses to those parts pass it. The test places or joins the part
    /// `position` belongs to as well. [`HarnessBuilder::build`] refuses a range that covers a placed part only partly,
    /// or that meets no placed part ([`BuildError::Placement`]).
    ///
    /// ```
    /// # use sim_machine::{Harness, Memory};
    /// # use sim_periph::access::Request;
    /// # use sim_periph::model::Reply;
    /// #[sim_regs_macro::model]
    /// pub mod lock {
    ///     use sim_periph::access::{Neutral, Request, Route};
    ///     use sim_periph::middleware::MemoryAccessMiddleware;
    ///     use sim_periph::model::Reply;
    ///     use sim_periph::BusError;
    ///
    ///     /// Refuses every write.
    ///     pub struct Lock {}
    ///
    ///     struct Model {}
    ///
    ///     impl MemoryAccessMiddleware<Neutral> for Model {
    ///         type Position = ();
    ///
    ///         fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
    ///             if req.kind() == sim_periph::access::Kind::Write {
    ///                 Route::answer(Reply::err(BusError::Denied))
    ///             } else {
    ///                 Route::pass()
    ///             }
    ///         }
    ///     }
    /// }
    ///
    /// let lock = lock::Lock::default();
    /// let position = lock.middleware();
    /// let mut h = Harness::default()
    ///     .at(0x2000_0000, Memory::new(0x10))
    ///     .with(0x2000_0000..0x2000_0010, position)
    ///     .join(lock)
    ///     .build()
    ///     .unwrap();
    /// assert_eq!(h.access(Request::write(0x2000_0000, 7)), Reply::err(sim_periph::BusError::Denied));
    /// assert_eq!(h.access(Request::read(0x2000_0000)), Reply::ok(0));
    /// ```
    pub fn with<D, M>(mut self, range: Range<u32>, position: MiddlewareHandle<D, M>) -> Self
    where
        D: Description + 'static,
        D::Model: MemoryAccessMiddlewareMut<M>,
        M: MemorySystem<Attrs = NeutralAttrs, Error = BusError> + 'static,
    {
        let put: Put = Box::new(move |out| out.with(position.clone()));
        self.with.push(With { range, put });
        self
    }

    /// Builds in the reference configuration ([`BuildOptions::per_beat`]).
    pub const fn per_beat(mut self) -> Self {
        self.per_beat = true;
        self
    }

    /// Joins the `#[model]` part `description`, a model without registers, as a part of the
    /// machine: its wires (`.to`) to the placed parts deliver, and its unconnected ports get the test core's sources
    /// and recorders, as a placed part's do. A description with registers is placed with [`HarnessBuilder::at`]: its
    /// join makes [`HarnessBuilder::build`] fail with [`BuildError::Placement`].
    pub fn join<D: Description + 'static>(self, description: D) -> Self
    where
        D::Model: Send,
    {
        let windowed = description.extent().is_some();
        let placement = sealed::Placeable::placement(description, 0, &self.log);
        self.joined(placement, windowed)
    }

    /// The joined part `part`; refused if it has a register window (`windowed`).
    fn joined(mut self, part: Box<dyn sealed::Placement>, windowed: bool) -> Self {
        if self.refused.is_none() && windowed {
            self.refused = Some(BuildError::Placement(part.name().to_owned()));
        }
        self.joined.push(part);
        self
    }

    /// Builds the machine: the test core in slot 0 issues its accesses on the harness's interconnect, which has an
    /// output to each placed part behind the middleware [`HarnessBuilder::with`] put in front of it, and so does every
    /// master port of a placed or joined part. Each output a typed handle of a placed part
    /// was taken of gets a recorder of the test core.
    ///
    /// # Errors
    /// The first problem of the description ([`BuildError`]): placements that share addresses are a
    /// [`BuildError::OutputOverlap`] of the harness's interconnect, and a middleware range that covers a placed part
    /// only partly or meets none is a [`BuildError::Placement`].
    pub fn build(self) -> Result<Harness, BuildError> {
        if let Some(refused) = self.refused {
            return Err(refused);
        }
        let (description, windows) = describe(self.parts, self.joined, &self.with)?;
        let mut options = BuildOptions::default();
        if self.per_beat {
            options.per_beat();
        }
        let mut machine = Machine::build_with(&description, options)?;
        let mut wired = description.core.take_wired();
        let core = TestCore::of(machine.core_mut());
        for (recorder, history) in std::mem::take(&mut wired.histories) {
            core.install(recorder, history);
        }
        Ok(Harness {
            machine,
            wired,
            warnings: Vec::new(),
            holding: false,
            scheduled: Vec::new(),
            log: self.log,
            windows,
        })
    }
}

/// The register window of each placed model: its base, its extent, and the part.
type Windows = Vec<(u32, u32, Rc<PartState>)>;

/// The description of a harness with the placed parts `placed`, each at its address, and the joined parts `joined`,
/// the middleware `with` in front of the placed parts; and the register window of each placed model.
///
/// # Errors
/// [`BuildError::Placement`] for a placed part without a window, for a placed part's window that reaches the last
/// byte of the address space, and for a middleware range that covers a placed part only partly or meets none
/// ([`refuse_cuts`]).
fn describe(
    placed: Vec<(u32, Box<dyn sealed::Placement>)>,
    joined: Vec<Box<dyn sealed::Placement>>,
    with: &[With],
) -> Result<(Described, Windows), BuildError> {
    let parts = placed.iter().map(|(_, p)| p).chain(&joined);
    let core = TestCorePart::new(parts.map(|p| (p.part(), p.pins())).collect());
    let matrix = BusMatrix::new();
    for port in TestPort::ALL {
        matrix.input(core.port(port));
    }
    let mut parts: Vec<(String, Box<dyn sealed::Placement>)> = Vec::new();
    let (mut windows, mut cut) = (Vec::new(), Vec::new());
    let joined = joined.into_iter().map(|p| (None, p));
    for (addr, part) in placed.into_iter().map(|(a, p)| (Some(a), p)).chain(joined) {
        let name = unique(&parts, part.name());
        part.attach(&matrix);
        if let Some(addr) = addr {
            // A part without a window, a model without registers, can't be placed.
            let Some(size) = part.size() else {
                return Err(BuildError::Placement(name));
            };
            let to = Output {
                addr,
                size,
                part: &*part,
                name: &name,
            };
            cut.push(to.lead(&matrix, with)?);
            windows.extend(part.extent().map(|extent| (addr, extent, part.part())));
        }
        parts.push((name, part));
    }
    refuse_cuts(with, &cut)?;
    let description = Described {
        core,
        matrix,
        parts,
    };
    Ok((description, windows))
}

/// The name of a part named `name` beside `parts`: the name itself, or with the number of its kind (`memory2`).
fn unique(parts: &[(String, Box<dyn sealed::Placement>)], name: &str) -> String {
    match parts.iter().filter(|(_, p)| p.name() == name).count() {
        0 => name.to_owned(),
        n => format!("{name}{}", n + 1),
    }
}

/// A placed part, `name` in the description, at `addr`, its window `size` bytes: the target of an output of the
/// harness's interconnect.
struct Output<'p> {
    addr: u32,
    size: u32,
    part: &'p dyn sealed::Placement,
    name: &'p str,
}

impl Output<'_> {
    /// Leads an output of `matrix` over the part's window to the part, behind each middleware of `with` whose range
    /// holds the window, in order; the part's name and its window, which [`refuse_cuts`] checks the ranges against.
    ///
    /// # Errors
    /// A window that reaches the end of the 32-bit address space, which no output's range can end at
    /// ([`BuildError::Placement`]).
    fn lead(&self, matrix: &BusMatrix, with: &[With]) -> Result<Cut, BuildError> {
        // The one check of this limit: the interconnect takes a range that ends below 2^32 and has none of its own,
        // so the end is checked where the harness computes it from the base and the size.
        let end = (self.addr.checked_add(self.size))
            .ok_or_else(|| BuildError::Placement(self.name.into()))?;
        let window = self.addr..end;
        let before = with.iter().filter(|w| holds(&w.range, &window));
        let out = before.fold(matrix.output(window.clone()), |out, w| (w.put)(out));
        self.part.lead(out);
        Ok((self.name.to_owned(), window))
    }
}

/// A placed part's name and its window.
type Cut = (String, Range<u32>);

/// Each middleware range of `with` holds every window of `windows` it meets, and meets one.
///
/// # Errors
/// A range that meets no placed part's window, or covers one only partly ([`BuildError::Placement`], naming the range
/// or the part, and why).
fn refuse_cuts(with: &[With], windows: &[Cut]) -> Result<(), BuildError> {
    for With { range, .. } in with {
        let mut met = windows.iter().filter(|(_, w)| meets(range, w)).peekable();
        if met.peek().is_none() {
            let why = format!("the middleware range {range:#x?} (no placed part in it)");
            return Err(BuildError::Placement(why));
        }
        if let Some((name, _)) = met.find(|(_, w)| !holds(range, w)) {
            let why = format!("{name} (only partly in the middleware range {range:#x?})");
            return Err(BuildError::Placement(why));
        }
    }
    Ok(())
}

/// The simulated time a held access of the test core may take before the harness gives up on it
/// (`harness-access-completes`): 1 s.
const ACCESS_BOUND: SimDuration = SimDuration::from_ps(1_000_000_000_000);

/// An access of the test core after its first attempt: the access, the instant it started, and the attempt's
/// answer, or the id of the machine's hold of it.
#[derive(Clone, Copy)]
struct Issued {
    access: TestAccess,
    at: Instant,
    attempt: Result<Response, TestId>,
}

/// Whether the ranges `a` and `b` share an address.
const fn meets(a: &Range<u32>, b: &Range<u32>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Whether the range `a` holds every address of the range `b`.
const fn holds(a: &Range<u32>, b: &Range<u32>) -> bool {
    a.start <= b.start && b.end <= a.end
}

/// What a harness places at an address ([`HarnessBuilder::at`]): the description of a `#[model]` model (its register
/// window) or a [`Memory`].
pub trait Placeable: sealed::Placeable {}

impl<T: sealed::Placeable> Placeable for T {}

mod sealed {
    use std::rc::Rc;

    use sim_periph::describe::PartState;

    use super::{HostPin, Log};
    use crate::description::Flatten;
    use crate::interconnect::{BusMatrix, BusOutput};

    /// A part a harness places, until the build.
    pub trait Placement {
        /// The part's name: its model's, in lower case, or `memory`.
        fn name(&self) -> &str;
        /// The state of the part.
        fn part(&self) -> Rc<PartState>;
        /// The maker of the parties on the wires of its pins.
        fn pins(&self) -> HostPin;
        /// The extent of its register window (`None`: a memory, whose window has no register image).
        fn extent(&self) -> Option<u32>;
        /// The size of its window (`None`: a model without registers, which has none).
        fn size(&self) -> Option<u32>;
        /// Attaches its master ports, if it is a master, to the interconnect `matrix`.
        fn attach(&self, matrix: &BusMatrix);
        /// Leads the interconnect's output `out` to it.
        fn lead(&self, out: BusOutput<'_>);
        /// Registers it as the field `name` of the harness's description.
        fn register(&self, name: &str, at: &mut Flatten);
    }

    /// Only the framework's placeables are.
    pub trait Placeable {
        /// The placement it gives at `addr` of a harness whose memories record into `log`.
        fn placement(self, addr: u32, log: &Log) -> Box<dyn Placement>;
    }
}

/// A `#[model]` description placed by a harness, with its name.
struct DescribedPlacement<D> {
    description: D,
    name: String,
}

impl<D: Description + 'static> sealed::Placement for DescribedPlacement<D>
where
    D::Model: Send,
{
    fn name(&self) -> &str {
        &self.name
    }

    fn part(&self) -> Rc<PartState> {
        Rc::clone(self.description.part())
    }

    fn pins(&self) -> HostPin {
        HostPin::of::<D>()
    }

    fn extent(&self) -> Option<u32> {
        self.description.extent()
    }

    fn size(&self) -> Option<u32> {
        self.description.extent()
    }

    fn attach(&self, matrix: &BusMatrix) {
        for index in 0..<D::Model as ModelDef>::master_ports().len() {
            matrix.input_port::<D>(self.description.part(), index);
        }
    }

    fn lead(&self, out: BusOutput<'_>) {
        out.to(&self.description);
    }

    fn register(&self, name: &str, at: &mut Flatten) {
        at.field(name, &self.description);
    }
}

impl<D: Description + 'static> sealed::Placeable for D
where
    D::Model: Send,
{
    fn placement(self, _: u32, _: &Log) -> Box<dyn sealed::Placement> {
        let name = D::NAME.to_lowercase();
        Box::new(DescribedPlacement {
            description: self,
            name,
        })
    }
}

/// A memory placed by a harness: a test memory of its size ([`memory`]).
impl sealed::Placement for TestMemory<Bytes> {
    fn name(&self) -> &'static str {
        "memory"
    }

    fn part(&self) -> Rc<PartState> {
        Rc::clone(Description::part(self))
    }

    fn pins(&self) -> HostPin {
        HostPin::of::<Self>()
    }

    fn extent(&self) -> Option<u32> {
        None
    }

    fn size(&self) -> Option<u32> {
        Some(Self::size(self))
    }

    /// A memory masters nothing.
    fn attach(&self, _: &BusMatrix) {}

    fn lead(&self, out: BusOutput<'_>) {
        out.to(self);
    }

    fn register(&self, name: &str, at: &mut Flatten) {
        at.field(name, self);
    }
}

impl sealed::Placeable for Memory {
    fn placement(self, addr: u32, log: &Log) -> Box<dyn sealed::Placement> {
        Box::new(TestMemory::<Bytes>::new(addr, self.size(), log))
    }
}

/// The description a harness builds: the test core, the interconnect, and the placed parts with their names.
struct Described {
    core: TestCorePart,
    matrix: BusMatrix,
    parts: Vec<(String, Box<dyn sealed::Placement>)>,
}

impl Component for Described {}

impl Register for Described {
    fn register(&self, at: &mut Flatten) {
        at.field("test_core", &self.core);
        at.field("matrix", &self.matrix);
        for (name, part) in &self.parts {
            part.register(name, at);
        }
    }
}

/// A regular machine around the models a test places (testing.md "The harness machine").
///
/// The test core is in slot 0, a source on every unconnected input and a recorder on every output a port handle was
/// taken of.
///
/// ```
/// use sim_machine::{Harness, Memory};
/// use sim_periph::access::Request;
/// use sim_periph::model::Reply;
///
/// let mut h = Harness::default().at(0x2000_0000, Memory::new(0x1000)).build().unwrap();
/// h.access(Request::write(0x2000_0004, 7));
/// assert_eq!(h.access(Request::read(0x2000_0004)), Reply::ok(7));
/// ```
pub struct Harness {
    machine: Machine,
    wired: Wired,
    /// The warnings taken from the machine so far, in order.
    warnings: Vec<Warning>,
    /// Inside [`Harness::same_instant`]: accesses and deliveries wait for its end.
    holding: bool,
    /// The timelines its value sources drive: each one's next change (`None` after its last) and its drive.
    scheduled: Vec<(Option<Instant>, Box<dyn Scheduled>)>,
    /// What its memories recorded.
    log: Log,
    /// The register window of each placed model: its base, its extent, and the part.
    windows: Windows,
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness")
            .field("machine", &self.machine)
            .finish_non_exhaustive()
    }
}

impl Harness {
    /// Its machine, for the tests of the machine's own paths.
    #[cfg(test)]
    pub(crate) const fn machine(&self) -> &Machine {
        &self.machine
    }

    /// An empty harness with its test core; [`HarnessBuilder::at`] places the parts.
    #[expect(
        clippy::should_implement_trait,
        reason = "the published name: `Harness::default()` starts the builder, a type of its own, not a `Harness`"
    )]
    pub fn default() -> HarnessBuilder {
        HarnessBuilder {
            parts: Vec::new(),
            joined: Vec::new(),
            refused: None,
            with: Vec::new(),
            per_beat: false,
            log: Log::default(),
        }
    }

    /// A harness of one model: [`Harness::default`] with its registers at address 0, built.
    ///
    /// # Errors
    /// As [`HarnessBuilder::build`].
    pub fn of<D: Description + 'static>(description: D) -> Result<Self, BuildError>
    where
        D::Model: Send,
    {
        Self::default().at(0, description).build()
    }

    // ---------------------------------------------------------------- registers

    /// One access through the test core's port `P0`: `Request::read(addr)` or `Request::write(addr, data)`, a word,
    /// or narrow by `with_size`; its reply. The harness stamps the port as the request's master, and the request's
    /// attributes are privileged software's unless `with_attrs` sets others.
    ///
    /// An access that answers with latency or a stall completes before `access` returns; the harness's time is then
    /// the completion instant. A stall without a known end completes once an action of a model changes what it
    /// read: the harness runs from one due action to the next until then.
    ///
    /// An access at instant 0 belongs to the start state, so nothing it causes fires a trigger at 0 (timelines.md
    /// "Triggers on timelines"): a test whose trigger must fire starts after 0, with `h.advance(..)` first.
    ///
    /// ```
    /// use sim_machine::{Harness, Memory};
    /// use sim_periph::Size;
    /// use sim_periph::access::Request;
    /// use sim_periph::model::Reply;
    ///
    /// let mut h = Harness::default().at(0x2000_0000, Memory::new(0x10)).build().unwrap();
    /// assert_eq!(h.access(Request::write(0x2000_0004, 0x1234_5678)), Reply::ok(0));
    /// let byte = Request::read(0x2000_0005).with_size(Size::Byte, 0x0000_FF00);
    /// assert_eq!(h.access(byte), Reply::ok(0x56));
    /// ```
    ///
    /// # Panics
    /// If the access never completes: a latency on a stopped clock, or a stall without a known end (its timeline
    /// never has the value, or it repeats in its own instant and stalls there again) once no action of a model is
    /// due, or if the access hasn't completed 1 s of simulated time after it started (`harness-access-completes`).
    pub fn access(&mut self, req: Request<Neutral>) -> Reply<u32, BusError> {
        self.on(TestPort::P0).access(req)
    }

    /// The test core's port `port`, to issue an access on: `h.on(TestPort::P1).access(req)` is
    /// [`Harness::access`] through that port.
    pub const fn on(&mut self, port: TestPort) -> On<'_, Self> {
        On { issuer: self, port }
    }

    /// The master port of the test core's port `port`: the master of the accesses `h.on(port)` issues, as a model's
    /// request (`req.master()`) and [`Harness::accesses`] give it.
    #[must_use]
    pub fn port(&self, port: TestPort) -> MasterPort {
        MasterPort::from_parts(crate::slot_id(self.wired.slot).index(), port.index())
    }

    /// The part path of the master that has the port `port`, as [`Machine::part_of`] gives it: the test core's for
    /// [`Harness::port`].
    ///
    /// `None` for the debugger's port (it has no part), for a port whose slot this harness lacks (a deserialized
    /// port, for example), and for the placeholder master of a request no master issued yet. A `MasterPort` is a
    /// slot and an index with no machine identity, so a port of another machine at a slot this harness has isn't
    /// told apart: it gives the part in that slot here.
    #[must_use]
    pub fn part_of(&self, port: MasterPort) -> Option<&str> {
        self.machine.part_of(port)
    }

    /// The access `req` (stamped with its port), complete ([`Harness::complete`]).
    fn issue(&mut self, req: &Request<Neutral>) -> Reply<u32, BusError> {
        let issued = self.attempt(TestAccess::of(req));
        self.complete(issued)
    }

    /// The first attempt of `access`: its answer, or the id of the machine's hold of it, which completes or repeats
    /// it as the harness runs (`held.rs`); with the access and its instant.
    fn attempt(&mut self, mut access: TestAccess) -> Issued {
        access.settle = !self.holding;
        let at = self.now();
        let attempt = self.machine.test_access(access);
        self.take_warnings();
        Issued {
            access,
            at,
            attempt,
        }
    }

    /// The reply of the access `issued`: the machine holds an access that answers with latency or a stall, as it holds
    /// the core's, and completes or repeats its held accesses in the order of their instants as the harness runs to
    /// the instant the first hold ends, until this one has its answer. While no hold has an instant to end, the
    /// harness runs from one due action of a model to the next, each of which may change what a held stall read and
    /// so wake it.
    ///
    /// # Panics
    /// For holds without an instant to end and no action of a model due (a latency on a stopped clock, a stall on a
    /// timeline without a known next change, a stall repeated in its own instant that stalls there again, whose
    /// reads nothing changes), where the access never completes, or once the access doesn't complete within
    /// [`ACCESS_BOUND`] after it started (`harness-access-completes`).
    fn complete(&mut self, issued: Issued) -> Reply<u32, BusError> {
        let Issued {
            access,
            at,
            attempt,
        } = issued;
        let id = match attempt {
            Ok(answer) => return answer.into(),
            Err(id) => id,
        };
        let bound = at + ACCESS_BOUND;
        loop {
            if let Some(answer) = self.machine.take_test_answer(id) {
                return answer.into();
            }
            // With no hold's end and no action of a model due, nothing could complete the access: it would wait for
            // ever, an instant that never comes.
            let next =
                (self.machine.test_hold_ends().or_else(|| self.next_due())).unwrap_or(Instant::MAX);
            // invariant-not-enforced: harness-access-completes a test's held access completes within its bound
            assert!(
                next <= bound,
                "a held access that completes within 1 s of simulated time: {access} \
                 (harness-access-completes)"
            );
            self.advance_to(next);
        }
    }

    /// Every access by any master to the memories ([`Memory::new`]) in `range` since the build, in the order the
    /// memories served them, each with its instant (a deferred writer's beat at its own), master, address, size, and
    /// written value. A restore keeps them; the histories it sets back to the snapshot's ([`Harness::restore`]).
    ///
    /// ```
    /// use sim_machine::{Accessed, Harness, Memory, TestPort};
    /// use sim_periph::access::Request;
    /// use sim_periph::{Instant, Size};
    ///
    /// let mut h = Harness::default().at(0x2000_0000, Memory::new(8)).build().unwrap();
    /// h.access(Request::write(0x2000_0004, 0x1A5).with_size(Size::Byte, 0x0000_00FF));
    /// let byte = Accessed {
    ///     at: Instant::ZERO,
    ///     master: h.port(TestPort::P0),
    ///     addr: 0x2000_0004,
    ///     size: Size::Byte,
    ///     value: Some(0xA5),
    /// };
    /// assert_eq!(h.accesses(0x2000_0000..0x2000_0008), [byte]);
    /// ```
    #[must_use]
    pub fn accesses(&self, range: Range<u32>) -> Vec<Accessed> {
        self.log.within(&range)
    }

    /// The master port `handle` names in this harness (`x.port(p)` of a part placed or joined): `None` for a handle
    /// of another machine's part, as [`Machine::port`] says.
    ///
    /// ```
    /// use sim_machine::Harness;
    ///
    /// #[sim_regs_macro::model]
    /// mod dma {
    ///     use sim_periph::middleware::MasterPorts;
    ///     use sim_regs_macro::PortIndex;
    ///
    ///     #[derive(PortIndex)]
    ///     pub enum DmaPort {
    ///         P0,
    ///         P1,
    ///     }
    ///
    ///     pub struct Dma {}
    ///
    ///     struct Model {}
    ///
    ///     impl MasterPorts for Model {
    ///         type Port = DmaPort;
    ///     }
    /// }
    ///
    /// let (dma, other) = (dma::Dma::default(), dma::Dma::default());
    /// let (p1, foreign) = (dma.port(dma::DmaPort::P1), other.port(dma::DmaPort::P1));
    /// let h = Harness::default().join(dma).build().unwrap();
    /// assert_eq!(h.port_of(&p1).map(|port| port.index()), Some(1));
    /// assert_eq!(h.port_of(&foreign), None);
    /// ```
    #[must_use]
    pub fn port_of<P: PortIndex>(&self, handle: &PortHandle<P>) -> Option<MasterPort> {
        self.machine.port(handle)
    }

    /// A word at `addr` through the read views of the register there only: no read action runs and nothing changes,
    /// as a debugger reads. `None` for a register whose read changes the model (until the access
    /// attributes let such a read run as a debugger's), and where no register is.
    #[must_use]
    pub fn peek(&self, addr: u32) -> Option<u32> {
        self.machine.peek(addr, Size::Word)
    }

    /// The word of the engine's register image that a word load at `addr` reads, whatever its kind: a read-only
    /// inspection seam for the tests of the register image, which the rewrite of the caches keeps as an oracle or
    /// removes; `None` where no image maps `addr`.
    #[doc(hidden)]
    #[must_use]
    pub fn image_word(&self, addr: u32) -> Option<u32> {
        let image = self.window_image_at(addr).map(|(_, image)| image);
        let loaded = image.zip(self.machine.image_at(addr));
        loaded.and_then(|((pages, _), (_, slot))| {
            let slot = usize::from(slot);
            (pages.get(slot / PAGE_WORDS)).map(|page| page.word(slot))
        })
    }

    /// The `sim_types::image::ALLOW_*` bits of the register at `addr`, as its window maps it (a read-only inspection
    /// seam for the tests of the register image, as [`Harness::image_word`]); `None` where no image maps `addr` or no
    /// register is at its word.
    #[doc(hidden)]
    #[must_use]
    pub fn image_allowance(&self, addr: u32) -> Option<u8> {
        let (base, (_, layout)) = self.window_image_at(addr)?;
        let word = ((addr - base) / 4) as usize;
        let register = layout.block().register(word)?;
        Some(layout.allowance(register))
    }

    /// The base of the window that holds `addr`, with the image and layout of the part placed there; `None` where
    /// no window holds `addr` or its part has no image.
    fn window_image_at(&self, addr: u32) -> Option<(u32, WindowImage)> {
        let mut windows = self.windows.iter();
        let (base, _, part) =
            windows.find(|(base, extent, _)| addr.wrapping_sub(*base) < *extent)?;
        let s = crate::slot_id(self.slot_of(part));
        self.machine
            .slot(s)
            .window_image()
            .map(|image| (*base, image))
    }

    // ---------------------------------------------------------------- inputs

    /// The source of the unconnected input `port` drives `value` from now on, or the test core's party on the wire of
    /// the unconnected pin pair `port` does: a value, or a timeline (such as
    /// `Step::now(Level::Low).then_at(t, Level::High)`), whose every change the harness delivers at its instant while
    /// it runs. A new drive of the port replaces the one before.
    ///
    /// A change a drive makes at instant 0 belongs to the start state, so nothing it causes fires a trigger at 0
    /// (timelines.md "Triggers on timelines"): a test whose trigger must fire starts after 0, with `h.advance(..)`
    /// first.
    ///
    /// # Panics
    /// If `port` is a handle of a part outside this harness, or a pin pair that a wire joins (`harness-handle`).
    pub fn drive<P: DrivenPort, K>(&mut self, port: P, value: impl Driven<P::Value, K>) {
        let timeline = drive::sealed::Driven::timeline(value);
        handles::sealed::DrivenPort::drive(&port, self, timeline);
    }

    /// Drives `drive`: its value now at once, its later changes at their instants, in place of the port's drive before.
    fn schedule(&mut self, drive: Box<dyn Scheduled>) {
        let now = self.now();
        let driving = drive.driving();
        self.scheduled.retain(|(_, d)| d.driving() != driving);
        drive.deliver(&mut self.machine, now);
        self.scheduled.push((drive.next_change(now), drive));
        self.delivered();
    }

    /// The number and the host pin of the test core's party on the wire of pin `pin`.
    fn party_of<D: Description, K>(&self, pin: &PinHandle<D, K>) -> (usize, &str) {
        let numbers = pin.number();
        let mut parties = self.wired.pins.iter().enumerate();
        let party = parties.find(|(_, (p, n, _))| p.id() == pin.part().id() && *n == numbers);
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: harness-handle (the test drives and reads the unconnected pins of parts \
                      it placed, whose handles it took before the build)"
        )]
        let (number, (_, _, name)) = party.expect("an unconnected pin of a part of the harness");
        (number, name)
    }

    /// The clock source of the unconnected polled clock input `port` runs at `freq` from now on (`None`: stopped),
    /// its edges continuing from the clock the input holds.
    ///
    /// # Panics
    /// As [`Harness::drive`].
    pub fn clock<D: Description>(
        &mut self,
        port: impl Borrow<InputHandle<D, Clock>>,
        freq: impl Into<Option<Freq>>,
    ) {
        let port = port.borrow();
        let (slot, end) = (self.slot_of(port.part()), port.end());
        let freq = freq.into();
        self.stimulate(Box::new(ClockSource { slot, end, freq }));
    }

    /// The stream source of the unconnected stream input `port` pushes `item` now.
    ///
    /// # Panics
    /// As [`Harness::drive`].
    pub fn push<D: Description, T: StreamItem>(
        &mut self,
        port: impl Borrow<InputHandle<D, Stream<T>>>,
        item: T,
    ) {
        let port = port.borrow();
        let (slot, end) = (self.slot_of(port.part()), port.end());
        let seen = TestCore::of(self.machine.core_mut()).push((slot, end.input));
        self.stimulate(Box::new(StreamSource {
            slot,
            end,
            seen,
            item,
        }));
    }

    /// The source's delivery, at the host-input step of a run that ends now (at the end of `same_instant` inside one).
    fn stimulate(&mut self, source: Box<dyn Source>) {
        self.machine.stimulate(source);
        self.delivered();
    }

    /// A delivery was queued: a run that ends now takes it (at the end of `same_instant` inside one).
    fn delivered(&mut self) {
        if !self.holding {
            self.run(SimDuration::ZERO);
        }
    }

    /// Runs `stimuli` in one instant, now (testing.md "The running harness"): its accesses first, in call order, then
    /// the deliveries of its sources, and the instant's commit once, after all of them. A harness access never comes
    /// before an instant's hardware changes: a test that needs one writes a cycle before.
    ///
    /// It returns the replies of the accesses in their order, once all have completed; the harness's time is then
    /// the last completion. The held accesses complete and repeat in the order of their instants, each at its own.
    ///
    /// ```
    /// use sim_machine::{Harness, Memory, TestPort};
    /// use sim_periph::access::Request;
    /// use sim_periph::model::Reply;
    ///
    /// let mut h = Harness::default().at(0x2000_0000, Memory::new(0x10)).build().unwrap();
    /// let replies = h.same_instant(|s| {
    ///     s.access(Request::write(0x2000_0000, 7));
    ///     s.on(TestPort::P1).access(Request::read(0x2000_0000));
    /// });
    /// assert_eq!(replies, [Reply::ok(0), Reply::ok(7)]);
    /// ```
    ///
    /// # Panics
    /// As [`Harness::access`], if an access never completes.
    pub fn same_instant(
        &mut self,
        stimuli: impl FnOnce(&mut SameInstant<'_>),
    ) -> Vec<Reply<u32, BusError>> {
        self.holding = true;
        let mut s = SameInstant {
            h: self,
            issued: Vec::new(),
        };
        stimuli(&mut s);
        let issued = s.issued;
        self.holding = false;
        self.machine.settle();
        self.run(SimDuration::ZERO);
        let replies = issued.into_iter().map(|issued| self.complete(issued));
        replies.collect()
    }

    /// The mirror end of the connector `port` of a placed part, for a test that plays the partner: its input half,
    /// which takes what the connector gives (`output`, `history`), and its output half, which drives the
    /// connector (`drive`, `push`).
    #[must_use]
    pub fn partner<D: Description, C: WiredConnector>(
        &self,
        port: impl Borrow<ConnectorHandle<D, C>>,
    ) -> Partner<D, C> {
        let (drives, gives) = port.borrow().halves();
        Partner { gives, drives }
    }

    // ---------------------------------------------------------------- outputs

    /// The current value of the output `port`: a value output's value, a clock output's frequency (`None` while it
    /// is stopped); or the current resolution of the wire of the unconnected pin pair
    /// `port` (a pin of `Drive` gives a `Resolved`).
    ///
    /// # Panics
    /// If `port` is a handle of a part outside this harness, or a pin pair that a wire joins (`harness-handle`).
    #[must_use]
    pub fn output<P: ReadPort>(&self, port: P) -> P::Value {
        handles::sealed::ReadPort::read(&port, self)
    }

    /// Every change of the output `port` since the build, with its instant: each changed value of a value output,
    /// each item of a stream output, and each change of a clock output's frequency (its start included).
    ///
    /// # Panics
    /// As [`Harness::output`].
    #[must_use]
    pub fn history<D: Description, V: Recorded>(
        &self,
        port: impl Borrow<OutputHandle<D, V>>,
    ) -> Vec<(Instant, V::Item)> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: harness-handle (a typed handle of a placed part, taken before the build, \
                      has a recorder)"
        )]
        let recorded = self
            .recorded::<D, V>(port.borrow())
            .expect("a recorder of the output");
        recorded.to_vec()
    }

    /// What the recorder of the output `port` recorded; `None` for an output without a recorder (a connected one).
    fn recorded<D: Description, V: Recorded>(
        &self,
        port: &OutputHandle<D, V>,
    ) -> Option<&[(Instant, V::Item)]> {
        let owner = port.part();
        let flat = V::recorded_port::<D::Model>(&port.end());
        let mut recorders = self.wired.recorders.iter();
        let recorder = recorders.find(|(p, at, _)| p.id() == owner.id() && *at == flat);
        recorder.map(|(_, _, recorder)| {
            history::<_, V::Item>(self.machine.slot(SlotId::new(0)), *recorder)
        })
    }

    // ---------------------------------------------------------------- time and machine

    /// Runs for `d`: every entry due up to the end runs, and every change of a driven timeline up to it reaches its
    /// input at its instant.
    ///
    /// The harness starts at instant 0, and every action at 0 belongs to the start state, so nothing it causes fires
    /// a trigger at 0 (timelines.md "Triggers on timelines"): a test whose trigger must fire starts after 0, with
    /// `h.advance(SimDuration::from_ps(1))` before the access or drive that causes it.
    pub fn advance(&mut self, d: SimDuration) {
        let target = self.now().checked_add(d).unwrap_or(Instant::MAX);
        while let Some(t) = self.next_change(target) {
            self.run(t.checked_since(self.now()).unwrap_or(SimDuration::ZERO));
            let (due, later) = std::mem::take(&mut self.scheduled)
                .into_iter()
                .partition::<Vec<_>, _>(|(next, _)| *next == Some(t));
            self.scheduled = later;
            for (_, drive) in due {
                drive.deliver(&mut self.machine, t);
                self.scheduled.push((drive.next_change(t), drive));
            }
            self.run(SimDuration::ZERO);
        }
        self.run(
            target
                .checked_since(self.now())
                .unwrap_or(SimDuration::ZERO),
        );
    }

    /// The first change of a driven timeline up to `target`.
    fn next_change(&self, target: Instant) -> Option<Instant> {
        let changes = self.scheduled.iter().filter_map(|(t, _)| *t);
        changes.filter(|&t| t <= target).min()
    }

    /// Runs the machine for `d`.
    fn run(&mut self, d: SimDuration) {
        // A test core runs no probe and the harness hands out no stop handle: the run reaches its end.
        self.machine.run_idle::<HarnessCore>(d);
        self.take_warnings();
    }

    /// Runs to `t` (not before now): it stops at `t`, every entry due at `t` included.
    pub fn advance_to(&mut self, t: Instant) {
        self.advance(t.checked_since(self.now()).unwrap_or(SimDuration::ZERO));
    }

    /// The current instant.
    #[must_use]
    pub const fn now(&self) -> Instant {
        self.machine.now()
    }

    /// The instant of the next scheduled action of the harness's models; `None` when nothing is due. A test of a
    /// model's laziness reads it to see that the model schedules nothing until it must act.
    ///
    /// ```
    /// # #[sim_regs_macro::model]
    /// # mod bell {
    /// #     use sim_periph::time::{Step, Timeline, TimelineExt};
    /// #     use sim_periph::{Instant, State};
    /// #     pub struct Bell {}
    /// #     struct Model {
    /// #         rang: State<bool>,
    /// #     }
    /// #     impl Model {
    /// #         fn due(&self) -> impl Timeline<Value = bool> {
    /// #             if *self.rang {
    /// #                 Step::now(false).right()
    /// #             } else {
    /// #                 Step::now(false).then_at(Instant::from_ps(5_000), true).left()
    /// #             }
    /// #         }
    /// #         #[on(self.due())]
    /// #         fn ring(&mut self) {
    /// #             *self.rang = true;
    /// #         }
    /// #     }
    /// # }
    /// use sim_machine::Harness;
    /// use sim_periph::{Instant, SimDuration};
    ///
    /// // `Bell` rings once, at 5 ns.
    /// let mut h = Harness::default().join(bell::Bell::default()).build().unwrap();
    /// assert_eq!(h.next_due(), Some(Instant::from_ps(5_000)));
    /// h.advance(SimDuration::from_ps(10_000));
    /// assert_eq!(h.next_due(), None);
    /// ```
    #[must_use]
    pub fn next_due(&self) -> Option<Instant> {
        self.machine.next_due()
    }

    /// The warnings the machine kept since the build, the models' and the framework's, in order.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// The machine's snapshot ([`Machine::snapshot`]).
    ///
    /// # Errors
    /// As [`Machine::snapshot`].
    pub fn snapshot(&self) -> Result<Snapshot, SnapshotError> {
        self.machine.snapshot()
    }

    /// Restores `snapshot` ([`Machine::restore`]): the parts, their outputs and the time, and what the recorders
    /// observed then: the histories and how many items each stream source pushed, so a run from there records what
    /// the run from the snapshot recorded. The drives the test set last go on from the restored time, each with its
    /// timeline's next change after it (a timeline is the test's, not part of a snapshot); the memories' accesses
    /// (every access since the build) and the warnings taken so far stay.
    ///
    /// # Errors
    /// As [`Machine::restore`].
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), SnapshotError> {
        self.machine.restore(snapshot)?;
        let now = self.now();
        for (next, drive) in &mut self.scheduled {
            *next = drive.next_change(now);
        }
        Ok(())
    }

    /// Hands `f` the `Model` of the first placed part whose model is an `M`, read-only. The model's private state,
    /// its cells, is readable only inside the model's module and its children (`<D as Description>::Model` names the
    /// type elsewhere with its `pub` items only).
    ///
    /// # Panics
    /// If no placed part's model is an `M` (`harness-handle`).
    pub fn inspect<M: ModelDef, R>(&self, f: impl FnOnce(&M) -> R) -> R {
        let slots = self.wired.slots.iter();
        let mut models =
            slots.filter_map(|(_, s)| described::<M, _>(self.machine.slot(crate::slot_id(*s))));
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: harness-handle (the test names the model of a part it placed)"
        )]
        let model = models.next().expect("a placed part of the model");
        f(model)
    }

    /// The slot of the placed part whose state is `part`.
    fn slot_of(&self, part: &Rc<PartState>) -> usize {
        let slot = self.wired.slots.iter().find(|(p, _)| p.id() == part.id());
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: harness-handle (the test drives and reads the ports of parts it placed)"
        )]
        let (_, slot) = slot.expect("a part of the harness");
        *slot
    }

    /// Moves the machine's new warnings to the harness's list.
    fn take_warnings(&mut self) {
        let taken = self.machine.take_warnings();
        self.warnings
            .extend(taken.kept.into_iter().map(|w| w.warning));
    }
}

/// A port of the test core to issue an access on ([`Harness::on`], [`SameInstant::on`]).
#[must_use = "`on` issues nothing: its `access` does"]
#[derive(Debug)]
pub struct On<'a, T> {
    issuer: &'a mut T,
    port: TestPort,
}

impl On<'_, Harness> {
    /// [`Harness::access`] through the port.
    ///
    /// # Panics
    /// As [`Harness::access`].
    #[expect(
        clippy::must_use_candidate,
        reason = "as `Harness::access`: a test may make a write for its effect and leave its reply"
    )]
    pub fn access(self, req: Request<Neutral>) -> Reply<u32, BusError> {
        let port = self.issuer.port(self.port);
        self.issuer.issue(&req.issued_by(port))
    }
}

impl On<'_, SameInstant<'_>> {
    /// [`SameInstant::access`] through the port.
    pub fn access(self, req: Request<Neutral>) {
        let port = self.issuer.h.port(self.port);
        self.issuer.issue(&req.issued_by(port));
    }
}

/// The stimuli of one instant ([`Harness::same_instant`]): the harness's accesses and sources, without its time.
pub struct SameInstant<'h> {
    h: &'h mut Harness,
    /// Each access issued, after its first attempt (its answer, or the id of its hold), in issue order.
    issued: Vec<Issued>,
}

impl std::fmt::Debug for SameInstant<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SameInstant")
            .field("now", &self.h.now())
            .finish_non_exhaustive()
    }
}

impl SameInstant<'_> {
    /// [`Harness::access`] in the instant, through the test core's port `P0`: its reply comes back from
    /// [`Harness::same_instant`], once every access of the instant has completed.
    pub fn access(&mut self, req: Request<Neutral>) {
        self.on(TestPort::P0).access(req);
    }

    /// The test core's port `port`, to issue an access on in the instant ([`Harness::on`]).
    pub const fn on(&mut self, port: TestPort) -> On<'_, Self> {
        On { issuer: self, port }
    }

    /// The first attempt of the access `req` (stamped with its port), in the instant; its completion waits for the
    /// end of `same_instant`.
    fn issue(&mut self, req: &Request<Neutral>) {
        let attempt = self.h.attempt(TestAccess::of(req));
        self.issued.push(attempt);
    }

    /// [`Harness::drive`] in the instant.
    ///
    /// # Panics
    /// As [`Harness::drive`].
    pub fn drive<P: DrivenPort, K>(&mut self, port: P, value: impl Driven<P::Value, K>) {
        self.h.drive(port, value);
    }

    /// [`Harness::clock`] in the instant.
    ///
    /// # Panics
    /// As [`Harness::drive`].
    pub fn clock<D: Description>(
        &mut self,
        port: impl Borrow<InputHandle<D, Clock>>,
        freq: impl Into<Option<Freq>>,
    ) {
        self.h.clock(port, freq);
    }

    /// [`Harness::push`] in the instant.
    ///
    /// # Panics
    /// As [`Harness::drive`].
    pub fn push<D: Description, T: StreamItem>(
        &mut self,
        port: impl Borrow<InputHandle<D, Stream<T>>>,
        item: T,
    ) {
        self.h.push(port, item);
    }
}

/// The mirror end of a connector of a placed part ([`Harness::partner`]): a test that plays the partner reads
/// [`Partner::input`] and drives [`Partner::output`] with the harness's own methods.
pub struct Partner<D: Description, C: WiredConnector> {
    /// The connector's output half: what the partner's input half takes.
    gives: OutputHandle<D, C::Out>,
    /// The connector's input half: what the partner's output half drives.
    drives: InputHandle<D, <C::Mirror as Connector>::Out>,
}

impl<D: Description, C: WiredConnector> std::fmt::Debug for Partner<D, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Partner")
            .field("input", &self.gives)
            .field("output", &self.drives)
            .finish()
    }
}

impl<D: Description, C: WiredConnector> Partner<D, C> {
    /// The partner's input half: the connector's output, for [`Harness::output`] and [`Harness::history`].
    #[must_use]
    pub const fn input(&self) -> &OutputHandle<D, C::Out> {
        &self.gives
    }

    /// The partner's output half: the connector's input, for [`Harness::drive`] and [`Harness::push`].
    #[must_use]
    pub const fn output(&self) -> &InputHandle<D, <C::Mirror as Connector>::Out> {
        &self.drives
    }
}

#[cfg(test)]
#[path = "issue_tests.rs"]
mod issue_tests;
