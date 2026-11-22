//! The place store's ids where a generation wraps: an old id can name only a live place, which walks again; and a
//! place whose rules read a timeline goes at its next change, where the access walks again.

use super::*;
use crate::access::BusError;
use crate::time::Latency;

/// A target that answers a read with its rebased address and counts its answers; no step runs on it.
#[derive(Default)]
struct Echo {
    answers: u32,
}

impl Parts<Neutral> for Echo {
    fn run<R>(
        &mut self,
        _: usize,
        _: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, BusError> {
        Err(BusError::Denied)
    }

    fn rules(&mut self, _: usize, _: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        None
    }

    fn answer(&mut self, _: usize, req: &Request<Neutral>, _: u32) -> Reply<u32, BusError> {
        self.answers += 1;
        Reply::ok(req.addr())
    }
}

/// The access of `chain`, number 0, table 0, to `0x104`, through an output over `0x100..0x200`: its reply and the id
/// of the place it kept, if it kept one.
fn read(chain: &mut Chain<Neutral>, parts: &mut Echo) -> (Reply<u32, BusError>, Option<PlaceId>) {
    let (reply, kept) = chain.access(
        parts,
        (0, 0),
        (&Request::read(0x104), Instant::ZERO),
        0x100..0x200,
    );
    (reply.into_reply().unwrap(), kept.kept().map(|(id, _)| id))
}

#[test]
fn a_wrapped_generation_drops_at_most_a_live_place_that_walks_again() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Echo::default());
    let (first, old) = read(&mut chain, &mut parts);
    let old = old.unwrap();
    assert_eq!((first, old.generation()), (Reply::ok(4), 0));
    chain.store.slots[0].generation = u32::MAX;
    chain.drop_place(PlaceId::of(0, 0, u32::MAX));
    let (again, live) = read(&mut chain, &mut parts);
    assert_eq!(
        (again, live.map(PlaceId::generation)),
        (Reply::ok(4), Some(0)),
        "the generation wrapped to the old id's"
    );
    chain.drop_place(old);
    assert_eq!(
        chain.places(0).count(),
        0,
        "the old id dropped the live place"
    );
    let answers = parts.answers;
    assert_eq!(
        read(&mut chain, &mut parts).0,
        Reply::ok(4),
        "the same answer"
    );
    assert_eq!(parts.answers, answers + 1, "from a walk again");
}

#[test]
fn a_drop_of_a_slot_drops_its_place_whatever_its_generation() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Echo::default());
    let id = read(&mut chain, &mut parts).1.unwrap();
    chain.drop_slot(PlaceId::of(0, 0, id.generation().wrapping_add(7)));
    assert_eq!(chain.places(0).count(), 0);
    chain.drop_slot(id);
    assert_eq!(chain.places(0).count(), 0, "an empty slot stays empty");
}

#[test]
fn a_place_id_names_its_slot_in_seven_bytes() {
    assert_eq!(std::mem::size_of::<PlaceId>(), 7);
    assert_eq!(std::mem::size_of::<crate::EntryIndex>(), 8);
    let id = PlaceId::of(3, 5, 9);
    assert_eq!(
        (id.chain(), id.slot_index()),
        (3, 3 * u32::from(PLACES) + 5)
    );
}

#[test]
fn an_id_names_the_last_chain_an_owner_can_number() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Echo::default());
    let (_, kept) = chain.access(
        &mut parts,
        (0xFFFF, 0),
        (&Request::read(0x104), Instant::ZERO),
        0x100..0x200,
    );
    let id = kept.kept().map(|(id, _)| id).unwrap();
    assert_eq!(id.chain(), 0xFFFF);
    assert_eq!(PlaceId::from_bits(id.to_bits()), id, "the id round-trips");
}

/// A target behind an access rule that reads a timeline whose next change is at 1000 ps: it counts the runs of its
/// rule, which only a walk asks.
#[derive(Default)]
struct Ruled {
    rules: u32,
}

impl Parts<Neutral> for Ruled {
    fn run<R>(
        &mut self,
        _: usize,
        _: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, BusError> {
        Err(BusError::Denied)
    }

    fn rules(&mut self, _: usize, _: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        self.rules += 1;
        track::expire(Instant::from_ps(1000));
        None
    }

    fn answer(&mut self, _: usize, req: &Request<Neutral>, _: u32) -> Reply<u32, BusError> {
        Reply::ok(req.addr())
    }
}

/// A target behind access rules that hide the bits `hidden`, and read the attributes if `attrs` and a timeline
/// whose next change is at 1000 ps if `timed`.
#[derive(Clone, Copy)]
struct Shaped {
    hidden: u32,
    attrs: bool,
    timed: bool,
}

impl Parts<Neutral> for Shaped {
    fn run<R>(
        &mut self,
        _: usize,
        _: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, BusError> {
        Err(BusError::Denied)
    }

    fn rules(&mut self, _: usize, req: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        if self.attrs {
            let _ = req.attrs();
        }
        if self.timed {
            track::expire(Instant::from_ps(1000));
        }
        Some(Ok(self.hidden))
    }

    fn answer(&mut self, _: usize, req: &Request<Neutral>, _: u32) -> Reply<u32, BusError> {
        Reply::ok(req.addr())
    }
}

/// A place serves every access of its range alike only where it keeps the forward to its target with nothing hidden,
/// for no attribute value, and with no expiry: then its shift from the accessed address to the target's is that of
/// its forward (0 without a step); a place behind rules that hide bits, read the attributes, or read a timeline
/// gives none.
#[test]
fn a_place_forwards_alike_only_with_nothing_hidden_keyed_or_expiring() {
    let shift = |mut parts: Shaped| {
        let mut chain = Chain::new(Vec::new(), 0, 0x100);
        let req = (&Request::read(0x104), Instant::ZERO);
        let (_, kept) = chain.access(&mut parts, (0, 0), req, 0x100..0x200);
        assert!(kept.kept().is_some(), "a place is kept");
        chain.places(0).next().and_then(Place::forward_shift)
    };
    let plain = Shaped {
        hidden: 0,
        attrs: false,
        timed: false,
    };
    assert_eq!(shift(Shaped { ..plain }), Some(0));
    assert_eq!(
        shift(Shaped {
            hidden: 0xFF,
            ..plain
        }),
        None,
        "hidden bits"
    );
    assert_eq!(
        shift(Shaped {
            attrs: true,
            ..plain
        }),
        None,
        "an attribute value"
    );
    assert_eq!(
        shift(Shaped {
            timed: true,
            ..plain
        }),
        None,
        "an expiry"
    );
}

/// A place kept for an attribute value serves every access of its range with that value alike: its keyed shift
/// names the value, and a place that read no attribute names none; hidden bits or an expiry give no keyed shift.
#[test]
fn a_keyed_place_forwards_alike_for_its_attribute_value() {
    let keyed = |mut parts: Shaped| {
        let mut chain = Chain::new(Vec::new(), 0, 0x100);
        let req = Request::read(0x104);
        let attrs = *req.attrs_unrecorded();
        let (_, kept) = chain.access(&mut parts, (0, 0), (&req, Instant::ZERO), 0x100..0x200);
        assert!(kept.kept().is_some(), "a place is kept");
        let place = chain.places(0).next().expect("the kept place");
        (place.keyed_shift().map(|(s, a)| (s, a.copied())), attrs)
    };
    let plain = Shaped {
        hidden: 0,
        attrs: false,
        timed: false,
    };
    let (read, attrs) = keyed(Shaped {
        attrs: true,
        ..plain
    });
    assert_eq!(read, Some((0, Some(attrs))), "kept for its value");
    assert_eq!(keyed(plain).0, Some((0, None)), "kept for none");
    let hidden = Shaped {
        hidden: 0xFF,
        attrs: true,
        ..plain
    };
    let timed = Shaped {
        timed: true,
        attrs: true,
        ..plain
    };
    assert_eq!((keyed(hidden).0, keyed(timed).0), (None, None));
}

/// A step that forwards each access `shift` bytes on, as a word if `widen`.
struct Forward {
    shift: u32,
    widen: bool,
}

impl Middleware<Neutral> for Forward {
    fn request(
        &self,
        _: &mut dyn Any,
        _: &mut Effects<'_>,
        req: &Request<Neutral>,
    ) -> Route<Neutral> {
        let moved = req.with_addr(req.addr() + self.shift);
        Route::forward(if self.widen {
            moved.with_size(sim_types::Size::Word, u32::MAX)
        } else {
            moved
        })
    }

    fn response(
        &self,
        _: &mut dyn Any,
        _: &mut Effects<'_>,
        _: &Request<Neutral>,
        reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        reply
    }
}

/// A place that keeps a step's forward gives the forward's shift of the address; one whose forward changes the size
/// of the access gives none, as its target sees other bytes than the accessed ones.
#[test]
fn a_place_gives_its_forward_s_shift_and_none_for_another_size() {
    let shift = |forward: Forward| {
        let step = Step::new(0, ResponseStep::Default, Arc::new(forward));
        let mut chain = Chain::new(vec![step], 0, 0x100);
        let half = Request::read(0x104).with_size(sim_types::Size::Half, 0xFFFF);
        let req = (&half, Instant::ZERO);
        let (_, kept) = chain.access(&mut Handing::default(), (0, 0), req, 0x100..0x200);
        assert!(kept.kept().is_some(), "a place is kept");
        chain.places(0).next().and_then(Place::forward_shift)
    };
    let (moved, widened) = (
        Forward {
            shift: 8,
            widen: false,
        },
        Forward {
            shift: 0,
            widen: true,
        },
    );
    assert_eq!((shift(moved), shift(widened)), (Some(8), None));
}

/// The rules' expiry is the place's: the place serves until 1000 ps and goes there, and the access walks again.
#[test]
fn a_place_goes_at_the_expiry_its_rules_read() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Ruled::default());
    let mut read_at = |ps| {
        let req = (&Request::read(0x104), Instant::from_ps(ps));
        let (went, _) = chain.access(&mut parts, (0, 0), req, 0x100..0x200);
        (went.into_reply().unwrap(), parts.rules)
    };
    assert_eq!(read_at(0), (Reply::ok(4), 1), "the first access walks");
    assert_eq!(
        read_at(999),
        (Reply::ok(4), 1),
        "the place serves before its expiry"
    );
    assert_eq!(
        read_at(1000),
        (Reply::ok(4), 2),
        "at its expiry the access walks again"
    );
}

/// Middleware whose model is the count of its request step's runs. Each request run reads the machine cell of its
/// number, and the response step the cell 100 more. If `warn_first`, the request step and the response step each
/// warn at the first run, so each acts and a call runs it again. The request step stalls at the runs in
/// `request_stalls` and the response step at those in `response_stalls` (no known end); otherwise they pass the
/// access and its reply on.
struct Script {
    warn_first: bool,
    request_stalls: &'static [u32],
    response_stalls: &'static [u32],
}

/// A stall without a known end.
fn stall() -> Reply<u32, BusError> {
    Reply::stall_until(&crate::time::Step::now(true), false)
}

impl Middleware<Neutral> for Script {
    fn request(
        &self,
        model: &mut dyn Any,
        fx: &mut Effects<'_>,
        _: &Request<Neutral>,
    ) -> Route<Neutral> {
        let runs = model_of::<u32>(model);
        *runs += 1;
        track::read_in(Table::Machine, *runs);
        if self.warn_first && *runs == 1 {
            fx.warn(crate::Warning::Model {
                model: "Script",
                name: "First",
            });
        }
        if self.request_stalls.contains(runs) {
            return Route::answer(stall());
        }
        Route::pass()
    }

    fn response(
        &self,
        model: &mut dyn Any,
        fx: &mut Effects<'_>,
        _: &Request<Neutral>,
        reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        let runs = *model_of::<u32>(model);
        track::read_in(Table::Machine, 100 + runs);
        if self.warn_first && runs == 1 {
            fx.warn(crate::Warning::Model {
                model: "Script",
                name: "FirstReply",
            });
        }
        if self.response_stalls.contains(&runs) {
            return stall();
        }
        reply
    }
}

/// The parts of a chain of one [`Script`] step in front of an echoing target: the step's run count, the warnings,
/// and the reads each step that made an access timed handed over.
#[derive(Default)]
struct Handing {
    runs: u32,
    warnings: Vec<crate::Warning>,
    handed: Vec<Vec<Read>>,
}

impl Parts<Neutral> for Handing {
    fn run<R>(
        &mut self,
        _: usize,
        run: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, BusError> {
        Ok(run(&mut self.runs, &mut Effects::new(&mut self.warnings)))
    }

    fn rules(&mut self, _: usize, _: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        None
    }

    fn answer(&mut self, _: usize, req: &Request<Neutral>, _: u32) -> Reply<u32, BusError> {
        Reply::ok(req.addr())
    }

    fn attempt_reads(&mut self, reads: &[Read]) {
        self.handed.push(reads.to_vec());
    }
}

/// A chain of one [`Script`] step, its response step written, in front of target 0 at `0x100`.
fn scripted(script: Script) -> Chain<Neutral> {
    let step = Step::new(0, ResponseStep::Written, Arc::new(script));
    Chain::new(vec![step], 0, 0x100)
}

/// The access of `chain` to `0x104` with `parts`: its reply.
fn scripted_read<P: Parts<Neutral>>(
    chain: &mut Chain<Neutral>,
    parts: &mut P,
) -> Reply<u32, BusError> {
    let req = (&Request::read(0x104), Instant::ZERO);
    let went = chain.access(parts, (0, 0), req, 0x100..0x200).0;
    went.into_reply().unwrap()
}

/// A read of the machine cell `cell`, and the mark cell a stall's instant names.
fn handed(cell: u32) -> Vec<Read> {
    let at = |cell| Read {
        table: Table::Machine,
        cell,
    };
    vec![at(cell), at(track::MARK_CELL)]
}

/// A request step that stalls in a walk hands its own reads; its response step, which passes the stall on, hands
/// none.
#[test]
fn a_walk_hands_the_reads_of_the_step_that_stalls() {
    let mut chain = scripted(Script {
        warn_first: false,
        request_stalls: &[1],
        response_stalls: &[],
    });
    let mut parts = Handing::default();
    assert_eq!(scripted_read(&mut chain, &mut parts), stall());
    assert_eq!(parts.handed, [handed(1)]);
}

/// A step that runs again in the call of a place whose walk it stalled, and stalls there again, hands that run's
/// reads: the first access walks and stalls (the place it keeps is a call), the second is the place's call, whose
/// request step stalls again; a third, whose response step stalls, hands the response step's reads.
#[test]
fn a_call_hands_the_reads_of_the_step_that_stalls() {
    let mut chain = scripted(Script {
        warn_first: true,
        request_stalls: &[1, 2],
        response_stalls: &[3],
    });
    let mut parts = Handing::default();
    assert_eq!(scripted_read(&mut chain, &mut parts), stall());
    assert_eq!(chain.places(0).count(), 1, "a call place");
    assert_eq!(parts.handed, [handed(1)], "the walk's");
    assert_eq!(scripted_read(&mut chain, &mut parts), stall());
    assert_eq!(parts.handed[1], handed(2), "the call's request step's");
    assert_eq!(scripted_read(&mut chain, &mut parts), stall());
    assert_eq!(parts.handed[2], handed(103), "the call's response step's");
}

/// The reads of an access of `chain` with `parts` that land in a walk around it: the reads of the steps a call runs
/// outside a walk frame of its own.
fn read_in_a_walk(chain: &mut Chain<Neutral>, parts: &mut Handing) -> Vec<Read> {
    let mut outer = Vec::new();
    track::walk(Table::Machine, &mut outer, || scripted_read(chain, parts));
    outer
}

/// A call runs every step it runs in a walk frame of its own, whether or not the place's walk was timed: no read of a
/// step lands in a walk around the access.
#[test]
fn a_call_runs_every_step_in_a_walk_frame_of_its_own() {
    for request_stalls in [&[][..], &[1]] {
        let mut chain = scripted(Script {
            warn_first: true,
            request_stalls,
            response_stalls: &[],
        });
        let mut parts = Handing::default();
        let _first = scripted_read(&mut chain, &mut parts);
        let reads = read_in_a_walk(&mut chain, &mut parts);
        assert_eq!(reads, [], "stalls at {request_stalls:?}");
    }
}

/// Middleware whose response step only marks the instant (as a reply's latency reads it) and passes the reply on;
/// its model counts the response step's runs.
struct Marking;

impl Middleware<Neutral> for Marking {
    fn request(
        &self,
        _: &mut dyn Any,
        _: &mut Effects<'_>,
        _: &Request<Neutral>,
    ) -> Route<Neutral> {
        Route::pass()
    }

    fn response(
        &self,
        model: &mut dyn Any,
        _: &mut Effects<'_>,
        _: &Request<Neutral>,
        reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        *model_of::<u32>(model) += 1;
        track::unmemoizable();
        reply
    }
}

/// A response step that marks the instant reads no reply value: the walk runs it with its probe, as a step that may
/// be an identity (a read of the reply's value would rule that out, and the probe with it), and since it passes the
/// reply on unchanged, the place's access runs it no more.
#[test]
fn a_mark_of_the_instant_is_no_read_of_the_reply() {
    let step = Step::new(0, ResponseStep::Written, Arc::new(Marking));
    let mut chain = Chain::new(vec![step], 0, 0x100);
    let mut parts = Handing::default();
    assert_eq!(scripted_read(&mut chain, &mut parts), Reply::ok(4));
    assert_eq!(parts.runs, 2, "the walk's answer and its probe");
    assert_eq!(scripted_read(&mut chain, &mut parts), Reply::ok(4));
    assert_eq!(parts.runs, 2, "the place skips it");
}

/// A response step that stalls in a walk hands its reads, and the call of the place it leaves runs it in a walk
/// frame, so its stall there hands that run's reads.
#[test]
fn a_walk_hands_the_reads_of_a_response_step_that_stalls() {
    let mut chain = scripted(Script {
        warn_first: false,
        request_stalls: &[],
        response_stalls: &[1],
    });
    let mut parts = Handing::default();
    assert_eq!(scripted_read(&mut chain, &mut parts), stall());
    assert_eq!(parts.handed, [handed(101)]);
    assert_eq!(scripted_read(&mut chain, &mut parts), stall());
    assert_eq!(
        parts.handed[1],
        handed(101),
        "the call's run (the request step, which passed, ran once)"
    );
}

/// An owner without held accesses drops a step's reads: the access still answers its stall.
#[test]
fn an_owner_without_holds_drops_a_steps_reads() {
    /// [`Handing`] without its own `attempt_reads`.
    struct Silent(Handing);

    impl Parts<Neutral> for Silent {
        fn run<R>(
            &mut self,
            part: usize,
            run: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
        ) -> Result<R, BusError> {
            self.0.run(part, run)
        }

        fn rules(
            &mut self,
            target: usize,
            req: &Request<Neutral>,
        ) -> Option<Result<u32, BusError>> {
            self.0.rules(target, req)
        }

        fn answer(
            &mut self,
            target: usize,
            req: &Request<Neutral>,
            hidden: u32,
        ) -> Reply<u32, BusError> {
            self.0.answer(target, req, hidden)
        }
    }

    let mut chain = scripted(Script {
        warn_first: false,
        request_stalls: &[1],
        response_stalls: &[],
    });
    let mut parts = Silent(Handing::default());
    assert_eq!(scripted_read(&mut chain, &mut parts), stall());
    assert_eq!(parts.0.handed, Vec::<Vec<Read>>::new());
}

// ---------------------------------------------------------------- a latency pauses the access

/// An edge every 10 ps (`Clock::root()` counts picoseconds).
fn tens() -> crate::time::Anchored<crate::Clock> {
    crate::time::check::anchor(crate::Clock::root().divide(10))
}

/// Middleware that logs its request step as `name>` and its response step as `<name` in the parts' log (its model),
/// and at the runs of its request step in `delays` passes the access on after one edge of [`tens`], or forwards it
/// `forward` bytes on if set. The first run warns if `warn_first`, so the step acts and runs in each call. A step
/// with `expires` reads a timeline whose next change is at that instant (ps), and one that `stalls` answers a stall
/// without a known end instead of its route.
struct Lag {
    name: &'static str,
    delays: &'static [usize],
    forward: Option<u32>,
    warn_first: bool,
    expires: Option<u64>,
    stalls: bool,
}

impl Lag {
    const fn new(name: &'static str, delays: &'static [usize]) -> Self {
        Self {
            name,
            delays,
            forward: None,
            warn_first: false,
            expires: None,
            stalls: false,
        }
    }
}

impl Middleware<Neutral> for Lag {
    fn request(
        &self,
        model: &mut dyn Any,
        fx: &mut Effects<'_>,
        req: &Request<Neutral>,
    ) -> Route<Neutral> {
        let log = model_of::<Vec<String>>(model);
        log.push(format!("{}>", self.name));
        let runs = log
            .iter()
            .filter(|e| **e == format!("{}>", self.name))
            .count();
        if self.warn_first && runs == 1 {
            fx.warn(crate::Warning::Model {
                model: "Lag",
                name: "First",
            });
        }
        if let Some(ps) = self.expires {
            track::expire(Instant::from_ps(ps));
        }
        if self.stalls {
            return Route::answer(stall());
        }
        let route = self.forward.map_or_else(Route::pass, |by| {
            Route::forward(req.with_addr(req.addr() + by))
        });
        if self.delays.contains(&runs) {
            return route.after(Latency::edges(&tens(), 1));
        }
        route
    }

    fn response(
        &self,
        model: &mut dyn Any,
        _: &mut Effects<'_>,
        _: &Request<Neutral>,
        reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        model_of::<Vec<String>>(model).push(format!("<{}", self.name));
        reply
    }
}

/// Parts whose every step logs into one log, before an echoing target that logs `target`.
#[derive(Default)]
struct Logged {
    log: Vec<String>,
    warnings: Vec<crate::Warning>,
}

impl Parts<Neutral> for Logged {
    fn run<R>(
        &mut self,
        _: usize,
        run: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, BusError> {
        Ok(run(&mut self.log, &mut Effects::new(&mut self.warnings)))
    }

    fn rules(&mut self, _: usize, _: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        None
    }

    fn answer(&mut self, _: usize, req: &Request<Neutral>, _: u32) -> Reply<u32, BusError> {
        self.log.push("target".to_owned());
        Reply::ok(req.addr())
    }
}

/// A chain of `lags` in path order, each with its response step, in front of target 0 at `0x100`.
fn lagged(lags: Vec<Lag>) -> Chain<Neutral> {
    let steps = lags.into_iter().enumerate();
    let steps = steps.map(|(i, lag)| Step::new(i, ResponseStep::Written, Arc::new(lag)));
    Chain::new(steps.collect(), 0, 0x100)
}

/// The access of `chain`, number 3, to `0x104`, at 0: where it went, and whether it kept a place.
fn lagged_read(chain: &mut Chain<Neutral>, parts: &mut Logged) -> (Went<Neutral>, bool) {
    let req = (&Request::read(0x104), Instant::ZERO);
    let (went, kept) = chain.access(parts, (3, 0), req, 0x100..0x200);
    (went, kept.kept().is_some())
}

/// A step that passes after a latency pauses the access there: nothing behind it runs; the pause names its chain and
/// the latency's end. The resume runs the step behind it, the target, and the response steps back, the paused step's
/// included.
#[test]
fn a_latency_pauses_the_walk_and_its_resume_runs_the_rest() {
    let mut chain = lagged(vec![Lag::new("a", &[1]), Lag::new("b", &[])]);
    let mut parts = Logged::default();
    let (went, _) = lagged_read(&mut chain, &mut parts);
    assert_eq!(
        format!("{went:?}"),
        "Paused(Paused { chain: 3, at: Some(Instant(10)), next: 1, .. })"
    );
    let paused = went.into_reply().unwrap_err();
    assert_eq!(
        (paused.chain(), paused.at()),
        (3, Some(Instant::from_ps(10)))
    );
    assert_eq!(parts.log, ["a>"]);
    let resumed = chain.resume(&mut parts, paused);
    assert_eq!(format!("{resumed:?}"), "Answered(Reply(Ok(4)))");
    assert_eq!(resumed.into_reply().unwrap(), Reply::ok(4));
    assert_eq!(parts.log, ["a>", "b>", "target", "<b", "<a"]);
}

/// A route with a latency keeps the place its walk left, a call: a later access is served from it, which runs the
/// step with the latency again (not the pure step in front of it, which the place keeps) and pauses there at the same
/// latency's end; its resume runs the rest.
#[test]
fn a_place_keeps_its_routes_latency() {
    let mut chain = lagged(vec![Lag::new("p", &[]), Lag::new("a", &[1, 2, 3])]);
    let mut parts = Logged::default();
    let (first, kept) = lagged_read(&mut chain, &mut parts);
    assert!(kept, "the walk that paused keeps its place");
    assert_eq!(chain.places(0).count(), 1);
    let resumed = chain.resume(&mut parts, first.into_reply().unwrap_err());
    assert_eq!(resumed.into_reply().unwrap(), Reply::ok(4));
    assert_eq!(parts.log, ["p>", "a>", "target", "<a", "<p"]);
    parts.log.clear();
    let (again, kept) = lagged_read(&mut chain, &mut parts);
    assert!(!kept, "served from the place");
    let paused = again.into_reply().unwrap_err();
    assert_eq!(paused.at(), Some(Instant::from_ps(10)), "the same latency");
    assert_eq!(parts.log, ["a>"], "only the step with the latency ran");
    let resumed = chain.resume(&mut parts, paused);
    assert_eq!(resumed.into_reply().unwrap(), Reply::ok(4));
    assert_eq!(parts.log, ["a>", "target", "<a", "<p"]);
}

/// Middleware that passes every access on after one edge of [`tens`], and parts that run it and echo the address:
/// neither allocates.
struct Late;

impl Middleware<Neutral> for Late {
    fn request(
        &self,
        _: &mut dyn Any,
        _: &mut Effects<'_>,
        _: &Request<Neutral>,
    ) -> Route<Neutral> {
        Route::pass().after(Latency::edges(&tens(), 1))
    }

    fn response(
        &self,
        _: &mut dyn Any,
        _: &mut Effects<'_>,
        _: &Request<Neutral>,
        reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        reply
    }
}

/// Parts that run a step on no state and echo the rebased address.
#[derive(Default)]
struct Quiet {
    warnings: Vec<crate::Warning>,
}

impl Parts<Neutral> for Quiet {
    fn run<R>(
        &mut self,
        _: usize,
        run: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, BusError> {
        Ok(run(&mut (), &mut Effects::new(&mut self.warnings)))
    }

    fn rules(&mut self, _: usize, _: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        None
    }

    fn answer(&mut self, _: usize, req: &Request<Neutral>, _: u32) -> Reply<u32, BusError> {
        Reply::ok(req.addr())
    }
}

/// An access through two latencies in a row allocates nothing once the chain's buffers are warm: a resume gives
/// the pause's buffers back to the chain, and the next pause, the one behind it included, takes them
/// (coding-guidelines.md "Runtime hygiene").
#[test]
fn a_paused_access_in_steady_state_allocates_nothing() {
    let late = |i| Step::new(i, ResponseStep::Written, Arc::new(Late));
    let mut chain = Chain::new(vec![late(0), late(1)], 0, 0x100);
    let mut parts = Quiet::default();
    let access = |chain: &mut Chain<Neutral>, parts: &mut Quiet| {
        let req = (&Request::read(0x104), Instant::ZERO);
        let first = chain.access(parts, (0, 0), req, 0x100..0x200).0;
        let again = chain.resume(parts, first.into_reply().unwrap_err());
        chain.resume(parts, again.into_reply().unwrap_err())
    };
    for _ in 0..2 {
        access(&mut chain, &mut parts);
    }
    let mut answer = None;
    let allocations = allocation_counter::measure(|| {
        answer = Some(access(&mut chain, &mut parts).into_reply());
    });
    assert_eq!(answer.map(Result::ok), Some(Some(Reply::ok(4))));
    assert_eq!(allocations.count_total, 0);
}

/// The chain `a`, `b` (forwards 0x10 on), `c`, whose `a` and `b` pass after a latency at their first run, the parts
/// it runs on, and its access paused at `a`.
fn paused_at_a() -> (Chain<Neutral>, Logged, Paused<Neutral>) {
    let forwards = Lag {
        forward: Some(0x10),
        ..Lag::new("b", &[1])
    };
    let mut chain = lagged(vec![Lag::new("a", &[1]), forwards, Lag::new("c", &[])]);
    let mut parts = Logged::default();
    let paused = lagged_read(&mut chain, &mut parts)
        .0
        .into_reply()
        .unwrap_err();
    (chain, parts, paused)
}

/// The form `form` with the value at `path` (keys, or indices of lists) replaced by `value`, through its serialized
/// form.
fn damaged(form: &PausedForm, path: &[&str], value: serde_json::Value) -> PausedForm {
    let mut json = serde_json::to_value(form).unwrap();
    let mut at = &mut json;
    for key in path {
        at = match key.parse::<usize>() {
            Ok(i) => &mut at[i],
            Err(_) => &mut at[*key],
        };
    }
    *at = value;
    serde_json::from_value(json).unwrap()
}

/// A paused access reads back from its form (`PausedForm`), which is plain data, and the paused access read back
/// resumes alike, the pause behind a forward too: its form keeps the forwarded request, and the resume's answer is
/// the forwarded request's.
#[test]
fn a_paused_access_reads_back_from_its_form() {
    let (mut chain, mut parts, paused) = paused_at_a();
    let form = paused.form();
    let json = serde_json::to_value(&form).unwrap();
    assert_eq!(serde_json::from_value::<PausedForm>(json).unwrap(), form);
    let read = Paused::from_form(&form).unwrap();
    assert_eq!(read.form(), form, "read back");
    let again = chain.resume(&mut parts, read).into_reply().unwrap_err();
    assert_ne!(
        again.form(),
        form,
        "the pause at the next step, behind a forward"
    );
    let read = Paused::from_form(&again.form()).unwrap();
    assert_eq!(read.form(), again.form(), "the forward kept");
    let answer = chain.resume(&mut parts, read).into_reply().unwrap();
    assert_eq!(answer, Reply::ok(0x14), "the forwarded request, rebased");
}

/// A form whose request, a passed step's request, or a passed step's forward has no direction or no reason reads
/// back as no paused access.
#[test]
fn a_form_with_a_request_of_no_kind_reads_back_as_nothing() {
    let (mut chain, mut parts, paused) = paused_at_a();
    let behind = chain.resume(&mut parts, paused).into_reply().unwrap_err();
    let form = behind.form();
    for path in [
        &["req", "kind"][..],
        &["req", "why"],
        &["back", "0", "req", "kind"],
        &["back", "0", "forwarded", "why"],
    ] {
        let bad = damaged(&form, path, 9.into());
        assert!(Paused::from_form(&bad).is_none(), "{path:?}");
    }
}

/// A paused access fits the chain it paused on, at its last step's request (`next` = the steps) too, and so does its
/// pause behind a forward; one that goes on past the chain's steps, or passed a step the chain doesn't have, doesn't.
#[test]
fn a_paused_access_fits_its_chain_only() {
    let (mut chain, mut parts, paused) = paused_at_a();
    assert!(chain.fits(&paused));
    let form = paused.form();
    let fits = |path: &[&str], value: usize| {
        chain.fits(&Paused::from_form(&damaged(&form, path, value.into())).unwrap())
    };
    assert!(fits(&["next"], 3), "at the target, behind the last step");
    assert!(!fits(&["next"], 4), "past the steps");
    assert!(!fits(&["back", "0", "k"], 3), "a step it doesn't have");
    let again = chain.resume(&mut parts, paused).into_reply().unwrap_err();
    assert!(chain.fits(&again));
}

/// A resumed access pauses again at the next step with a latency, a forward's here; the second resume answers the
/// forwarded request, and the reply goes back through both pauses' steps, the inner first.
#[test]
fn a_resumed_access_pauses_again_at_the_next_latency() {
    let forwards = Lag {
        forward: Some(0x10),
        ..Lag::new("b", &[1])
    };
    let mut chain = lagged(vec![Lag::new("a", &[1]), forwards, Lag::new("c", &[])]);
    let mut parts = Logged::default();
    let paused = lagged_read(&mut chain, &mut parts)
        .0
        .into_reply()
        .unwrap_err();
    let again = chain.resume(&mut parts, paused).into_reply().unwrap_err();
    assert_eq!(
        again.at(),
        Some(Instant::from_ps(10)),
        "one edge from the resume's instant"
    );
    assert_eq!(parts.log, ["a>", "b>"]);
    let answer = chain.resume(&mut parts, again).into_reply().unwrap();
    assert_eq!(answer, Reply::ok(0x14), "the forwarded request, rebased");
    assert_eq!(parts.log, ["a>", "b>", "c>", "target", "<c", "<b", "<a"]);
}

/// A step that runs in a call of its place and passes after a latency there pauses the call: the first access walks
/// without a latency and keeps a call (the step warned), the second pauses at the step, and its resume runs the rest:
/// every step behind the pause, and in front of it only what the call runs.
#[test]
fn a_latency_in_a_call_pauses_it() {
    let acts = Lag {
        warn_first: true,
        ..Lag::new("a", &[2])
    };
    let mut chain = lagged(vec![acts, Lag::new("b", &[])]);
    let mut parts = Logged::default();
    let (first, kept) = lagged_read(&mut chain, &mut parts);
    assert_eq!((first.into_reply().unwrap(), kept), (Reply::ok(4), true));
    let walked = parts.log.len();
    let paused = lagged_read(&mut chain, &mut parts)
        .0
        .into_reply()
        .unwrap_err();
    assert_eq!(parts.log[walked..], ["a>"], "the call paused at the step");
    assert_eq!(
        chain.resume(&mut parts, paused).into_reply().unwrap(),
        Reply::ok(4)
    );
    assert_eq!(
        parts.log[walked..],
        ["a>", "b>", "target", "<b"],
        "every step behind the pause, and of the call's own only what it runs: `a`'s response step is an identity"
    );
}

/// A stall behind a pause repeats by the expiry of the step that stalled, which ran at the resume, not by the paused
/// step's: the stall is that step's answer, and its repeat runs the whole access again, the paused step and its
/// latency included (promises.md "Accesses"). The paused step read a timeline that changes at 500 ps; the step behind
/// it reads one that changes at 700 ps and stalls without a known end.
#[test]
fn a_stall_behind_a_pause_repeats_by_its_own_steps_expiry() {
    let paused_step = Lag {
        expires: Some(500),
        ..Lag::new("a", &[1])
    };
    let stalls = Lag {
        expires: Some(700),
        stalls: true,
        ..Lag::new("b", &[])
    };
    let mut chain = lagged(vec![paused_step, stalls]);
    let mut parts = Logged::default();
    let paused = lagged_read(&mut chain, &mut parts)
        .0
        .into_reply()
        .unwrap_err();
    let reply = chain.resume(&mut parts, paused).into_reply().unwrap();
    assert_eq!(
        format!("{reply:?}"),
        "Reply { stall_until: Some(Instant(700)) }"
    );
    assert_eq!(parts.log, ["a>", "b>", "<b", "<a"], "the target never ran");
}

/// An access tells what it did with the places of its table: the place its walk kept with its id, then the place
/// that served the next access with the same id, and no place for an access whose walk kept none; the chain finds
/// the place by its id while it is in its slot.
#[test]
fn an_access_tells_the_place_that_served_it_or_that_it_kept() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Echo::default());
    let req = Request::read(0x104);
    let (_, visit) = chain.access(&mut parts, (3, 0), (&req, Instant::ZERO), 0x100..0x200);
    let (kept, _) = visit.kept().expect("the walk keeps its place");
    assert!(visit.served().is_none(), "kept, not served");
    assert!(format!("{visit:?}").starts_with("Kept(PlaceId"));
    let (_, visit) = chain.access(&mut parts, (3, 0), (&req, Instant::ZERO), 0x100..0x200);
    assert_eq!(visit.served(), Some(kept), "served by the kept place");
    assert!(visit.kept().is_none(), "a served access keeps none");
    assert!(format!("{visit:?}").starts_with("Served(PlaceId"));
    let (_, visit) = chain.access(&mut parts, (3, 1), (&req, Instant::ZERO), 0x100..0x101);
    assert!(
        visit.served().is_none() && visit.kept().is_none(),
        "walked, kept none"
    );
    assert_eq!(format!("{visit:?}"), "Walked");
    assert!(
        chain.place(kept).is_some_and(|p| p.holds(&req)),
        "the place by its id"
    );
    chain.drop_place(kept);
    assert!(
        chain.place(kept).is_none(),
        "the id of a place that went names none"
    );
}

/// The access of `chain`, number 0, in table `table`, to the word `0x100 + 4 * k`, through an output over that word
/// alone, so each word keeps a place of its own: the id of the place it kept, if it kept one (a place that served it
/// keeps none).
fn word(chain: &mut Chain<Neutral>, parts: &mut Echo, (table, k): (usize, u32)) -> Option<PlaceId> {
    let addr = 0x100 + 4 * k;
    let req = (&Request::read(addr), Instant::ZERO);
    let (_, visit) = chain.access(parts, (0, table), req, addr..addr + 4);
    visit.kept().map(|(id, _)| id)
}

/// A chain whose store holds a place for each of the words `0..PLACES` in table 0, kept in that order (slot `k` for
/// word `k`), with nothing reported yet.
fn full() -> (Chain<Neutral>, Echo) {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Echo::default());
    for k in 0..u32::from(PLACES) {
        word(&mut chain, &mut parts, (0, k)).unwrap();
    }
    assert_eq!(chain.take_went(), 0, "no place went");
    assert!(chain.is_full(), "every slot holds a place");
    (chain, parts)
}

/// The bit of the slot of `id` in a set of slots.
fn bit(id: PlaceId) -> u32 {
    1 << id.slot
}

/// A drop of a place by its id or by its slot reports the slot ([`Chain::take_went`]), once.
#[test]
fn a_dropped_place_reports_its_slot() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Echo::default());
    let (a, b) = [0, 1]
        .map(|k| word(&mut chain, &mut parts, (0, k)).unwrap())
        .into();
    assert!(!chain.is_full(), "two places of a bound of 32");
    chain.drop_place(b);
    assert_eq!(chain.take_went(), bit(b));
    assert_eq!(chain.take_went(), 0, "taken");
    chain.drop_slot(a);
    assert_eq!(chain.take_went(), bit(a));
}

/// The id of a place that already went drops nothing and reports nothing, whether its slot is empty or holds a new
/// place; neither does a drop of an empty slot.
#[test]
fn a_stale_id_s_drop_reports_nothing() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Echo::default());
    let id = word(&mut chain, &mut parts, (0, 0)).unwrap();
    chain.drop_place(id);
    chain.take_went();
    chain.drop_place(id);
    chain.drop_slot(id);
    assert_eq!(chain.take_went(), 0, "an empty slot");
    let new = word(&mut chain, &mut parts, (0, 1)).unwrap();
    assert_eq!(new.slot, id.slot);
    chain.drop_place(id);
    assert_eq!(chain.take_went(), 0, "a new place in the slot");
    assert!(chain.place(new).is_some(), "the new place stays");
}

/// A new place past the bound evicts the least recently used one, the first word's, and reports its slot.
#[test]
fn an_evicted_place_reports_its_slot() {
    let (mut chain, mut parts) = full();
    let past = word(&mut chain, &mut parts, (0, u32::from(PLACES))).unwrap();
    assert_eq!(
        (past.slot, chain.take_went()),
        (0, 1),
        "slot 0's place went"
    );
}

/// A place found at its expiry goes and reports its slot, though the access's walk keeps the next place there.
#[test]
fn an_expired_place_reports_its_slot() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Ruled::default());
    let mut read_at = |chain: &mut Chain<Neutral>, ps| {
        let req = (&Request::read(0x104), Instant::from_ps(ps));
        let (_, visit) = chain.access(&mut parts, (0, 0), req, 0x100..0x200);
        visit.kept().map(|(id, _)| id)
    };
    let id = read_at(&mut chain, 0).unwrap();
    assert_eq!(chain.take_went(), 0);
    let again = read_at(&mut chain, 1000).unwrap();
    assert_ne!(again, id, "a new generation of the slot");
    assert_eq!(chain.take_went(), bit(id), "the expired place went");
}

/// The eviction of a table reports the slots of its places only.
#[test]
fn a_table_s_eviction_reports_its_places_slots() {
    let (mut chain, mut parts) = (Chain::new(Vec::new(), 0, 0x100), Echo::default());
    let ids = [(0, 0), (1, 1), (0, 2)].map(|at| word(&mut chain, &mut parts, at).unwrap());
    chain.drop_table(0);
    assert_eq!(chain.take_went(), bit(ids[0]) | bit(ids[2]));
}

/// A clear reports the slot of every place.
#[test]
fn a_clear_reports_every_slot() {
    let (mut chain, _) = full();
    chain.clear();
    assert_eq!(chain.take_went(), u32::MAX);
}

/// A place its owner referenced ([`Chain::reference`], a hit of the machine's place index) counts as used at the
/// next eviction: the first word's place, the least recently used, outlives the second's.
#[test]
fn a_referenced_place_counts_as_used_at_the_eviction() {
    let (mut chain, mut parts) = full();
    let first = chain.places(0).next().unwrap().range();
    let id = PlaceId::of(0, 0, 0);
    assert!(chain.place(id).is_some_and(|p| p.range() == first));
    chain.reference(id);
    word(&mut chain, &mut parts, (0, u32::from(PLACES))).unwrap();
    assert_eq!(chain.take_went(), 1 << 1, "the second word's place went");
    assert!(chain.place(id).is_some(), "the referenced one stays");
}

/// A reference goes with its place: a new place in the slot of a referenced place that went counts as used only by
/// its own uses.
#[test]
fn a_place_that_goes_takes_its_reference_with_it() {
    let (mut chain, mut parts) = full();
    let id = PlaceId::of(0, 0, 0);
    chain.reference(id);
    chain.drop_place(id);
    assert!(!chain.is_full(), "a slot is empty");
    let new = word(&mut chain, &mut parts, (0, u32::from(PLACES))).unwrap();
    assert_eq!(new.slot, 0, "the empty slot");
    for k in 1..u32::from(PLACES) {
        assert_eq!(word(&mut chain, &mut parts, (0, k)), None, "served");
    }
    chain.take_went();
    word(&mut chain, &mut parts, (0, u32::from(PLACES) + 1)).unwrap();
    assert_eq!(
        chain.take_went(),
        1,
        "the new place, least recently used, went"
    );
}
