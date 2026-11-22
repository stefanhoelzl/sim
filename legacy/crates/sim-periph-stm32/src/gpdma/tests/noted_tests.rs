//! The noted request lines (GPDMA-072-request-presence; noted until the DMA handshake is rebuilt in phase 5): a
//! change waits in the store, with its instant and no entry of its own, until the model's next entry or the wake at
//! the next edge of its clock; a catch-up before that reads the store without draining it.

use super::*;
use sim_periph::model::noted::NoteChange;

/// The noted reaction takes the instant of a change of a line of the group, the highest line 125 too
/// (`noted-line-in-range`), and changes no other line's instant; the latest change moves with both.
#[test]
fn the_noted_reaction_keeps_the_instant_of_a_lines_change() {
    let mut g = Gpdma::default().create();
    let note = |line, ps| Note {
        line,
        at: Instant::from_ps(ps),
        change: NoteChange::Level(DmaRequest::from(Level::High)),
    };
    g.requested(note(60, 1_000));
    g.requested(note(125, 2_000));
    let line = |n| Line::from_index(n).expect("a line");
    assert_eq!(*g.request_changed[line(60)], Instant::from_ps(1_000));
    assert_eq!(*g.request_changed[line(125)], Instant::from_ps(2_000));
    assert!((0..125).all(|n| n == 60 || *g.request_changed[line(n)] == Instant::ZERO));
    assert_eq!(*g.request_edge, Instant::from_ps(2_000));
}

/// `present` starts from the line's latest value and undoes every change at or after the slot's instant, the one
/// taken last (`request_changed`) and each still noted.
#[test]
fn a_slot_undoes_the_changes_at_or_after_it_taken_or_noted() {
    let mut r = Rig::new(false);
    let line = Line::from_index(60).expect("line 60");
    r.h.advance_to(mid(3));
    r.request(60, Level::High);
    r.to(5);
    r.h.advance_to(mid(7));
    r.request(60, Level::Low);
    r.inspect(|m: &Model| {
        assert_eq!(
            *m.request_changed[line],
            mid(3),
            "the rise taken at its wake"
        );
        assert!(m.req.is_noted(), "the fall not taken yet");
        assert!(
            !m.present(60, Some(mid(3))),
            "both undone: low before the rise"
        );
        assert!(
            m.present(60, Some(mid(3) + SimDuration::from_ps(1))),
            "after the rise"
        );
        assert!(
            m.present(60, Some(mid(7))),
            "the fall undone: high at its instant"
        );
        assert!(!m.present(60, Some(at(8))), "low after the fall");
        assert!(!m.present(60, None), "the latest value");
        assert_eq!(m.latest_change(), mid(7));
    });
}

/// A change noted at 3.5 is seen from the slot at 4 (GPDMA-072's `next(t)`), also by the catch-up the machine runs
/// before the wake at 4, which reads the store without draining it: channel 0 (`PRIO` = 11, a source request on line
/// 60) wins slot 4 from channel 1, a software copy whose slots are deferred, and after the wake the change is taken.
#[test]
fn a_deferred_slot_a_catch_up_makes_before_the_wake_sees_the_noted_change() {
    for per_beat in [true, false] {
        let mut r = Rig::new(per_beat);
        start_copy(&mut r, 1, SWREQ, 512, 0);
        start_copy(&mut r, 0, TIM2_UPD, 8, 3 << 22);
        r.h.advance_to(mid(3));
        r.request(60, Level::High);
        r.inspect(|m: &Model| assert!(m.req.is_noted()));
        r.to(8);
        assert_eq!(accesses(&r, src(0)), [4], "per beat: {per_beat}");
        r.inspect(|m: &Model| {
            assert!(!m.req.is_noted(), "taken at the wake");
            let line = Line::from_index(60).expect("line 60");
            assert_eq!(*m.request_changed[line], mid(3));
        });
    }
}

/// While a change is noted, the next slot after a catch-up's last one is decided on the offers at that slot's
/// instant: channel 2 (`PRIO` = 11, a destination request on line 61, bytes) reads ahead of its request until its
/// FIFO's half is full, its last read at slot 4, which the catch-up before the wake of a rise of line 60 at 3.5 makes.
/// Slot 5 is then channel 0's (a source request on line 60), which the cached sets don't show yet: its read comes at
/// 5, one access per slot (GPDMA-050-bus-slots).
#[test]
fn while_a_change_is_noted_the_next_slot_is_decided_on_the_offers_at_its_instant() {
    for per_beat in [true, false] {
        let mut r = Rig::new(per_beat);
        start(
            &mut r,
            2,
            (tr1(0, 0), DREQ | 0x3D, 8, src(2), dst(2)),
            3 << 22,
        );
        start_copy(&mut r, 0, TIM2_UPD, 8, 0);
        r.h.advance_to(mid(0));
        r.request(61, Level::High);
        r.h.advance_to(mid(1));
        r.request(61, Level::Low);
        r.h.advance_to(mid(3));
        r.request(60, Level::High);
        r.to(12);
        assert_eq!(accesses(&r, src(2)), [1, 2, 3, 4], "read ahead");
        assert_eq!(accesses(&r, src(0)), [5], "per beat: {per_beat}");
        assert_eq!(accesses(&r, src(0) + 4), [7], "its second read");
        let log = r.h.accesses(SRAM..SRAM + SRAM_SIZE);
        let mut instants: Vec<_> = log.iter().map(|a| a.at).collect();
        instants.dedup();
        assert_eq!(instants.len(), log.len(), "one access per slot");
    }
}

/// A change at 3.5 skips its wake: the slot action is due at the edge 4. The clock slows at 3.75 before that edge,
/// so the slot action moves later; the change still reaches the model at the new edge 4, and channel 0 reads there.
#[test]
fn a_wake_skipped_for_an_entry_due_by_the_edge_is_kept_when_the_entry_moves_later() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 1, SWREQ, 8, 0);
    start_copy(&mut r, 0, TIM2_UPD, 4, 3 << 22);
    let slot = |r: &Rig| r.inspect(|m: &Model| m.slot_at.map(Ticks::get));
    // The enable's write plans before the grants: the slot action at the first slot, then at the completing write.
    assert_eq!(slot(&r), Some(1), "the first slot");
    r.to(1);
    assert_eq!(slot(&r), Some(4), "the slot action at the completing write");
    r.h.advance_to(mid(3));
    r.request(60, Level::High);
    r.h.advance_to(mid(3) + SimDuration::from_ps(C / 4));
    r.clock_mhz(1);
    let edge = r.inspect(|m: &Model| m.clock.edge_instant(4).expect("a running clock"));
    assert!(edge > at(4), "edge 4 moved later: {edge:?}");
    r.to(4);
    assert!(
        r.inspect(|m: &Model| m.req.is_noted()),
        "no entry at the old edge"
    );
    r.h.advance_to(edge);
    assert!(
        !r.inspect(|m: &Model| m.req.is_noted()),
        "taken at the new edge"
    );
    let reads: Vec<_> = (r.h.accesses(src(0)..src(0) + 4).iter())
        .map(|a| a.at)
        .collect();
    assert_eq!(reads, [edge], "channel 0 reads at the new edge 4");
}

/// The change's instant is in the snapshot: a restore between a change and its wake gives the same run.
#[test]
fn a_restore_between_a_change_and_its_wake_gives_the_same_run() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 0, TIM2_UPD, 16, 0);
    r.h.advance_to(mid(3));
    r.request(60, Level::High);
    r.h.advance_to(mid(3) + SimDuration::from_ps(1));
    let snapshot = r.h.snapshot().expect("a snapshot");
    let seen = |r: &Rig| r.h.accesses(SRAM..SRAM + SRAM_SIZE);
    let state = |r: &Rig| {
        let line = Line::from_index(60).expect("line 60");
        r.inspect(|m: &Model| {
            (
                *m.request_changed[line],
                m.__word_gpdma_cxsr(x(0)),
                m.dar(x(0)),
                *m.masks,
            )
        })
    };
    let log = seen(&r);
    r.to(30);
    let (run, after) = (seen(&r), state(&r));
    assert_eq!(run.len() - log.len(), 8, "four reads and four writes");
    r.h.restore(&snapshot).expect("the restore");
    r.inspect(|m: &Model| {
        let notes: Vec<_> = m.req.pending().map(|n| (n.line, n.at)).collect();
        assert_eq!(notes, [(60, mid(3))], "the noted change with its instant");
    });
    r.to(30);
    assert_eq!(seen(&r)[run.len()..], run[log.len()..], "the same accesses");
    assert_eq!(state(&r), after, "the same state");
}

/// No entry per request change: changes within one cycle stay in the store (a line holds four, `noted::CHANGES`),
/// counted there, with no sampling entry and no reaction, until the wake at the next edge takes them all.
#[test]
fn request_changes_wait_in_the_store_until_the_wake() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 0, TIM2_UPD, 16, 0);
    r.to(4);
    let line = Line::from_index(60).expect("line 60");
    for (changes, k) in (1..=4_usize).zip(1..=4_u64) {
        r.h.advance_to(at(4) + SimDuration::from_ps(k * 10_000));
        r.request(60, Level::from(k % 2 == 1));
        r.inspect(|m: &Model| {
            assert_eq!(m.req.pending().count(), changes);
            assert_eq!(*m.request_changed[line], Instant::ZERO, "no reaction yet");
            assert_eq!(m.next.map(Ticks::get), None, "no slot planned");
        });
    }
    r.to(5);
    r.inspect(|m: &Model| {
        assert_eq!(m.req.pending().count(), 0, "all taken at the wake");
        let last = at(4) + SimDuration::from_ps(40_000);
        assert_eq!(*m.request_changed[line], last);
    });
    assert!(
        accesses(&r, src(0)).is_empty(),
        "the line ends low: no access"
    );
}
