//! The time base on timelines (timelines.md "Concepts", "Triggers on timelines", "Anchors and continuation",
//! "Details and edge cases"): UIF and the update DMA request carry their set across every re-anchor of the
//! counter, a clear or a CNT write at the wrap instant leaves that wrap's update event, a UDIS write one cycle
//! before decides it (TIM-049-overflow-udis), and a snapshot taken between a set and a re-anchor continues the same
//! way. All instants are kernel cycles at 4 MHz (`t(k)`); a start written at @0 counts from @1, so CNT = j at
//! @(1 + j).

use super::super::Event;
use super::{ARPE, ARR, Bench, CEN, CNT, CR1, DIER, EGR, K_PS, PSC, SR, UDE, UDIS, UIE, URS};
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::time::check::check_timeline;
use sim_periph::{Reset, Size};

/// A timer with `ARR_act` = `arr` and `PSC_buf` = 0, `DIER` = `dier`, started at @0 with `CR1` = `cr1` | CEN: CNT = j
/// at @(1 + j), the first overflow at @(arr + 2).
fn started(arr: u32, dier: u32, cr1: u32) -> Bench {
    let mut b = Bench::running();
    b.w(ARR, arr);
    b.w(DIER, dier);
    b.w(CR1, cr1 | CEN);
    b
}

/// The `upd_dma` changes after power-on as (k, level high).
fn requests(b: &Bench) -> Vec<(u64, bool)> {
    let changes = b.requests().into_iter();
    changes
        .map(|(at, level)| (at.as_ps() / K_PS, level))
        .collect()
}

/// `PSC_buf` and `ARR_act`.
fn active(b: &Bench) -> (u32, u32) {
    b.model(|m| (*m.psc_active, *m.arr_active))
}

/// A forecast moved twice: the first overflow is forecast at @11; a CNT write at @5 moves it to @15; an ARR write at
/// @12 (`ARR_act` = 20 at @13) moves it to @26. The cancelled forecasts never set UIF.
fn moved_forecasts(b: &mut Bench) {
    b.at(5);
    b.w(CNT, 0);
    b.at(12);
    b.w(ARR, 20);
}

fn moved_forecasts_read(b: &mut Bench) {
    for k in [12, 14, 16, 25] {
        b.at(k);
        assert_eq!(b.uif(), 0, "@{k}: no update event yet");
    }
    b.at(26);
    assert_eq!(b.uif(), 1, "@26: the overflow of the last form");
}

#[test]
fn a_forecast_that_a_load_and_an_arr_write_cancel_never_sets_uif() {
    let mut b = started(9, 0, 0);
    moved_forecasts(&mut b);
    moved_forecasts_read(&mut b);
}

#[test]
fn a_forecast_cancelled_before_a_restore_never_sets_uif_after_it() {
    let mut b = started(9, 0, 0);
    moved_forecasts(&mut b);
    let mut b = b.restored();
    moved_forecasts_read(&mut b);
}

#[test]
fn a_wrap_after_the_last_recompute_then_a_cnt_write_reads_uif_1() {
    let mut b = started(3, 0, 0);
    b.at(7);
    b.w(CNT, 100);
    assert_eq!(b.uif(), 1, "the overflow at @5 happened");
    assert_eq!(b.r(CNT), 100);
}

#[test]
fn a_wrap_then_a_restore_then_a_cnt_write_reads_uif_1() {
    let mut b = started(3, 0, 0);
    b.at(7);
    let mut b = b.restored();
    b.w(CNT, 100);
    assert_eq!(b.uif(), 1);
}

#[test]
fn ude_set_after_a_wrap_raises_no_request_until_the_next_wrap() {
    let mut b = started(3, 0, 0);
    b.at(6);
    b.w(DIER, UDE);
    b.at(8);
    assert_eq!(requests(&b), [], "the overflow at @5 was before UDE");
    b.at(9);
    assert_eq!(requests(&b), [(9, true)]);
}

#[test]
fn a_clear_at_the_sets_own_instant_leaves_it_set() {
    let mut b = started(3, UIE, 0);
    b.at(5);
    b.w(SR, 0);
    assert_eq!(b.uif(), 1, "set and cleared at @5: set");
    b.at(6);
    b.w(SR, 0);
    assert_eq!(b.uif(), 0, "cleared at @6");
}

/// The order of the instant (specs/architecture/timelines.md "Details and edge cases"): a UG write and then an
/// `SR` = 0 write in one instant, two bus accesses in their order, leave UIF clear; the clear first and the UG
/// second leave it set.
#[test]
fn ug_then_a_clear_in_one_instant_reads_uif_0_and_a_clear_then_ug_reads_1() {
    let mut b = started(9, 0, 0);
    b.at(3);
    b.w(EGR, 1);
    b.w(SR, 0);
    assert_eq!(b.uif(), 0, "the update generation came before the clear");
    b.at(4);
    b.w(SR, 0);
    b.w(EGR, 1);
    assert_eq!(b.uif(), 1, "the update generation came after the clear");
    b.at(5);
    assert_eq!(b.uif(), 1, "and stays");
}

#[test]
fn a_byte_write_to_sr_outside_uifs_lane_clears_nothing() {
    let mut b = started(3, 0, 0);
    b.at(6);
    let byte = |b: &mut Bench, addr: u32, value: u32| {
        let reply = b
            .h
            .access(Request::write(addr, value).with_size(Size::Byte, Size::Byte.lanes_at(addr)));
        assert_eq!(reply, Reply::ok(0), "byte write {addr:#x}");
    };
    byte(&mut b, SR + 1, 0);
    assert_eq!(b.uif(), 1);
    byte(&mut b, SR, 0xFE);
    assert_eq!(b.uif(), 0);
}

/// At @9, an overflow of the form that ran up to it, one master clears UIF and another writes CNT, with a read of
/// SR between the two writes; `clear_first` picks the order.
fn clear_and_load_at_a_wrap(b: &mut Bench, clear_first: bool) {
    b.at(9);
    let (first, second) = if clear_first {
        ((SR, 0), (CNT, 2))
    } else {
        ((CNT, 2), (SR, 0))
    };
    let replies = b.h.same_instant(|s| {
        s.access(Request::write(first.0, first.1));
        s.access(Request::read(SR));
        s.access(Request::write(second.0, second.1));
        s.access(Request::read(SR));
    });
    // The writes at the even places of the issue order, the reads of SR at the odd ones.
    let (writes, reads): (Vec<_>, Vec<_>) = replies
        .into_iter()
        .enumerate()
        .partition(|(i, _)| i % 2 == 0);
    let writes: Vec<_> = writes.into_iter().map(|(_, reply)| reply).collect();
    assert_eq!(writes, [Reply::ok(0), Reply::ok(0)], "the writes");
    let uif = |(_, reply): (usize, Reply<u32, _>)| reply.into_result().map(|sr| sr & 1);
    let seen: Vec<_> = reads.into_iter().map(uif).collect();
    assert_eq!(
        seen,
        [Ok(1), Ok(1)],
        "UIF in the instant (clear first: {clear_first})"
    );
    b.at(10);
    assert_eq!(b.uif(), 1, "after it (clear first: {clear_first})");
    assert_eq!(b.r(CNT), 3, "the load at @9 counts on");
}

#[test]
fn a_clear_and_a_cnt_write_at_a_wrap_leave_uif_set_in_both_orders() {
    for clear_first in [true, false] {
        let mut b = started(3, 0, 0);
        b.at(5);
        assert_eq!(b.uif(), 1, "set at @5");
        clear_and_load_at_a_wrap(&mut b, clear_first);
    }
}

#[test]
fn a_clear_and_a_cnt_write_at_a_wrap_after_a_restore_leave_uif_set() {
    for clear_first in [true, false] {
        let mut b = started(3, 0, 0);
        b.at(6);
        let mut b = b.restored();
        clear_and_load_at_a_wrap(&mut b, clear_first);
    }
}

#[test]
fn a_cnt_write_at_the_wrap_instant_keeps_the_update_event() {
    // ARPE = 1, PSC = 1 pending from @2: the overflow at @5 applies it once; the CNT write in the same instant
    // re-anchors the counter, and the update event still sets UIF and raises the DMA request.
    let mut b = started(3, UDE, ARPE);
    b.at(2);
    b.w(PSC, 1);
    b.at(5);
    b.w(CNT, 1);
    assert_eq!(b.uif(), 1);
    assert_eq!(requests(&b), [(5, true)]);
    assert_eq!(active(&b).0, 1, "PSC_buf took the preload");
    b.at(6);
    assert_eq!(b.r(CNT), 1, "P = 2 from the update event on");
    b.at(7);
    assert_eq!(b.r(CNT), 2);
    b.at(11);
    assert_eq!(requests(&b), [(5, true)], "held: one request");
    assert_eq!(b.r(CNT), 0, "the next overflow at @11");
}

#[test]
fn cen_cleared_to_stop_at_the_overflow_tick_still_takes_the_overflow_and_its_preload() {
    // CEN = 0 written at @4: CNT_EN falls at @5, the overflow tick (TIM-030-cen-stop-instant: a tick due at
    // t_w + 1 k still happens). The overflow loads the pending PSC = 1 and ARR = 6 and sets UIF; CNT holds 0.
    let mut b = started(3, 0, ARPE);
    b.at(2);
    b.w(PSC, 1);
    b.w(ARR, 6);
    b.at(4);
    b.w(CR1, ARPE);
    b.at(20);
    assert_eq!(b.r(CNT), 0);
    assert_eq!(b.uif(), 1);
    assert_eq!(active(&b), (1, 6));
    b.w(CR1, ARPE | CEN);
    b.at(22);
    assert_eq!(b.r(CNT), 0, "CNT_EN at @21, P = 2");
    b.at(23);
    assert_eq!(b.r(CNT), 1);
}

#[test]
fn a_cen_write_off_and_on_mid_count_after_a_clear_leaves_uif_clear() {
    let mut b = started(9, 0, 0);
    b.at(12);
    b.w(SR, 0);
    b.at(14);
    b.w(CR1, 0);
    b.at(16);
    b.w(CR1, CEN);
    b.at(22);
    assert_eq!(b.uif(), 0, "stopped @15..@17, CNT = 9 at @22");
    assert_eq!(b.r(CNT), 9);
    b.at(23);
    assert_eq!(b.uif(), 1);
}

#[test]
fn a_cnt_write_while_a_preload_is_pending_applies_nothing() {
    let mut b = started(3, 0, 0);
    b.at(2);
    b.w(PSC, 1);
    b.at(3);
    b.w(CNT, 0);
    assert_eq!(b.uif(), 0, "a load is no update event");
    assert_eq!(active(&b).0, 0);
    b.at(4);
    assert_eq!(b.r(CNT), 1, "still P = 1");
}

/// The release follows the assert a cycle later: a reset driven and released at one instant is no net change of
/// the value the input samples (specs/architecture/instants.md "The commit"), so the model would see no reset.
#[test]
fn after_a_reset_uif_reads_0_until_the_first_wrap() {
    let mut b = started(3, 0, 0);
    b.at(6);
    b.reset(Reset::Asserted);
    b.at(7);
    b.reset(Reset::Released);
    assert_eq!(b.uif(), 0);
    b.w(ARR, 3);
    b.w(CR1, CEN);
    b.at(11);
    assert_eq!(b.uif(), 0, "CNT_EN and ARR_act at @8, CNT = 3 at @11");
    b.at(12);
    assert_eq!(b.uif(), 1);
}

#[test]
fn a_restore_with_a_preload_pending_applies_it_at_the_same_wrap() {
    let prefix = || {
        let mut b = started(3, 0, ARPE);
        b.at(2);
        b.w(PSC, 1);
        b.at(3);
        b
    };
    let finish = |b: &mut Bench| -> Vec<u32> {
        (4..16)
            .map(|k| {
                b.at(k);
                b.r(CNT)
            })
            .collect()
    };
    let want = finish(&mut prefix());
    assert_eq!(want[..4], [3, 0, 0, 1], "the preload at @5: P = 2");
    assert_eq!(finish(&mut prefix().restored()), want);
}

#[test]
fn ug_sets_uif_and_requests_with_urs_0_and_neither_with_urs_1_or_udis_1() {
    let mut b = started(9, UDE, 0);
    b.at(3);
    b.w(EGR, 1);
    assert_eq!((b.uif(), requests(&b)), (1, vec![(3, true)]));
    for (cr1, what) in [(URS, "URS"), (UDIS, "UDIS")] {
        let mut b = started(9, UDE, cr1);
        b.at(3);
        b.w(EGR, 1);
        assert_eq!((b.uif(), requests(&b)), (0, vec![]), "{what} = 1");
        assert_eq!(b.r(CNT), 0, "{what} = 1: the counter restarts");
    }
}

#[test]
fn an_acknowledge_and_a_ude_clear_end_the_request() {
    let mut b = started(3, UDE, 0);
    b.at(6);
    b.dack();
    b.at(10);
    b.w(DIER, 0);
    b.at(12);
    b.w(DIER, UDE);
    assert_eq!(
        requests(&b),
        [(5, true), (6, false), (9, true), (10, false)],
        "the clear of UDE at @10 ends the request of @9; setting UDE at @12 brings nothing back"
    );
    b.w(DIER, UDE | UIE);
    b.at(13);
    assert_eq!(
        requests(&b),
        [(5, true), (6, false), (9, true), (10, false), (13, true)],
        "a write that keeps UDE ends nothing; the overflow at @13 requests"
    );
}

#[test]
fn the_timelines_agree_with_their_next_changes_across_re_anchors() {
    let mut b = started(3, UIE | UDE, ARPE);
    b.at(2);
    b.w(PSC, 1);
    b.at(7);
    b.w(CNT, 1);
    b.at(8);
    b.w(SR, 0);
    b.model(|m| {
        check_timeline(&m.cnt());
        check_timeline(&m.ck_cnt());
        check_timeline(&m.uif_flag());
        check_timeline(&m.dma_request());
        check_timeline(&m.event(Event::Update));
        check_timeline(&m.upd_dma());
    });
}

/// TIM-049-overflow-udis: the write is one kernel cycle before the wrap.
#[test]
fn a_udis_clear_before_a_wrap_makes_that_wrap_an_update_event() {
    // UDIS = 1 from @2, ARR = 6 pending. UDIS = 0 written at @4, one cycle before the wrap at @5: the wrap is an
    // update event, it sets UIF, requests, and loads ARR = 6, so the next wrap is at @12.
    let mut b = started(3, UDE, ARPE);
    b.at(2);
    b.w(ARR, 6);
    b.w(CR1, ARPE | UDIS | CEN);
    b.at(4);
    b.w(CR1, ARPE | CEN);
    assert_eq!((b.uif(), requests(&b)), (0, vec![]), "before the wrap");
    b.at(5);
    assert_eq!((b.uif(), requests(&b)), (1, vec![(5, true)]));
    assert_eq!(active(&b).1, 6, "the update event loads ARR");
    b.at(11);
    assert_eq!(b.r(CNT), 6);
    b.at(12);
    assert_eq!(b.r(CNT), 0);
}

/// TIM-049-overflow-udis: the write is one kernel cycle before the wrap.
#[test]
fn a_udis_set_before_a_wrap_leaves_that_wrap_without_an_update_event() {
    // UDIS = 1 written at @4, one cycle before the wrap at @5: no UIF, no request, no preload; the counter restarts
    // from 0 and wraps at ARR_act = 3 again at @9, no update event either.
    let mut b = started(3, UDE, ARPE);
    b.at(2);
    b.w(ARR, 6);
    b.at(4);
    b.w(CR1, ARPE | UDIS | CEN);
    b.at(5);
    assert_eq!((b.uif(), requests(&b)), (0, vec![]));
    assert_eq!(b.r(CNT), 0);
    assert_eq!(active(&b).1, 3, "the wrap loads nothing");
    b.at(9);
    assert_eq!(b.r(CNT), 0);
    assert_eq!((b.uif(), requests(&b)), (0, vec![]));
    assert_eq!(active(&b).1, 3);
}
