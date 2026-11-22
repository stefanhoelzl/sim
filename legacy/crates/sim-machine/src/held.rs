//! Held accesses (memory-access.md "Replies and latency", promises.md "Accesses"): a master whose access answered
//! with a latency or a stall waits until the access completes or repeats.
//!
//! ```text
//!  access ──► BusError::Timed + the timed slot ──► Hold { completion }
//!                                                   │
//!   At(t):     the answer reaches the master; the master goes on at t
//!   Repeat(t): the attempt is no access; the access repeats at t
//!   no t:      the master waits (a latency on a stopped clock, a stall without a known change)
//! ```
//!
//! A CPU access in a run that waits out a latency, a target's (`At(t)` with its answer) or a middleware step's (its
//! walk paused, [`CpuPause`]), stops its instruction: it does not retire (`Fault::Held`), and the CPU holds until the
//! completion ([`Stopped`]). There a paused walk resumes, the steps behind the pause and the target run, and its
//! answer goes into the instruction's [`Log`], as a target's answer did at the stop. Then, before the core's
//! `on_event`, so an exception waits for the instruction, the instruction runs again as one step, the replay: an
//! access whose address and kind are the log's next entry's is answered from it, once, and every other one is made at
//! the completion's instant and logged, the accesses before the first that waited among them, which so run twice
//! (promises.md "Accesses"). A later access of the replay that waits out a latency stops the instruction again, so
//! each access reaches its target at the completion of the one before. The replay that completes the instruction
//! leaves the CPU at the later of the instruction's own end, its cycles counted from its first start, and the first
//! CPU cycle at or after the last completion; the log goes. The replay keeps time order: it runs at the completion
//! even inside the instruction's own cycles, before the events after it, so each access reaches its target as the
//! state stands at the completion before it, in one run as in split runs.
//!
//! ```text
//!  run:     ldm ─► A waits (pause or At(t)) ─► Fault::Held, Stopped { start }, hold until t
//!  at t:    the paused walk resumes: A's answer ─► Log [A]
//!  replay:  U made again at t, logged ─► A from the log ─► B waits ─► Fault::Held, hold until t'
//!  at t':   B's answer ─► Log [U, A, B]
//!  replay:  U, A, B from the log ─► retires; the CPU at max(start + cycles, the cycle at or after t')
//! ```
//!
//! A stalled instruction does not retire either: its attempt's writes committed, and the instruction runs again at the
//! repeat, its earlier accesses included, after the core's `on_event(Ran)` there, so an exception may come first; a
//! stall in a replay repeats in the next replay instead, the log's answers served, at the CPU position as a repeat in a
//! run: the first CPU cycle at or after the stall's end, and not before where its attempt left the CPU. The events
//! before the instant the hold ends come first, so a clock gated meanwhile resumes the core at its next edge; the CPU
//! acts before the events at that instant.
//!
//! The harness's test core holds its accesses the same way, several at once inside `same_instant`: the machine
//! completes or repeats them in the order of their instants (the first issued first on a tie), each at its own,
//! and keeps the answer of each completed access for the harness by its id ([`TestHold`]).
//!
//! An access of the test core that a middleware step's latency paused on its chain (`Route::after`) holds until
//! the latency's end, `At(t)` without an answer: at `t`, after the events there, its walk resumes (the steps behind
//! the pause, the target, and the response steps back run then), and its answer, a latency, a stall, or another pause
//! holds or ends it as at its first attempt. Each latency of a walk chains from where the one before ended. A stall
//! behind the pause repeats the whole access (promises.md "Accesses"): the repeat walks from the first step, so the
//! latencies in front of the stall count again from the repeat's instant.
//!
//! A stall whose timeline already has its value repeats in its own instant; a repeat there that asks for its own
//! instant again waits for a change instead, so the master never repeats in one instant for ever.
//!
//! A stall also repeats when a cell its attempt read changes, with a known end or without: the machine lists the
//! attempt's reads under the hold's listing ([`Listing`]: one of [`sim_periph::HOLD_BITS`] bits, `EntryIndex::Hold`,
//! past them an id, `EntryIndex::HoldOver`), a flip of one marks the listing, and the master's next plan repeats the
//! access there. The hold's end forgets the listing in every table. A stall whose attempt read a timeline's value
//! repeats at that value's expiry at the latest: the attempt's expiry joins its completion.

use serde::{Deserialize, Serialize};
use sim_periph::__private::{Paused, PausedForm, RequestForm, request_form, request_of_form};
use sim_periph::access::{MasterPort, Neutral, NeutralAttrs};
use sim_periph::{Attrs, CellRef, EntryIndex, HoldIndex, Instant, Request, Response, Size, Ticks};
use sim_types::AccessKind;
use sim_types::track::Completion;

use crate::harness::TestAccess;

/// What holds a master: the completion of its access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Hold {
    completion: Completion,
}

/// The next step of a held master in the run loop, up to the run's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// An event before the hold ends comes first.
    Instant(Instant),
    /// The run ends before the hold does.
    Done,
    /// The hold has no known end: the master waits, and time goes to the next event.
    Wait,
    /// The hold ends at this instant: a latency's master goes on, a stall's access repeats.
    Ends(Instant),
}

/// Where the events at the instant a hold ends go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EventsThere {
    /// After the master: the CPU acts at its position before the events there (instants.md "The order of actions
    /// in one instant").
    After,
    /// Before the master: a harness access comes after the instant's hardware changes (testing.md "The running
    /// harness").
    Before,
}

impl Hold {
    /// The hold of an access made at `now` whose answer completes at `completion`. A stall in the instant
    /// `repeated` of the last repeat that asks for that instant again waits for a change instead.
    pub(crate) fn new(completion: Completion, now: Instant, repeated: Option<Instant>) -> Self {
        let again = completion == Completion::Repeat(Some(now)) && repeated == Some(now);
        Self {
            completion: if again {
                Completion::Repeat(None)
            } else {
                completion
            },
        }
    }

    /// The hold of a stall that a change of a cell its attempts read woke at `at`, with a known end or without: it
    /// repeats there (a change is no repeat that asks for its own instant again).
    pub(crate) const fn woken(at: Instant) -> Self {
        Self {
            completion: Completion::Repeat(Some(at)),
        }
    }

    /// Whether the access repeats when the hold ends (a stall), rather than complete (a latency).
    pub(crate) const fn repeats(self) -> bool {
        matches!(self.completion, Completion::Repeat(_))
    }

    /// The instant the hold ends, if it is known.
    pub(crate) const fn ends(self) -> Option<Instant> {
        match self.completion {
            Completion::At(at) | Completion::Repeat(at) => at,
        }
    }

    /// The next step up to `end`, with `due` the next event up to `end` and the events at the instant the hold ends
    /// placed by `there`.
    pub(crate) fn step(self, due: Option<Instant>, end: Instant, there: EventsThere) -> Step {
        let Some(t) = self.ends() else {
            return Step::Wait;
        };
        let first = |d: Instant| d < t || (d == t && there == EventsThere::Before);
        match due {
            Some(d) if first(d) => Step::Instant(d),
            _ if t > end => Step::Done,
            _ => Step::Ends(t),
        }
    }
}

/// The id of an access of the test core that a latency or a stall holds, which the harness takes its answer by;
/// ids grow in issue order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TestId(u64);

/// Whether the machine keeps the answer of a held access of the test core once it completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keep {
    /// The harness waits for it ([`crate::Machine::take_test_answer`]).
    Answer,
    /// No one takes it: the replay of a logged access, made for its effects.
    Nothing,
}

/// A held access of the test core: its id, the access to repeat, its hold, the answer of its last attempt (the
/// answer of a latency, which the harness gets at the completion; 0 for a stall or a paused walk, which the repeat or
/// the resume answers), the instant of its last repeat, and whether its answer is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TestHold {
    pub(crate) id: TestId,
    pub(crate) access: TestAccess,
    pub(crate) hold: Hold,
    pub(crate) answer: Response,
    pub(crate) repeated: Option<Instant>,
    pub(crate) keep: Keep,
}

impl TestHold {
    /// Its place in the order of the held accesses: the instant its hold ends (last without one), then its id.
    pub(crate) fn order(&self) -> (Instant, TestId) {
        (self.hold.ends().unwrap_or(Instant::MAX), self.id)
    }
}

/// The CPU's instruction that an access waiting out a latency stopped: the CPU position where it first started, and
/// the walk of its access that a step's latency paused, until the walk resumes where the CPU's hold ends. A snapshot
/// keeps it as its form ([`StoppedForm`]).
#[derive(Debug)]
pub(crate) struct Stopped {
    pub(crate) start: Ticks,
    pub(crate) paused: Option<CpuPause>,
}

/// The CPU's access whose walk a step's latency paused: the walk, and the access as the CPU issued it.
#[derive(Debug)]
pub(crate) struct CpuPause {
    pub(crate) walk: Paused<Neutral>,
    pub(crate) issued: Issued,
}

/// A [`Stopped`] as plain data, in a machine's snapshot: the first start, and the paused walk and the access as issued
/// as their forms ([`PausedForm`], [`RequestForm`]) with the instant it was issued at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoppedForm {
    start: Ticks,
    paused: Option<(PausedForm, RequestForm, Instant)>,
}

impl Stopped {
    /// Its form.
    pub(crate) fn form(&self) -> StoppedForm {
        let paused = (self.paused.as_ref()).map(|p| {
            (
                p.walk.form(),
                request_form(&p.issued.neutral()),
                p.issued.at,
            )
        });
        StoppedForm {
            start: self.start,
            paused,
        }
    }

    /// The stopped instruction of `form`; `None` where a request of it has no direction or reason.
    pub(crate) fn from_form(form: &StoppedForm) -> Option<Self> {
        let paused = match &form.paused {
            Some((walk, issued, at)) => Some(CpuPause {
                walk: Paused::from_form(walk)?,
                issued: Issued::of_neutral(&request_of_form(*issued)?, *at),
            }),
            None => None,
        };
        Some(Self {
            start: form.start,
            paused,
        })
    }
}

/// A CPU access as the CPU issued it on its master port `on` at `at`: the address, the size, the written data, and
/// the attributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Issued {
    pub(crate) on: MasterPort,
    pub(crate) addr: u32,
    pub(crate) size: Size,
    pub(crate) data: Option<u32>,
    pub(crate) attrs: NeutralAttrs,
    pub(crate) at: Instant,
}

impl Issued {
    /// The access `req` of the CPU on its master port `on`.
    pub(crate) fn of(on: MasterPort, req: &Request) -> Self {
        Self {
            on,
            addr: req.addr(),
            size: req.size(),
            data: req.data,
            attrs: req.attrs().without_master(),
            at: req.at,
        }
    }

    /// The access `req` as its port's chain walks it ([`Issued::neutral`]), issued at `at`.
    fn of_neutral(req: &sim_periph::access::Request<Neutral>, at: Instant) -> Self {
        let write = req.kind() == sim_periph::access::Kind::Write;
        Self {
            on: req.master(),
            addr: req.addr(),
            size: req.size(),
            data: write.then_some(req.data()),
            attrs: *req.attrs(),
            at,
        }
    }

    /// The access as its port's chain walks it.
    pub(crate) fn neutral(&self) -> sim_periph::access::Request<Neutral> {
        let access = sim_periph::access::Request::new(
            self.attrs.kind,
            self.addr,
            self.size,
            self.data,
            self.attrs,
        );
        access.issued_by(self.on)
    }

    /// The access as the taps see it, its master the port's.
    pub(crate) fn request(&self) -> Request {
        let attrs = Attrs::from_neutral(self.attrs, self.on.into());
        Request::new(self.addr, self.size, self.data, self.at, attrs)
    }

    /// Its key in the log.
    pub(crate) const fn key(&self) -> LogKey {
        LogKey {
            addr: self.addr,
            kind: self.attrs.kind,
        }
    }
}

/// What names an access of an instruction in its log: its address and why it's made. No instruction makes two
/// accesses of one kind at one address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LogKey {
    pub(crate) addr: u32,
    #[serde(with = "why")]
    pub(crate) kind: AccessKind,
}

/// The reason of a logged access in a snapshot, as a code: [`AccessKind`] has no serialized form of its own.
mod why {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
    use sim_periph::__private::{why_code, why_of};
    use sim_types::AccessKind;

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the signature serde's `with` calls"
    )]
    pub(super) fn serialize<S: Serializer>(kind: &AccessKind, s: S) -> Result<S::Ok, S::Error> {
        why_code(*kind).serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<AccessKind, D::Error> {
        let code = u8::deserialize(d)?;
        why_of(code).ok_or_else(|| D::Error::custom("no reason of an access"))
    }
}

/// The answer of an access of a stopped instruction, by its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Logged {
    pub(crate) key: LogKey,
    pub(crate) answer: Response,
}

/// The answers of the accesses of the CPU's stopped instruction, in the order the instruction makes them, from the
/// first that waited out a latency on (the accesses before it run again), and the place of the next one: where a
/// replay serves or logs its next access, and where the answer of the access that stopped it goes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Log {
    entries: Vec<Logged>,
    next: usize,
}

impl Log {
    /// The answer of the access `key` from the next entry, if that is the access's; the replay goes on past it.
    pub(crate) fn serve(&mut self, key: LogKey) -> Option<Response> {
        let entry = self.entries.get(self.next).filter(|e| e.key == key)?;
        self.next += 1;
        Some(entry.answer)
    }

    /// The answer of the access `key`, made now, at the log's place: an access before the first that waited goes in
    /// front of it.
    pub(crate) fn made(&mut self, key: LogKey, answer: Response) {
        self.entries.insert(self.next, Logged { key, answer });
        self.next += 1;
    }

    /// A replay starts at the first entry.
    pub(crate) const fn rewind(&mut self) {
        self.next = 0;
    }

    /// The instruction completed: its log goes, its buffer is kept.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.next = 0;
    }
}

/// What holds the masters of a machine.
#[derive(Debug, Default)]
pub(crate) struct Held {
    /// What holds the CPU (snapshot state).
    pub(crate) cpu: Option<Hold>,
    /// The CPU's instruction that an access waiting out a latency stopped (snapshot state).
    pub(crate) stopped: Option<Stopped>,
    /// The answers of the stopped instruction's accesses (snapshot state).
    pub(crate) log: Log,
    /// The instant of the last repeat of the CPU's held access (snapshot state: a run can end at the repeat instant
    /// before the repeated instruction runs, when no event is due there).
    pub(crate) repeated: Option<Instant>,
    /// The test core's held accesses. Not snapshot state: a machine with one is inside a harness access, at no quiet
    /// point.
    pub(crate) test: Vec<TestHold>,
    /// The answers of the test core's held accesses that completed, until the harness takes them.
    pub(crate) answered: Vec<(TestId, Response)>,
    /// The walks of the test core's held accesses that a step's latency paused, until their hold ends and the walk
    /// resumes. Not snapshot state, as the held accesses aren't.
    pub(crate) paused: Vec<(TestId, Paused<Neutral>)>,
    /// The id last given to a held access of the test core (0: none yet).
    pub(crate) last: u64,
    /// The listings of the holds whose attempts' reads the machine watches, one per held master. Not snapshot
    /// state itself: the CPU's reads are, and a restore lists them again.
    pub(crate) listings: Vec<Listing>,
    /// The id last given to a listing past the bits (0: none yet).
    pub(crate) last_over: u32,
    /// The read lists of ended listings, emptied, for the next ones (kept for their capacity). `pub(crate)` for the
    /// restore, which makes a `Held` of its own fields and the defaults of the others.
    pub(crate) spare: Vec<Vec<CellRef>>,
}

/// The name of a listing in the tables: one of the [`sim_periph::HOLD_BITS`] bits, free among the live listings,
/// while one is; past them an id unique among the live listings past the bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListingId {
    /// A listing kept as a bit (`EntryIndex::Hold`).
    Bit(HoldIndex),
    /// A listing past the bits (`EntryIndex::HoldOver`).
    Over(u32),
}

impl ListingId {
    /// The cache entry the tables list the listing's reads under.
    pub(crate) const fn entry(self) -> EntryIndex {
        match self {
            Self::Bit(i) => EntryIndex::Hold(i),
            Self::Over(id) => EntryIndex::HoldOver(id),
        }
    }
}

/// Which master a listing watches for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holder {
    /// The CPU.
    Cpu,
    /// A held access of the test core.
    Test(TestId),
}

/// The reads of a held master's attempts that the machine lists as readers under the listing's name
/// ([`ListingId::entry`]), unique among the live listings: a change of one wakes the hold. The hold's end forgets
/// the listing in every table, so no reader of an ended hold stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listing {
    pub(crate) holder: Holder,
    pub(crate) id: ListingId,
    pub(crate) reads: Vec<CellRef>,
}

impl Held {
    /// The listing of `holder`, made with a bit no live listing has, or past the bits a new id, if it has none.
    pub(crate) fn listing(&mut self, holder: Holder) -> &mut Listing {
        if let Some(at) = self.listings.iter().position(|l| l.holder == holder) {
            return &mut self.listings[at];
        }
        let used = self.listings.iter().fold(0, |used, l| match l.id {
            ListingId::Bit(i) => used | i.bit(),
            ListingId::Over(_) => used,
        });
        let id = match HoldIndex::free(used) {
            Some(i) => ListingId::Bit(i),
            None => ListingId::Over(self.free_over_id()),
        };
        let reads = self.spare.pop().unwrap_or_default();
        self.listings.push(Listing { holder, id, reads });
        let at = self.listings.len() - 1;
        &mut self.listings[at]
    }

    /// The next id after the last one given that no live listing past the bits has: the counter wraps, and skips
    /// an id still live (a live listing has one of the ids, so one of `len + 1` ids in a row is free).
    #[cold]
    #[inline(never)]
    fn free_over_id(&mut self) -> u32 {
        loop {
            self.last_over = self.last_over.wrapping_add(1);
            let id = ListingId::Over(self.last_over);
            if !self.listings.iter().any(|l| l.id == id) {
                return self.last_over;
            }
        }
    }

    /// Ends the listing of `holder`, if it has one: its bit is free again, as no live listing has it, and its read
    /// list is kept for the next listing. Its name, which the tables forget.
    pub(crate) fn end_listing(&mut self, holder: Holder) -> Option<ListingId> {
        let at = self.listings.iter().position(|l| l.holder == holder)?;
        let Listing { id, mut reads, .. } = self.listings.swap_remove(at);
        reads.clear();
        self.spare.push(reads);
        Some(id)
    }

    /// The name of `holder`'s listing.
    pub(crate) fn listing_id(&self, holder: Holder) -> Option<ListingId> {
        let listing = self.listings.iter().find(|l| l.holder == holder);
        listing.map(|l| l.id)
    }

    /// The paused walk of the test core's held access `id`, taken; `None` for an access no latency paused.
    pub(crate) fn take_paused(&mut self, id: TestId) -> Option<Paused<Neutral>> {
        let at = self.paused.iter().position(|(paused, _)| *paused == id)?;
        Some(self.paused.swap_remove(at).1)
    }

    /// A new id for a held access of the test core.
    pub(crate) fn test_id(&mut self) -> TestId {
        self.last += 1;
        TestId(self.last)
    }

    /// Keeps the answer `answer` of the completed held access `test` for the harness, if it waits for it.
    pub(crate) fn answered(&mut self, test: &TestHold, answer: Response) {
        if test.keep == Keep::Answer {
            self.answered.push((test.id, answer));
        }
    }

    /// The position in `test` of the held access of the test core that completes or repeats first.
    pub(crate) fn first_test(&self) -> Option<usize> {
        let held = self.test.iter().enumerate();
        held.min_by_key(|(_, test)| test.order()).map(|(i, _)| i)
    }
}
