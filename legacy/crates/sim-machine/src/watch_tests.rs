//! Unit tests of the Watch (`watch.rs`): its answer as a walk learns it, what it records, and the span helpers.

use sim_periph::{Attrs, BusError, CellRef, Instant, Size, route_walk};

use super::*;
use crate::system::CPU;

/// Guest memory at this address.
const RAM: TargetId = TargetId::Memory(0x2000_0000);
/// Master 1.
const M1: MasterId = MasterId::new(1);

/// The bytes `offsets` of `target`.
fn span(target: TargetId, offsets: Range<u64>) -> Span {
    Span { target, offsets }
}

/// A tap of `interest` (of `master` only, if any).
fn tap(interest: Interest, master: Option<MasterId>) -> Tap {
    Tap {
        range: 0..4,
        interest,
        master,
    }
}

/// The word access of `master` at `addr` (a store if `store`).
fn word(master: MasterId, addr: u32, store: bool) -> Request {
    Request::new(
        addr,
        Size::Word,
        store.then_some(7),
        Instant::ZERO,
        Attrs {
            master,
            ..Attrs::PRIVILEGED
        },
    )
}

/// The Watch's answer for `master`'s access to `at`, in a walk: (wanted, passes, within, the cells the walk read).
fn ask(
    w: &Watch,
    master: MasterId,
    store: bool,
    at: &Span,
) -> (bool, bool, Option<Range<u32>>, Vec<CellRef>) {
    let mut learn = Learn::new();
    let (mut walked, mut reads) = (Vec::new(), Vec::new());
    let wanted = route_walk(&mut walked, || w.answer(master, store, at, &mut learn));
    crate::cells::Rows::default().close(&walked, &mut reads);
    (wanted, learn.passes(), learn.within(), reads)
}

#[test]
fn the_watch_starts_without_taps_and_its_answer_reads_its_cell() {
    let w = Watch::default();
    assert!(!w.armed());
    let all = (
        false,
        true,
        Some(0..u32::MAX),
        vec![MachineCell::Watch.cell_ref()],
    );
    assert_eq!(
        ask(&w, M1, false, &span(RAM, 0..4)),
        all,
        "it reads its cell even idle"
    );
}

/// The answer holds within the tap it meets or the gap between the wanted taps around it; a wanted access is
/// refused (the generic path records it); a tap that does not want it does not bound the gap.
#[test]
fn an_answer_holds_within_the_tap_or_the_gap_and_refuses_what_a_tap_wants() {
    let mut w = Watch::default();
    w.add(tap(Interest::Accesses, None), vec![span(RAM, 0x100..0x104)]);
    w.add(tap(Interest::Stores, None), vec![span(RAM, 0x200..0x204)]);
    w.add(
        tap(Interest::Accesses, Some(M1)),
        vec![span(RAM, 0x300..0x304)],
    );
    assert!(w.armed());
    let dep = vec![MachineCell::Watch.cell_ref()];
    let at = |o: u64| span(RAM, o..o + 4);
    assert_eq!(
        ask(&w, CPU, false, &at(0x100)),
        (true, false, Some(0x100..0x104), dep.clone())
    );
    assert_eq!(
        ask(&w, CPU, false, &at(0)),
        (false, true, Some(0..0x100), dep.clone())
    );
    assert_eq!(
        ask(&w, CPU, false, &at(0x200)),
        (false, true, Some(0x104..u32::MAX), dep.clone()),
        "a load is not what the store tap wants, nor the master-1 tap"
    );
    assert_eq!(
        ask(&w, CPU, true, &at(0x180)),
        (false, true, Some(0x104..0x200), dep.clone())
    );
    assert!(ask(&w, CPU, true, &at(0x200)).0, "the store tap");
    assert!(ask(&w, M1, false, &at(0x300)).0, "master 1's own tap");
    let window = span(TargetId::Window(3), 0x100..0x104);
    assert_eq!(
        ask(&w, CPU, false, &window),
        (false, true, Some(0..u32::MAX), dep),
        "another target"
    );
}

/// A tap of one master wants the accesses on every port of that master, and none of another master's.
#[test]
fn a_masters_tap_wants_its_accesses_on_each_of_its_ports() {
    let mut w = Watch::default();
    w.add(tap(Interest::Accesses, Some(M1)), vec![span(RAM, 0..4)]);
    let at = span(RAM, 0..4);
    assert!(
        ask(&w, MasterId::with_port(1, 1), false, &at).0,
        "port 1 of master 1"
    );
    assert!(
        !ask(&w, MasterId::with_port(2, 0), false, &at).0,
        "master 2"
    );
}

/// The handler records a hit per tap that wants the access, as issued with its final response; removing a tap
/// stops its hits, its id stays taken and a second removal finds nothing.
/// The access `request` at `offset` of the RAM, refused.
fn seen(request: &Request, offset: u32) -> Seen<'_> {
    Seen {
        target: RAM,
        offset,
        request,
        response: Err(BusError::Denied),
    }
}

#[test]
fn the_watch_records_a_hit_per_tap_that_wants_the_access() {
    let mut w = Watch::default();
    let all = w.add(tap(Interest::Accesses, None), vec![span(RAM, 0..8)]);
    let stores = w.add(tap(Interest::Stores, None), vec![span(RAM, 4..8)]);
    let m1 = w.add(tap(Interest::Accesses, Some(M1)), vec![span(RAM, 0..4)]);
    let load = word(CPU, 0x1000, false);
    let store = word(M1, 0x1004, true);
    w.observe(&seen(&load, 2));
    w.observe(&seen(&store, 6));
    w.observe(&seen(&load, 8));
    let hits: Vec<_> = w
        .take_hits()
        .into_iter()
        .map(|h| (h.tap, h.request.addr(), h.response))
        .collect();
    let denied = Err(BusError::Denied);
    assert_eq!(
        hits,
        [
            (all, 0x1000, denied),
            (all, 0x1004, denied),
            (stores, 0x1004, denied)
        ],
        "the store tap not the load, the master-1 tap not its bytes 6..10, no tap the bytes past 8"
    );
    assert!(w.take_hits().is_empty(), "taken");
    assert_eq!(w.remove(all), Some(vec![span(RAM, 0..8)]));
    assert_eq!(w.remove(all), None, "removed already");
    assert_eq!(w.remove(TapId(9)), None, "never registered");
    w.observe(&seen(&word(M1, 0, false), 0));
    let after: Vec<_> = w.take_hits().into_iter().map(|h| h.tap).collect();
    assert_eq!(after, [m1]);
    assert!(w.remove(stores).is_some() && w.remove(m1).is_some());
    assert!(!w.armed(), "the last one went");
}

#[test]
fn meet_finds_the_first_span_with_a_byte_or_the_gap_on_the_target() {
    let spans = [
        span(RAM, 0x10..0x20),
        span(TargetId::Window(1), 0..0x100),
        span(RAM, 0x40..0x50),
    ];
    let at = |o: u64| span(RAM, o..o + 4);
    assert_eq!(meet(spans.iter(), &at(0x1E)), (true, 0x10..0x20));
    assert_eq!(meet(spans.iter(), &at(0x30)), (false, 0x20..0x40));
    assert_eq!(meet(spans.iter(), &at(0x60)), (false, 0x50..u64::MAX));
    assert_eq!(meet(spans.iter(), &at(0)), (false, 0..0x10));
}

#[test]
fn offsets_clamp_to_32_bits() {
    assert_eq!(offsets(&(4..8)), 4..8);
    assert_eq!(offsets(&(4..u64::MAX)), 4..u32::MAX);
    assert_eq!(offsets(&(u64::MAX - 1..u64::MAX)), u32::MAX..u32::MAX);
}
