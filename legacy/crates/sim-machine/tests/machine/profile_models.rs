//! The profile of the models' work (profiling.md "Models, timers, and reconcile"): handler frames of timer callbacks,
//! deliveries and reactions, the agenda's firing and planning, the NVIC's deliveries, the settle loop's counts, and the
//! instant of a run's slow paths.

use sim_machine::{EngineConfig, Machine, Recorder};
use sim_periph::SimDuration;
use sim_profile::Counter;

use crate::core::model_loops;
use crate::desc::TestBoard;
use crate::models::loops::Mode;
use crate::models::relay::Relay;
use crate::models::watch::Watch;
use crate::support::{WFI, testbed_with, us};

/// The calls of the samples of `m`'s profile whose frames are exactly `frames`.
pub(crate) fn calls_of(m: &mut Machine, frames: &[&str]) -> i64 {
    let profile = m.profiler().collect();
    profile
        .samples()
        .filter(|(stack, _)| {
            let names = stack.frames.iter().map(|f| f.name.as_str());
            names.eq(frames.iter().copied())
        })
        .map(|(_, values)| values[1])
        .sum()
}

/// The calls of the samples of `m`'s profile whose frames start with `prefix`, whatever frames follow it.
fn calls_under(m: &mut Machine, prefix: &[&str]) -> i64 {
    let profile = m.profiler().collect();
    profile
        .samples()
        .filter(|(stack, _)| {
            let names = stack.frames.iter().map(|f| f.name.as_str());
            stack.frames.len() >= prefix.len()
                && names.take(prefix.len()).eq(prefix.iter().copied())
        })
        .map(|(_, values)| values[1])
        .sum()
}

/// The calls of the samples of `m`'s profile at a time root (`guest:(time)`) with a frame of `model`'s work
/// (`model:<model>::<anything>`) anywhere below it: its timer entries, reactions included.
fn time_work_of(m: &mut Machine, model: &str) -> i64 {
    let profile = m.profiler().collect();
    let frame = format!("model:{model}::");
    profile
        .samples()
        .filter(|(stack, _)| {
            let mut names = stack.frames.iter().map(|f| f.name.as_str());
            names.next() == Some("guest:(time)") && names.any(|name| name.starts_with(&frame))
        })
        .map(|(_, values)| values[1])
        .sum()
}

/// The calls of the samples of `m`'s profile whose frames start at the root `guest:<anything>` and then are `below`.
fn calls_below_a_pc(m: &mut Machine, below: &[&str]) -> i64 {
    let profile = m.profiler().collect();
    profile
        .samples()
        .filter(|(stack, _)| {
            let (root, rest) = stack.frames.split_first().unwrap();
            root.name.starts_with("guest:0x")
                && rest
                    .iter()
                    .map(|f| f.name.as_str())
                    .eq(below.iter().copied())
        })
        .map(|(_, values)| values[1])
        .sum()
}

/// The timers the run counters count.
fn timers(m: &mut Machine) -> u64 {
    m.profiler().counts()[Counter::Timers]
}

/// A chain a -> b -> c of state reactions with a watcher at both ends, profiled from build: a's output goes high at
/// 1 us.
fn profiled_chain() -> Machine {
    profiled_chain_for(us(2))
}

/// The chain of [`profiled_chain`], run for `t`.
fn profiled_chain_for(t: SimDuration) -> Machine {
    let mut desc = TestBoard::clocked(1_000).0;
    let head = desc.part("a", Relay::source());
    let middle = desc.part("b", Relay::default());
    let tail = desc.part("c", Relay::default());
    let watch = desc.part("watch", Watch::default());
    head.q().to(middle.d());
    middle.q().to(tail.d());
    head.q().to(watch.a());
    tail.q().to(watch.c());
    desc.profiler(Recorder::full());
    let mut machine = desc.build().unwrap();
    machine.run_for(t).unwrap();
    machine
}

/// The head's output goes high at 1 us: its scheduled change is a handler frame below the timers frame (a trigger's
/// action, `timer#<i>`, is the loops' in [`an_event_delivery_is_a_timer_entry_of_the_receiving_model`]).
#[test]
fn an_outputs_scheduled_change_is_a_handler_frame_below_timers_and_counts_as_a_fired_entry() {
    let mut m = profiled_chain();
    assert_eq!(
        calls_of(&mut m, &["guest:(time)", "timers", "model:a::timer"]),
        1
    );
    let fired = calls_of(&mut m, &["guest:(time)", "timers"]);
    assert_eq!(fired, i64::try_from(timers(&mut m)).unwrap());
    assert!(fired >= 1);
    let plans = calls_of(&mut m, &["guest:(time)", "timers", "plan"]);
    assert!(plans >= 2, "the run loop planned its steps: {plans}");
}

/// A sampled input samples on the root clock one edge (1 ps) after the commit that stored its value (ports.md
/// "Sampled inputs"), as a timer entry of its model: a handler frame below the timers frame. Each wired input also
/// takes the sampling of the start.
#[test]
fn a_sampled_inputs_reaction_is_a_timer_frame_of_its_model() {
    let entries = |m: &mut Machine, name: &str| {
        calls_of(
            m,
            &["guest:(time)", "timers", &format!("model:{name}::timer")],
        )
    };
    let mut start = profiled_chain_for(SimDuration::from_ns(1).unwrap());
    let at_start = ["a", "b", "c", "watch"].map(|name| entries(&mut start, name));
    assert_eq!(at_start, [0, 1, 1, 2], "the samplings at the start");
    let mut m = profiled_chain();
    assert_eq!(entries(&mut m, "b"), 2, "the start, and b follows a");
    assert_eq!(entries(&mut m, "c"), 2, "the start, and c follows b");
    assert_eq!(
        entries(&mut m, "watch"),
        4,
        "the start of each, a's and c's changes"
    );
    assert_eq!(
        entries(&mut m, "a"),
        1,
        "nothing is wired to a: its own change"
    );
}

#[test]
fn the_settle_loop_counts_instants_rounds_and_the_commits_of_each_output() {
    let mut m = profiled_chain();
    let settle = |m: &mut Machine, what: &str| calls_of(m, &["guest:(time)", "settle", what]);
    let (instants, rounds) = (settle(&mut m, "instant"), settle(&mut m, "round"));
    assert!(instants >= 1 && rounds > instants, "{instants} {rounds}");
    for relay in ["a", "b", "c"] {
        let commits = settle(&mut m, &format!("commit {relay}.q"));
        assert_eq!(commits, 1, "{relay}.q changed once");
    }
}

/// An event value's reaction runs one instant after its delivery, as a timer entry of the receiving model.
#[test]
fn an_event_delivery_is_a_timer_entry_of_the_receiving_model() {
    let mut d = TestBoard::clocked(1_000).0;
    let l = model_loops(&mut d, Mode::Events);
    l.tick().to(l.tock());
    d.profiler(Recorder::full());
    let mut m = d.build().unwrap();
    m.run_for(us(2)).unwrap();
    let input = ["guest:(time)", "timers", "model:loops::timer"];
    assert_eq!(calls_of(&mut m, &input), 4, "3, 2, 1, 0");
    let timer = ["guest:(time)", "timers", "model:loops::timer#0"];
    assert_eq!(
        calls_of(&mut m, &timer),
        1,
        "the trigger that starts the loop"
    );
}

/// A testbed whose firmware arms the device's alarm and waits (`WFI`); the alarm raises the interrupt 20 us later:
/// profiled from the start.
fn profiled_irq() -> Machine {
    profiled_testbed(us(25))
}

/// The testbed of [`profiled_irq`], run for `t`.
fn profiled_testbed(t: SimDuration) -> Machine {
    let mut r = testbed_with(WFI, EngineConfig::default(), |d, _| {
        d.profiler(Recorder::full());
    });
    r.m.run_for(t).unwrap();
    r.m
}

/// The core's interrupt lines are noted inputs (until phase 5): the commit stores a change and the core takes it
/// in its next `on_event`, so neither the alarm's raise nor the handler's write that lowers it gives the core a timer
/// entry. The core's timer entries are those of the start (its root-sampled inputs), all done by 1 ns; there is no
/// delivery frame of the NVIC and no reaction frame of a model.
#[test]
fn a_change_of_the_cores_interrupt_line_is_no_entry_of_the_core() {
    let mut m = profiled_irq();
    let mut start = profiled_testbed(SimDuration::from_ns(1).unwrap());
    let entries = ["guest:(time)", "timers", "model:cpu::timer"];
    let at_start = calls_of(&mut start, &entries);
    assert_eq!(at_start, 2, "the samplings at the start");
    assert_eq!(
        calls_of(&mut m, &entries),
        at_start,
        "the raise and the lowering add none"
    );
    assert_eq!(
        time_work_of(&mut m, "cpu"),
        time_work_of(&mut start, "cpu"),
        "no reaction of the core either"
    );
    assert_eq!(
        time_work_of(&mut m, "dev"),
        time_work_of(&mut start, "dev") + 1,
        "the device's work is the alarm's alone, with no reaction to the lowering"
    );
    assert_eq!(
        calls_under(&mut m, &["guest:(time)", "nvic"]),
        0,
        "no delivery of the NVIC"
    );
    let raised = ["guest:(time)", "settle", "commit dev.irq"];
    assert_eq!(calls_of(&mut m, &raised), 1, "the alarm's raise");
    let lowered = calls_below_a_pc(&mut m, &["settle", "commit dev.irq"]);
    assert_eq!(
        lowered, 1,
        "the write lowers it in the instant of its slow path"
    );
    let timer = ["guest:(time)", "timers", "model:dev::timer#0"];
    assert_eq!(calls_of(&mut m, &timer), 1, "the alarm");
    let fired = calls_of(&mut m, &["guest:(time)", "timers"]);
    assert_eq!(fired, i64::try_from(timers(&mut m)).unwrap());
}

#[test]
fn the_instant_of_a_runs_slow_paths_is_a_reconcile_frame_rooted_at_the_pc_of_the_last_one() {
    let mut m = profiled_irq();
    assert!(calls_below_a_pc(&mut m, &["reconcile"]) >= 1);
    assert!(calls_below_a_pc(&mut m, &["settle", "instant"]) >= 1);
}

#[test]
fn what_runs_without_a_window_is_not_counted() {
    let mut d = TestBoard::clocked(1_000).0;
    let _ = d.part("a", Relay::source());
    let mut m = d.build().unwrap();
    m.run_for(us(2)).unwrap();
    assert_eq!(calls_of(&mut m, &["guest:(time)", "timers"]), 0);
}

/// A `#[model]` part's commit frame names its output port, `commit <slot>.<output>` (profiling.md "Models, timers,
/// and reconcile"), for a value output (`q` of each relay) as for a stream output (`tick` of the loops), from the
/// output list its model generates; `b.q` has a receiver, so it is consumed and commits.
#[test]
fn a_model_parts_commit_frame_names_its_output() {
    let mut d = TestBoard::clocked(1_000).0;
    let head = d.part("a", Relay::source());
    let tail = d.part("b", Relay::default());
    head.q().to(tail.d());
    let watch = d.part("watch", Watch::default());
    tail.q().to(watch.c());
    let loops = model_loops(&mut d, Mode::Events);
    loops.tick().to(loops.tock());
    d.profiler(Recorder::full());
    let mut m = d.build().unwrap();
    m.run_for(us(2)).unwrap();
    let settle = |m: &mut Machine, what: &str| calls_of(m, &["guest:(time)", "settle", what]);
    assert_eq!(settle(&mut m, "commit a.q"), 1, "a.q changed once");
    assert_eq!(settle(&mut m, "commit b.q"), 1, "b.q changed once");
    assert_eq!(
        settle(&mut m, "commit loops.tick"),
        4,
        "one commit per push: 3, 2, 1, 0"
    );
    assert_eq!(settle(&mut m, "commit a.#0"), 0, "no port without its name");
}
