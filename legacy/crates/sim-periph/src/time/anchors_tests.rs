use super::*;
use crate::time::Step;
use crate::time::Timeline;
use crate::time::check::stamp;
use crate::time::latch::sealed::Source as _;

const fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

type Slot<R> = AnchorSlot<<R as Continuous>::Carried, <R as Anchorable>::Pending>;

/// `anchored` of `form` from `slot` with the recorder at `at`.
fn anchored_at<R: Anchorable>(slot: &Slot<R>, form: R, at: Instant) -> Anchored<R> {
    track::at(at, 0, || anchored(slot, 0, || form))
}

#[test]
fn an_unanchored_slot_anchors_afresh_at_the_instant() {
    let slot = Slot::<Clock>::default();
    let clock = anchored_at(&slot, Clock::root().divide(10), ps(15));
    assert_eq!(
        (clock.value_at(ps(15)), clock.next_change(ps(15))),
        (0, Some(ps(25)))
    );
    let counter = anchored_at(
        &Slot::<Counter>::default(),
        Counter::on(Clock::root().divide(10)),
        ps(15),
    );
    assert_eq!((counter.value_at(ps(24)), counter.value_at(ps(25))), (0, 1));
}

#[test]
fn a_queued_load_and_restart_apply_at_the_instant() {
    let form = Counter::on(Clock::root().divide(10));
    let mut slot = Slot::<Counter>::default();
    anchor_mut(&mut slot).load(7);
    assert_eq!(anchored_at(&slot, form, ps(15)).value_at(ps(15)), 7);
    let mut clock = Slot::<Clock>::default();
    *clock.carried = Some(anchored_at(&clock, Clock::root().divide(10), ps(0)));
    anchor_mut(&mut clock).restart();
    let restarted = anchored_at(&clock, Clock::root().divide(10), ps(15));
    assert_eq!(
        (restarted.value_at(ps(15)), restarted.next_change(ps(15))),
        (1, Some(ps(25)))
    );
}

#[test]
fn a_latch_slot_continues_its_carried_set() {
    let never = || Latch::since(Step::events(&stamp(None)), &stamp(None));
    let mut slot = Slot::<Latch<crate::time::Events>>::default();
    assert!(
        !anchored_at(&slot, never(), ps(20)).value_at(ps(20)),
        "nothing carried"
    );
    *slot.carried = Some(Some(Moment::hardware(ps(10))));
    assert!(
        anchored_at(&slot, never(), ps(20)).value_at(ps(20)),
        "the set at 10 is kept"
    );
}

#[test]
fn a_slot_shows_its_cells_and_a_snapshot_holds_its_carried_part_only() {
    let mut slot = Slot::<Counter>::default();
    anchor_mut(&mut slot).load(3);
    assert_eq!(
        format!("{slot:?}"),
        "AnchorSlot { carried: None, pending: Some(Load(3)), .. }"
    );
    assert_eq!(
        format!("{:?}", anchor_mut(&mut slot)),
        "AnchorMut(Some(Load(3)))"
    );
    assert_eq!(serde_json::to_string(&slot).unwrap(), "null");
    let back: Slot<Counter> = serde_json::from_str("null").unwrap();
    assert_eq!(
        format!("{back:?}"),
        "AnchorSlot { carried: None, pending: None, .. }"
    );
}

#[test]
fn the_unnamed_source_never_sets() {
    assert_eq!(Unnamed.first_set_from(Moment::open(ps(0))), None);
}

#[test]
fn every_slot_place_has_an_id_of_its_own_and_none_is_the_id_of_no_slot() {
    let (first, last) = (Row::FIRST, Row::try_from(Row::LAST).unwrap());
    let top = (1 << track::CELL_BITS) - 1;
    let ids = [
        AnchorId::of(first, 0),
        AnchorId::of(first, 1),
        AnchorId::of(first, top),
        AnchorId::of(last, 0),
        AnchorId::of(last, 65_535),
        AnchorId::of(last, 65_536),
        AnchorId::of(last, top),
    ];
    for (i, a) in ids.iter().enumerate() {
        assert_ne!(a.0, u32::MAX, "id {i} is no clock's without a slot");
        for b in &ids[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
#[should_panic(expected = "fewer than 2^20 cells")]
fn a_slot_past_the_index_bits_of_a_cell_id_has_no_id() {
    let _ = AnchorId::of(Row::FIRST, 1 << track::CELL_BITS);
}

#[test]
fn a_slot_takes_its_id_from_the_place_of_its_first_cell() {
    let mut slot = Slot::<Clock>::default();
    assert_eq!(slot.id, None, "unplaced");
    crate::track::CellTable::default().unplace(&mut slot);
    assert_eq!(slot.id, Some(AnchorId::of(Row::FIRST, 0)));
}
