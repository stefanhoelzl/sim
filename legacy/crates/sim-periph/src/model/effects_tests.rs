//! Unit tests of `Effects` and `Reply`.

use super::*;
use crate::time::Step;

#[test]
fn warnings_go_to_the_action_s_list_in_order() {
    let mut warnings = Vec::new();
    let mut fx = Effects::new(&mut warnings);
    fx.warn(Warning::Model {
        model: "M",
        name: "A",
    });
    fx.warn(Warning::Model {
        model: "M",
        name: "B",
    });
    assert_eq!(format!("{fx:?}"), "Effects { warnings: 2 }");
    assert_eq!(
        warnings,
        [
            Warning::Model {
                model: "M",
                name: "A"
            },
            Warning::Model {
                model: "M",
                name: "B"
            }
        ]
    );
}

#[test]
fn outside_every_entry_a_value_is_the_timeline_s_at_instant_zero() {
    let mut warnings = Vec::new();
    let mut fx = Effects::new(&mut warnings);
    let step = Step::now(1_u8).then_at(Instant::from_ps(10), 2);
    assert_eq!(fx.value(&step), 1);
    assert_eq!(fx.instant(), Instant::ZERO, "outside every entry");
}

/// The reads a route walk records while `f` runs.
fn walked(f: impl FnOnce()) -> Vec<track::Read> {
    let mut reads = Vec::new();
    track::walk(Table::Machine, &mut reads, f);
    reads
}

#[test]
fn a_reply_value_read_is_recorded() {
    let reply_read = [track::Read {
        table: Table::Machine,
        cell: track::REPLY_CELL,
    }];
    let reply = Reply::<u8, ()>::ok(3);
    assert_eq!(
        walked(|| assert_eq!(reply.into_result(), Ok(3))),
        reply_read
    );
    assert_eq!(
        walked(|| assert_eq!(reply, Reply::ok(3))),
        reply_read,
        "a comparison"
    );
    assert_eq!(walked(|| assert_ne!(reply, Reply::err(()))), reply_read);
    let printed = walked(|| assert_eq!(format!("{reply:?}"), "Reply(Ok(3))"));
    assert_eq!(printed, reply_read, "printing the reply");
    assert_eq!(
        walked(|| assert_eq!(reply.into_unrecorded(&mut None), Some(Ok(3)))),
        [],
        "the framework's own read"
    );
    let made = walked(|| {
        let _ = Reply::<u8, ()>::from(Ok(1));
    });
    assert_eq!(made, [], "a reply made");
}

#[test]
fn a_reply_holds_the_value_or_the_error() {
    assert_eq!(Reply::<u8, ()>::ok(3).into_result(), Ok(3));
    assert_eq!(Reply::<u8, &str>::err("e").into_result(), Err("e"));
    assert_eq!(Reply::from(Ok::<u8, ()>(1)), Reply::ok(1));
}

/// The warnings since a mark, and a replay of kept ones after them, in order.
#[test]
fn warnings_since_a_mark_and_a_replay_follow_in_order() {
    let w = |name| Warning::Model { model: "M", name };
    let mut warnings = Vec::new();
    let mut fx = Effects::new(&mut warnings);
    fx.warn(w("A"));
    let mark = fx.mark();
    assert_eq!(fx.since(mark), []);
    fx.warn(w("B"));
    assert_eq!(fx.since(mark), [w("B")]);
    assert!(
        fx.since(mark + 5).is_empty(),
        "a mark past the end lists none"
    );
    fx.replay(&[(w("C"), 0xFF), (w("D"), u32::MAX)], 0xFFFF_FFFF);
    assert_eq!(warnings, [w("A"), w("B"), w("C"), w("D")]);
}

/// A replay and a fresh evaluation report only the warnings whose register bits meet the read's byte lanes
/// (register-dsl.md "Register methods"); untagged ones (all bits) meet every lane.
#[test]
fn only_the_warnings_of_the_lanes_read_are_reported() {
    let w = |name| Warning::Model { model: "M", name };
    let mut warnings = Vec::new();
    let mut fx = Effects::new(&mut warnings);
    let kept = [(w("A"), 0x1), (w("B"), 0x100), (w("C"), u32::MAX)];
    fx.replay(&kept, 0xFF);
    assert_eq!(fx.since(0), [w("A"), w("C")], "lane 0");
    let mark = fx.mark();
    for (k, _) in kept {
        fx.warn(k);
    }
    fx.keep_lanes(mark, &kept, 0xFF00);
    assert_eq!(fx.since(mark), [w("B"), w("C")], "lane 1, in order");
    assert_eq!(
        warnings,
        [w("A"), w("C"), w("B"), w("C")],
        "those before the mark stay"
    );
}

/// Runs `f` at 15 ps, as an entry does.
fn at_15_ps<R>(f: impl FnOnce() -> R) -> R {
    track::at(Instant::from_ps(15), 0, f)
}

/// One edge of root / 10: the first after 15 ps at 20 ps.
fn one_edge() -> Latency {
    Latency::edges(
        &crate::time::check::anchor(crate::Clock::root().divide(10)),
        1,
    )
}

/// A stall answers no value: the framework's read gives none and notes the repeat at the instant its timeline has
/// the value, counted from the step's instant.
#[test]
fn a_stall_reply_has_no_value() {
    let ready = Step::now(false).then_at(Instant::from_ps(40), true);
    let stall = at_15_ps(|| Reply::<u8, ()>::stall_until(&ready, true));
    let mut timing = None;
    assert_eq!(stall.into_unrecorded(&mut timing), None);
    assert_eq!(timing, Some(Completion::Repeat(Some(Instant::from_ps(40)))));
    let never = Reply::<u8, ()>::stall_until(&Step::now(false), true);
    let mut timing = None;
    assert_eq!(never.into_unrecorded(&mut timing), None);
    assert_eq!(timing, Some(Completion::Repeat(None)), "no known change");
    assert_eq!(
        format!("{stall:?}"),
        "Reply { stall_until: Some(Instant(40)) }"
    );
}

/// Reading the value of a stall is the named exception `stall-reply-value`.
#[test]
#[should_panic(expected = "a stall has no value")]
fn the_value_of_a_stall_panics() {
    let _ = Reply::<u8, ()>::stall_until(&Step::now(false), true).into_result();
}

/// A latency counts from the step's instant, where `.after` runs, and a second one from where the first ends; a stall
/// keeps none, and a latency that never ends keeps the reply incomplete.
#[test]
fn a_reply_after_a_latency_completes_where_it_ends() {
    let (late, later) = at_15_ps(|| {
        let late = Reply::<u8, ()>::ok(3).after(one_edge());
        (late, late.after(one_edge()))
    });
    let mut timing = None;
    assert_eq!(late.into_unrecorded(&mut timing), Some(Ok(3)));
    assert_eq!(timing, Some(Completion::At(Some(Instant::from_ps(20)))));
    let mut timing = None;
    assert_eq!(later.into_unrecorded(&mut timing), Some(Ok(3)));
    assert_eq!(
        timing,
        Some(Completion::At(Some(Instant::from_ps(30)))),
        "the second edge counted from the first's end"
    );
    assert_ne!(later, late, "another completion");
    assert_eq!(later.into_result(), Ok(3));
    assert_eq!(
        format!("{late:?}"),
        "Reply { answer: Ok(3), completes: Some(Instant(20)) }"
    );
    let stall = Reply::<u8, ()>::stall_until(&Step::now(false), true);
    assert_eq!(stall.after(one_edge()), stall, "the repeat answers again");
    let stopped =
        crate::time::check::anchor(crate::Clock::root().gate(crate::ClockEnable::Disabled));
    let never = Reply::<u8, ()>::ok(3).after(Latency::edges(&stopped, 1));
    assert_eq!(
        never.after(one_edge()),
        never,
        "never ends, whatever follows"
    );
}

/// A latency of no edge, alone or as a chain of zero links, leaves the reply as without `.after`: untimed.
#[test]
fn a_reply_after_zero_edges_is_untimed() {
    let tens = crate::time::check::anchor(crate::Clock::root().divide(10));
    let zero = Latency::edges(&tens, 0);
    for latency in [zero, zero.then(zero)] {
        let reply = at_15_ps(|| Reply::<u8, ()>::ok(3).after(latency));
        assert_eq!(reply, Reply::ok(3));
        let mut timing = None;
        assert_eq!(reply.into_unrecorded(&mut timing), Some(Ok(3)));
        assert_eq!(timing, None, "untimed");
    }
}

/// A reply carries its completion instant, not its latency: four words at most, on every reply and route answer.
#[test]
fn a_reply_carries_an_instant_not_a_latency() {
    assert!(size_of::<Reply<u32, crate::BusError>>() <= 32);
    assert!(size_of::<Latency>() > 32, "a latency would not fit");
}

/// A reply at 0x12 complete at one edge after 15 ps, one at 0x13 complete there, and a stall.
fn timed_replies() -> [Reply<u32, ()>; 3] {
    let late = at_15_ps(|| [0x12, 0x13].map(|v| Reply::ok(v).after(one_edge())));
    [
        late[0],
        late[1],
        Reply::stall_until(&Step::now(false), true),
    ]
}

/// The walk's own reads of a reply, records of nothing: whether it is timed, and a comparison.
#[test]
fn the_walk_tells_timed_and_equal_replies_unrecorded() {
    let [late, _, stall] = timed_replies();
    let mut reads = Vec::new();
    let (untimed, timed, same, other) = track::walk(Table::Machine, &mut reads, || {
        let timed = late.timed() && stall.timed();
        (
            Reply::<u32, ()>::ok(1).timed(),
            timed,
            late.same(&late),
            late.same(&Reply::ok(0x12)),
        )
    });
    assert_eq!((untimed, timed, same, other), (false, true, true, false));
    assert_eq!(reads, [], "nothing recorded");
}

/// The walk's own reads of a reply, records of nothing: a mapped value keeps the completion, the error, and the
/// stall; a probe is another reply than the one it probes.
#[test]
fn the_walk_maps_and_probes_a_reply_unrecorded() {
    let [late, late_next, stall] = timed_replies();
    let mut reads = Vec::new();
    let mapped = track::walk(Table::Machine, &mut reads, || {
        let next = |r: Reply<u32, ()>| r.map_value(|v| v + 1);
        [
            next(late),
            next(Reply::ok(1)),
            next(Reply::err(())),
            next(stall),
        ]
    });
    let probed = track::walk(Table::Machine, &mut reads, || {
        [Reply::ok(5), late, Reply::err(()), stall].map(|r| r.probe())
    });
    assert_eq!(reads, [], "nothing recorded");
    assert_eq!(mapped, [late_next, Reply::ok(2), Reply::err(()), stall]);
    assert_eq!(
        probed,
        [Reply::ok(!5), Reply::ok(!0x12), Reply::ok(0), Reply::ok(0)]
    );
}

/// A reply made of an answer and its completion is untimed without one, completes at a latency's instant, and stalls
/// until a repeat's; taken apart, it gives the completion back, and the answer where it has one.
#[test]
fn a_reply_completing_an_answer_takes_apart_into_it() {
    let at = Some(Instant::from_ps(40));
    let made = |timing| Reply::<u32, ()>::completing(Ok(5), timing);
    assert_eq!(made(None), Reply::ok(5));
    assert!(!made(None).timed());
    for completion in [Completion::At(at), Completion::Repeat(at)] {
        assert!(made(Some(completion)).timed());
    }
    let parts = |timing| {
        let mut taken = None;
        let answer = made(timing).into_unrecorded(&mut taken);
        (answer, taken)
    };
    assert_eq!(parts(None), (Some(Ok(5)), None));
    let after = Some(Completion::At(at));
    assert_eq!(
        parts(after),
        (Some(Ok(5)), after),
        "the answer at its instant"
    );
    let repeat = Some(Completion::Repeat(at));
    assert_eq!(parts(repeat), (None, repeat), "a stall has no answer");
}

/// A stall repeats at the expiry of what its step read at the latest: at its own known end where that comes first,
/// at the expiry where the expiry comes first or the stall has no known end; a latency and an answer stay, and so
/// does everything without an expiry.
#[test]
fn a_stall_repeats_at_the_expiry_at_the_latest() {
    let ps = Instant::from_ps;
    let reply = |timing| Reply::<u8, ()>::completing(Ok(1), timing);
    let stall = |until| reply(Some(Completion::Repeat(until)));
    let expiry = track::attempt(Table::Machine, &mut Vec::new(), || track::expire(ps(50))).1;
    assert_eq!(
        stall(Some(ps(30))).repeat_by(expiry),
        stall(Some(ps(30))),
        "its end first"
    );
    assert_eq!(
        stall(Some(ps(80))).repeat_by(expiry),
        stall(Some(ps(50))),
        "the expiry first"
    );
    assert_eq!(
        stall(None).repeat_by(expiry),
        stall(Some(ps(50))),
        "no known end"
    );
    let latency = reply(Some(Completion::At(Some(ps(90)))));
    assert_eq!(latency.repeat_by(expiry), latency, "a latency stays");
    assert_eq!(
        reply(None).repeat_by(expiry),
        reply(None),
        "an answer stays"
    );
    let none = track::Expiry::NONE;
    assert_eq!(stall(None).repeat_by(none), stall(None), "no expiry");
}
