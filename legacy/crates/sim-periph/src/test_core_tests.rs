//! The test core's instance (`TestCore`): every operation of an owner on it is empty, every access refused, its
//! state its records; the recorders are tested on a model with outputs (`instance/outputs_tests.rs`).

use super::*;
use crate::{Size, StandInHost};

fn env(host: &mut StandInHost) -> Env<'_, StandInHost> {
    Env {
        now: Instant::ZERO,
        host,
    }
}

fn core() -> Box<dyn Instance<StandInHost>> {
    Box::new(TestCore::new())
}

#[test]
fn the_test_core_has_nothing_due() {
    let (mut c, mut host) = (core(), StandInHost::default());
    c.start(&mut env(&mut host));
    assert_eq!(c.fire_timer(&mut env(&mut host)), Fire::Nothing);
    c.catch_up(true, &mut env(&mut host));
    assert_eq!(c.changes(), &[][..]);
    assert_eq!(c.next_timer(), None);
    c.relink(&mut host);
}

/// The test core has no operations to number, so its bookkeeping is never on.
#[test]
fn the_test_core_numbers_nothing_so_its_bookkeeping_is_never_on() {
    let mut c = core();
    assert_eq!(
        c.keep_places(crate::PlaceMode::Kept),
        crate::PlaceMode::Numbered
    );
    let mode = c.keep_places(crate::PlaceMode::Numbered);
    assert_eq!(mode, crate::PlaceMode::Numbered, "nothing to keep");
}

#[test]
fn the_test_core_has_nothing_to_commit() {
    let (mut c, mut host) = (core(), StandInHost::default());
    assert!(!c.commit(&mut host));
    assert!(!c.polled(0));
    let mut reads = 0;
    c.watch_reads(0, &mut |_| reads += 1);
    assert_eq!(reads, 0);
    assert!(!c.commit_clocks(&mut |_, _| {}, &mut host).moved);
    assert!(!c.has_end_work() && !c.has_clock_work());
    c.end_instant(&mut host);
    c.drop_instant(&mut host);
    let mut warnings = Vec::new();
    c.take_warnings(&mut warnings);
    assert_eq!(warnings, []);
    c.consume(&mut |_| true);
    let mut clocks = 0;
    c.visit_clocks(&mut |_, _| clocks += 1);
    assert_eq!(clocks, 0);
    assert_eq!(c.model_name(), "TestCore");
}

#[test]
fn the_test_core_has_no_cells_and_no_route_entries() {
    let (mut c, mut host) = (core(), StandInHost::default());
    c.register_entry(CellId::default(), EntryIndex::Page(0));
    c.forget_entry(EntryIndex::Page(0));
    assert_eq!(c.listed_entries(), 0);
    c.hand_flips(&mut host);
    let now = Instant::ZERO;
    assert_eq!(c.view_green(0, EntryIndex::Page(0), now), GreenView::NotYet);
    assert_eq!(
        c.formula_green(0, EntryIndex::Page(0), now),
        GreenFormula::NotYet
    );
    assert!(!c.store_ok(0, 0));
    assert_eq!(c.move_to(NonZeroU32::MIN, 1), RowPlace::UNPLACED);
    let mut reads = 0;
    c.start_reads(0, &mut |_| reads += 1);
    assert_eq!(reads, 0, "no output reads an input at the start");
}

#[test]
fn the_test_core_has_no_window_and_refuses_every_access() {
    let (mut c, mut host) = (core(), StandInHost::default());
    let at = crate::regs::locate_word(0, Size::Word)
        .ok()
        .flatten()
        .expect("a word access");
    let mmio = Mmio::new(0, Size::Word, Instant::ZERO);
    let unmapped = Err(BusError::Unmapped);
    assert_eq!(c.read(at, mmio, &mut env(&mut host)).value, unmapped);
    assert_eq!(
        c.write(at, mmio, 1, &mut env(&mut host)),
        Err(BusError::Unmapped)
    );
    let attrs = crate::Attrs::software(true);
    assert_eq!(c.access_check(None, attrs, false), Err(BusError::Unmapped));
    let req = crate::access::Request::<crate::access::Neutral>::read(0);
    assert_eq!(c.rules(at, &req), None, "no rules");
    assert_eq!(c.select(&mut None), None, "no selector");
    let route = RouteAccess { offset: 0, at };
    let read = c.routed_read(&route, mmio, &mut host);
    assert_eq!((read.value, read.handled), (unmapped, false));
    assert_eq!(c.routed_write(&route, mmio, 1, &mut host).value, unmapped);
    assert!(c.images().is_empty() && c.window_image().is_none());
    assert_eq!(c.image_entries(), 0);
}

/// A test core outside slot 0 (a core bench's recorders) is saved and restored as a slot: its state is its records,
/// it has no model state.
#[test]
fn the_test_core_saves_and_restores_its_records_as_its_state() {
    let (mut c, mut host) = (core(), StandInHost::default());
    assert_eq!(c.state_bytes(), 0, "no model state");
    let bytes = c.save_state();
    assert_eq!(bytes, TestCore::new().save(), "its records");
    let mut part = c.decode_state(&bytes).expect("its own state");
    assert!(c.restore_state(&mut *part, Instant::ZERO, &mut host));
    assert!(
        !c.restore_state(&mut 5_u8, Instant::ZERO, &mut host),
        "another part"
    );
    let error = c
        .decode_state(&recorded().save())
        .map(|_| ())
        .expect_err("records of other recorders");
    assert_eq!(error.what, "test core");
    let mut recorded: Box<dyn Instance<StandInHost>> = Box::new(recorded());
    let saved = recorded.save_state();
    let mut part = recorded.decode_state(&saved).expect("its own records");
    let core = TestCore::of(&mut *recorded);
    core.history_mut::<u8>(0).push((Instant::from_ps(9), 8));
    assert!(recorded.restore_state(&mut *part, Instant::ZERO, &mut host));
    assert_eq!(
        history::<StandInHost, u8>(&*recorded, 0),
        [(Instant::from_ps(5), 7)],
        "the records of the save"
    );
    let sampled = c.sampled_inputs();
    assert_eq!(sampled, SampledInputs::default());
    c.sample_restored(&sampled);
}

/// A test core samples no input: only no sampling fits it.
#[test]
fn only_no_sampling_fits_the_test_core() {
    let c = core();
    assert!(c.fits_sampled(&SampledInputs::default()), "none");
    let one = SampledInputs::of((vec![(0, Instant::ZERO, None, None)], &[]));
    assert!(!c.fits_sampled(&one), "one placed");
}

#[test]
fn a_harness_clock_source_starts_from_the_stopped_clock_and_continues_the_held_one() {
    let mhz = Freq::hz(1_000_000).ok();
    let first = crate::__private::driven_clock(None, mhz, Instant::from_ps(500));
    assert_eq!(first.freq(), mhz);
    let off = crate::__private::driven_clock(Some(&first), None, Instant::from_ps(3_000_000));
    assert_eq!(off.freq(), None);
}

#[test]
fn the_test_core_has_nothing_to_peek() {
    assert_eq!(core().peek(0, Size::Word, (Instant::ZERO, &[])), None);
}

#[test]
fn a_clock_recorder_step_shows_its_recorder() {
    let step = RecorderStep::Clock(
        Box::new(ClockRecorder { recorder: 3 }),
        History::of::<Option<Freq>>(),
    );
    assert_eq!(format!("{step:?}"), "Clock(ClockRecorder { recorder: 3 })");
}

/// A test core with recorder 0 of `u8` values and recorder 1 of clock frequencies installed, a record in recorder 0,
/// a stream count of 2 for recorder 0 and one item pushed into input 3 of slot 1.
fn recorded() -> TestCore {
    let mut core = TestCore::new();
    core.install(0, History::of::<u8>());
    core.install(1, History::of::<Option<Freq>>());
    core.history_mut::<u8>(0).push((Instant::from_ps(5), 7));
    core.counts.insert(0, 2);
    assert_eq!(core.push((1, 3)), 0);
    core
}

#[test]
fn a_stream_source_counts_the_items_it_pushed_per_input() {
    let mut core = recorded();
    assert_eq!(core.push((1, 3)), 1, "the second item");
    assert_eq!(core.push((2, 3)), 0, "another input");
}

#[test]
fn an_installed_history_keeps_what_the_recorder_recorded_before() {
    let mut core = recorded();
    core.install(0, History::of::<u8>());
    assert_eq!(
        history::<StandInHost, u8>(&core, 0),
        [(Instant::from_ps(5), 7)]
    );
    assert_eq!(history::<StandInHost, Option<Freq>>(&core, 1), []);
    assert_eq!(history::<StandInHost, u8>(&core, 9), [], "no such recorder");
}

#[test]
fn a_restore_puts_back_the_histories_counts_and_positions_of_the_save() {
    let mut core = recorded();
    let saved = core.save();
    core.history_mut::<u8>(0).push((Instant::from_ps(9), 8));
    core.history_mut::<Option<Freq>>(1)
        .push((Instant::from_ps(9), None));
    core.counts.insert(0, 5);
    assert_eq!(core.push((1, 3)), 1);
    let state = core.decode(&saved).expect("the save reads back");
    assert_eq!(
        format!("{state:?}"),
        "TestCoreState { recorders: [0, 1], .. }"
    );
    core.restore(state);
    assert_eq!(
        history::<StandInHost, u8>(&core, 0),
        [(Instant::from_ps(5), 7)]
    );
    assert_eq!(history::<StandInHost, Option<Freq>>(&core, 1), []);
    assert_eq!(core.counts.get(&0), Some(&2));
    assert_eq!(core.push((1, 3)), 1, "one item pushed before the save");
}

#[test]
fn a_save_of_other_recorders_or_of_other_bytes_does_not_read_back() {
    let core = recorded();
    let mut other = TestCore::new();
    other.install(0, History::of::<u8>());
    let e = core.decode(&other.save()).expect_err("other recorders");
    assert_eq!(e.what, "test core");
    assert!(core.decode(&[0xFF]).is_err(), "not a save");
    let mut typed = TestCore::new();
    typed.install(0, History::of::<Option<Freq>>());
    typed.install(1, History::of::<Option<Freq>>());
    typed
        .history_mut::<Option<Freq>>(0)
        .push((Instant::from_ps(1), Freq::hz(1_000).ok()));
    assert!(
        core.decode(&typed.save()).is_err(),
        "a history of another type"
    );
}

#[test]
fn a_test_core_and_its_histories_show_their_recorders() {
    let mut core = recorded();
    assert_eq!(format!("{core:?}"), "TestCore { recorders: [0, 1], .. }");
    assert_eq!(format!("{:?}", History::of::<u8>()), "History { .. }");
    let instance: &mut dyn Instance<StandInHost> = &mut core;
    assert_eq!(TestCore::of(instance).push((1, 3)), 1);
}
