//! The laziness of the time base (timelines.md "Concepts", "Triggers on timelines", "Timeline outputs"): a timeline
//! output delivers only its changes and an unwatched counter costs nothing per wrap, so an overflow nobody observes
//! costs no event and a set UIF costs no event per further overflow (`Harness::next_due`: the next scheduled action
//! of the models); the counter counts kernel-clock edges, so a clock change or a clock that is off across a period
//! moves the overflow by cycles.

use super::{ARR, Bench, CEN, CNT, CR1, DIER, K_PS, SR, UDE, UDIS, UIE, t};
use sim_periph::{Freq, Instant};

/// A timer with `ARR` = `arr` active (the follow of `ARR` is done at @1), `DIER` = `dier`, started by `CR1` =
/// `cr1` at @1: the counter runs from @2.
fn started(arr: u32, dier: u32, cr1: u32) -> Bench {
    let mut b = Bench::running();
    b.w(ARR, arr);
    b.at(1);
    b.w(DIER, dier);
    b.w(CR1, cr1);
    b
}

#[test]
fn a_free_running_timer_without_an_enabled_output_costs_no_event() {
    // ARR = 1: a wrap every 2 cycles, 10^6 of them, and nothing is scheduled or delivered. The follow of CEN at @2
    // (TIM-022-cen-start-instant) is a trigger of its own, not a cost of the wraps.
    let mut b = started(1, 0, CEN);
    b.at(2);
    assert_eq!(
        b.h.next_due(),
        None,
        "UIE = 0, UDE = 0: nobody observes an overflow"
    );
    b.at(2_000_002);
    assert_eq!(b.h.next_due(), None);
    assert_eq!(b.rises(), [], "UIE = 0: the line stays low");
    assert_eq!(b.requests(), [], "UDE = 0: no request");
    assert_eq!(b.r(CNT), 0, "2,000,000 cycles after the start at @2");
    assert_eq!(b.r(SR), 1, "UIF is computed by the read, no handler ran");
    b.at(2_000_003);
    assert_eq!(b.r(CNT), 1);
}

#[test]
fn an_enabled_interrupt_costs_one_event_until_the_flag_is_cleared() {
    // After the follow of CEN at @2 (TIM-022-cen-start-instant), the next event is the rise of `irq`.
    let mut b = started(1, UIE, CEN);
    b.at(2);
    assert_eq!(b.h.next_due(), Some(t(4)), "the first overflow, one event");
    b.at(1_000_000);
    assert_eq!(
        b.rises(),
        [(t(4), true)],
        "a set flag stays set: no event per overflow"
    );
    assert_eq!(b.h.next_due(), None);
    b.at(1_000_001);
    b.w(SR, 0);
    assert_eq!(b.rises(), [(t(4), true), (t(1_000_001), false)]);
    assert_eq!(
        b.h.next_due(),
        Some(t(1_000_002)),
        "the next overflow after the clear"
    );
    b.at(1_000_002);
    assert_eq!(b.rises().last(), Some(&(t(1_000_002), true)));
}

#[test]
fn a_clock_change_across_a_period_moves_the_overflow_by_cycles() {
    // ARR = 9, counting from @2: the overflow is the 10th cycle after it at 4 MHz. After 4 cycles (@6) the
    // kernel clock halves: the 6 cycles that remain take 12 k.
    let mut b = started(9, UIE, CEN);
    let kernel = b.kernel.clone();
    b.at(6);
    b.h.clock(&kernel, Freq::hz(2_000_000).ok());
    b.at(100);
    assert_eq!(b.rises(), [(t(6 + 12), true)]);
    assert_eq!(
        b.r(CNT),
        1,
        "41 cycles at 2 MHz after the restart at @18: 41 % 10"
    );
}

#[test]
fn a_clock_that_is_off_across_a_period_freezes_the_counter_and_the_overflow() {
    let mut b = started(9, UIE, CEN);
    let kernel = b.kernel.clone();
    b.at(6);
    b.h.clock(&kernel, None::<Freq>);
    b.at(106);
    assert_eq!(b.r(CNT), 4, "frozen after 4 cycles");
    assert_eq!(b.rises(), []);
    b.h.clock(&kernel, Freq::hz(4_000_000).ok());
    b.at(200);
    assert_eq!(
        b.rises(),
        [(t(112), true)],
        "the 6 remaining cycles after @106"
    );
}

#[test]
fn an_acknowledge_in_the_instant_of_an_update_already_settled_by_a_read_keeps_the_request() {
    // The update event at @4 is settled by a read of SR before the acknowledge of the same instant arrives
    // (TIM-061-dma-ack-lower: an acknowledge is not for an update event of its own instant).
    let mut b = started(1, UDE, CEN);
    b.at(4);
    assert_eq!(b.r(SR), 1);
    b.dack();
    assert_eq!(b.requests(), [(t(4), true)], "kept");
    b.at(5);
    b.dack();
    assert_eq!(
        b.requests(),
        [(t(4), true), (t(5), false)],
        "an acknowledge of a later instant ends it"
    );
    b.at(6);
    assert_eq!(
        b.requests().last(),
        Some(&(t(6), true)),
        "the next update raises it again"
    );
}

/// The wraps fall on @6, @10, .., @30, @34. The clear of UDIS is at @31, one cycle after the wrap at @30: at @30 its
/// UEV would depend on the order within the instant (TIM-049-overflow-udis).
#[test]
fn udis_before_the_overflow_suppresses_the_flag_and_its_release_flags_the_next() {
    let mut b = started(3, UIE, CEN | UDIS);
    b.at(31);
    assert!(
        b.rises().is_empty(),
        "UDIS = 1: the counter restarts but sets no flag"
    );
    assert_eq!(b.r(SR), 0);
    b.w(CR1, CEN);
    assert_eq!(b.h.next_due(), Some(t(34)), "the next overflow flags again");
    b.at(33);
    assert_eq!(b.rises(), []);
    b.at(34);
    assert_eq!(b.rises(), [(t(34), true)]);
}

#[test]
fn a_cen_stop_then_start_within_one_cycle_does_not_pause_the_counter() {
    let mut b = Bench::running();
    b.w(CR1, CEN);
    b.h.advance_to(Instant::from_ps(10 * K_PS + 50_000));
    b.w(CR1, 0);
    b.w(CR1, CEN);
    b.at(20);
    assert_eq!(b.r(CNT), 19, "counting since @1 without a gap");
}

#[test]
fn a_cen_start_then_stop_within_one_cycle_counts_nothing() {
    let mut b = Bench::running();
    b.at(10);
    b.w(CR1, CEN);
    b.h.advance_to(Instant::from_ps(10 * K_PS + 50_000));
    b.w(CR1, 0);
    b.at(20);
    assert_eq!(b.r(CNT), 0, "the start at @11 is the stop at @11");
}

#[test]
fn a_cnt_write_in_a_pending_start_keeps_the_written_value_until_the_start() {
    let mut b = Bench::running();
    b.w(CR1, CEN);
    b.w(CNT, 100);
    assert_eq!(b.r(CNT), 100);
    b.at(3);
    assert_eq!(b.r(CNT), 102, "ticks at @2 and @3");
}

#[test]
fn a_restore_mid_period_with_a_pending_start_a_pending_rise_and_a_held_request_continues_like_the_original()
 {
    // Overflow at @6 sets UIF and holds the DMA request; stopped at @7; UIF cleared at @10; CEN written half a
    // cycle later: the start (@11), the rise of UIF at the next overflow and the held request are all pending
    // at the snapshot.
    let prefix = || {
        let mut b = started(3, UIE | UDE, CEN);
        b.at(7);
        b.w(CR1, 0);
        b.at(10);
        b.w(SR, 0);
        b.h.advance_to(Instant::from_ps(10 * K_PS + 50_000));
        b.w(CR1, CEN);
        b
    };
    let finish = |b: &mut Bench| {
        b.at(30);
        b.dack();
        b.at(40);
        (b.r(CNT), b.r(SR))
    };
    let after = |changes: Vec<(Instant, bool)>| {
        changes
            .into_iter()
            .filter(|&(at, _)| at > t(10))
            .collect::<Vec<_>>()
    };
    let mut original = prefix();
    let want = finish(&mut original);
    let mut restored = prefix().restored();
    assert_eq!(finish(&mut restored), want, "CNT and SR");
    assert_eq!(after(restored.rises()), after(original.rises()));
    assert!(!after(original.rises()).is_empty(), "the rise is pending");
    assert_eq!(after(restored.requests()), after(original.requests()));
    assert!(!after(original.requests()).is_empty(), "the request moves");
}
