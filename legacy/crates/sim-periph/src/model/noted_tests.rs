use super::*;
use crate::Level;

fn ps(t: u64) -> Instant {
    Instant::from_ps(t)
}

fn level(line: usize, at: u64, value: Level) -> Note<Level> {
    Note {
        line,
        at: ps(at),
        change: NoteChange::Level(value),
    }
}

fn store() -> NotedLines<Level> {
    NotedLines::new(4, &Level::Low)
}

/// The changes the receiver's event takes from `s`, one pop at a time, as `#[on_noted]` takes them.
fn taken<T: Clone + PartialEq>(s: &mut NotedLines<T>) -> Vec<Note<T>> {
    std::iter::from_fn(|| s.pop()).collect()
}

#[test]
fn a_change_is_noted_with_its_instant_and_an_equal_value_is_none() {
    let mut s = store();
    assert!(!s.is_noted());
    assert_eq!(s.note(2, ps(5), NoteChange::Level(Level::Low)), Noted::Same);
    let high = NoteChange::Level(Level::High);
    assert_eq!(s.note(2, ps(5), high), Noted::Stored { first: true });
    assert_eq!(s.value(2), Some(&Level::High), "the current value");
    assert_eq!(s.value(9), None, "past the group");
    assert!(s.is_noted());
}

#[test]
fn a_rise_and_fall_before_the_event_hand_both_instants_in_order_line_by_line() {
    let mut s = store();
    let _ = s.note(3, ps(10), NoteChange::Level(Level::High));
    let _ = s.note(1, ps(11), NoteChange::Level(Level::High));
    assert_eq!(
        s.note(3, ps(12), NoteChange::Level(Level::Low)),
        Noted::Stored { first: false }
    );
    let expected = [
        level(3, 10, Level::High),
        level(3, 12, Level::Low),
        level(1, 11, Level::High),
    ];
    let pending: Vec<_> = s.pending().collect();
    assert_eq!(pending, expected, "the read view takes nothing");
    assert_eq!(
        taken(&mut s),
        expected,
        "the noted lines only, in the order they were noted"
    );
    assert!(!s.is_noted());
    assert_eq!(taken(&mut s), [], "taken");
    assert_eq!(s.value(3), Some(&Level::Low));
}

#[test]
fn a_fifth_change_asks_the_receiver_to_take_the_four_first() {
    let mut s = store();
    for (i, value) in [Level::High, Level::Low, Level::High, Level::Low]
        .into_iter()
        .enumerate()
    {
        assert!(matches!(
            s.note(0, ps(i as u64), NoteChange::Level(value)),
            Noted::Stored { .. }
        ));
    }
    let fifth = NoteChange::Level(Level::High);
    assert_eq!(s.note(0, ps(4), fifth), Noted::Full, "no change is merged");
    assert_eq!(s.value(0), Some(&Level::Low), "the fifth is not stored yet");
    assert_eq!(taken(&mut s).len(), CHANGES, "the receiver takes all four");
    assert_eq!(s.note(0, ps(4), fifth), Noted::Stored { first: true });
    assert_eq!(s.pending().collect::<Vec<_>>(), [level(0, 4, Level::High)]);
}

#[test]
fn occurrences_are_noted_every_time() {
    let mut s = NotedLines::new(1, &());
    for at in 0..2 {
        assert!(matches!(
            s.note(0, ps(at), NoteChange::Occurrence),
            Noted::Stored { .. }
        ));
    }
    let notes: Vec<_> = taken(&mut s)
        .into_iter()
        .map(|n| (n.at, n.change))
        .collect();
    assert_eq!(
        notes,
        [
            (ps(0), NoteChange::Occurrence),
            (ps(1), NoteChange::Occurrence)
        ]
    );
}

#[test]
fn the_store_is_snapshot_state() {
    let mut s = store();
    for (at, value) in [
        (1, Level::High),
        (2, Level::Low),
        (3, Level::High),
        (4, Level::Low),
    ] {
        let _ = s.note(2, ps(at), NoteChange::Level(value));
    }
    let restored: NotedLines<Level> = crate::state::decode(&crate::state::encode(&s)).unwrap();
    assert_eq!(restored, s, "a full buffer with its instants");
    assert_eq!(restored.pending().count(), CHANGES);
}

/// The reason a store of four lines refuses `saved`, or `None` where it takes it.
fn refusal(saved: &NotedLines<Level>) -> Option<String> {
    store().fits(saved).err().map(|e| e.reason)
}

#[test]
fn a_store_takes_a_saved_store_of_its_lines_with_changes_noted() {
    let mut saved = store();
    let _ = saved.note(3, ps(1), NoteChange::Level(Level::High));
    let _ = saved.note(0, ps(2), NoteChange::Level(Level::High));
    assert_eq!(refusal(&saved), None);
    assert_eq!(refusal(&store()), None, "nothing noted");
}

#[test]
fn a_store_refuses_a_saved_store_of_another_line_count() {
    let saved = NotedLines::new(5, &Level::Low);
    assert_eq!(refusal(&saved).as_deref(), Some("5 lines, the store has 4"));
}

#[test]
fn a_store_refuses_a_saved_line_with_more_changes_than_its_buffer() {
    let mut saved = store();
    let _ = saved.note(1, ps(1), NoteChange::Level(Level::High));
    saved.lines[1].len = 5;
    let reason = refusal(&saved).expect("refused");
    assert_eq!(reason, "a line buffers more than 4 changes");
}

#[test]
fn a_store_refuses_a_saved_noted_list_that_is_not_each_line_with_changes_once() {
    let noted = |list: &[usize]| {
        let mut saved = store();
        let _ = saved.note(1, ps(1), NoteChange::Level(Level::High));
        saved.noted = list.to_vec();
        refusal(&saved)
    };
    assert_eq!(noted(&[1]), None);
    let listed =
        |line: usize| format!("line {line} is noted twice, without changes, or past the group");
    assert_eq!(noted(&[1, 1]), Some(listed(1)), "twice");
    assert_eq!(noted(&[1, 2]), Some(listed(2)), "a line without changes");
    assert_eq!(noted(&[1, 4]), Some(listed(4)), "past the group");
    assert_eq!(
        noted(&[]).as_deref(),
        Some("a line with changes is not noted")
    );
}

#[test]
#[should_panic(expected = "index out of bounds")]
fn a_note_of_a_line_past_the_group_panics() {
    // noted-line-in-group: the framework notes only the ports of the input's group.
    let _ = store().note(4, ps(1), NoteChange::Level(Level::High));
}

#[test]
#[should_panic(expected = "index out of bounds")]
fn a_read_of_a_line_past_the_group_panics() {
    // noted-line-in-group: the store has one line per index of its group.
    let _ = store().at(4);
}

#[test]
fn a_pop_takes_one_change_at_a_time_line_by_line_in_the_order_noted() {
    let mut s = store();
    assert_eq!(s.pop(), None, "nothing noted");
    let _ = s.note(3, ps(10), NoteChange::Level(Level::High));
    let _ = s.note(1, ps(11), NoteChange::Level(Level::High));
    let _ = s.note(3, ps(12), NoteChange::Level(Level::Low));
    let notes = *s.notes;
    assert_eq!(s.pop(), Some(level(3, 10, Level::High)));
    assert_eq!(*s.notes, notes + 1, "a read view goes red at the take");
    assert_eq!(
        s.pending().collect::<Vec<_>>(),
        [level(3, 12, Level::Low), level(1, 11, Level::High)],
        "the rest stays, in order"
    );
    assert_eq!(s.pop(), Some(level(3, 12, Level::Low)));
    assert_eq!(s.pop(), Some(level(1, 11, Level::High)));
    assert!(!s.is_noted());
    assert_eq!(s.pop(), None);
    let _ = s.note(3, ps(13), NoteChange::Level(Level::High));
    assert_eq!(
        s.pop(),
        Some(level(3, 13, Level::High)),
        "a line taken empty is noted afresh"
    );
}

#[test]
fn a_pop_allocates_nothing_in_steady_state() {
    let mut s = store();
    let cycle = |s: &mut NotedLines<Level>| {
        for at in 0..8 {
            let value = if at % 2 == 0 { Level::High } else { Level::Low };
            let _ = s.note(
                usize::try_from(at % 4).unwrap(),
                ps(at),
                NoteChange::Level(value),
            );
            let _ = s.pop();
        }
    };
    cycle(&mut s);
    let info = allocation_counter::measure(|| cycle(&mut s));
    assert_eq!(info.count_total, 0);
}

#[test]
fn an_occurrence_on_a_level_line_is_noted_and_keeps_the_lines_value() {
    let mut s = store();
    let high = NoteChange::Level(Level::High);
    assert_eq!(s.note(1, ps(3), high), Noted::Stored { first: true });
    assert_eq!(
        s.note(1, ps(4), NoteChange::Occurrence),
        Noted::Stored { first: false }
    );
    assert_eq!(
        s.value(1),
        Some(&Level::High),
        "an occurrence sets no value"
    );
    let notes: Vec<_> = taken(&mut s)
        .into_iter()
        .map(|n| (n.at, n.change))
        .collect();
    assert_eq!(notes, [(ps(3), high), (ps(4), NoteChange::Occurrence)]);
}

#[test]
fn a_pop_of_a_noted_stream_takes_one_occurrence() {
    let mut s = NotedStream::<u8>::default();
    assert_eq!(s.pop(), None, "nothing noted");
    assert_eq!(s.note(ps(10)), Noted::Stored { first: true });
    assert_eq!(s.note(ps(12)), Noted::Stored { first: false });
    let first = s.pop().map(|n| (n.line, n.at, n.change));
    assert_eq!(first, Some((0, ps(10), NoteChange::Occurrence)));
    assert_eq!((s.is_noted(), s.count()), (true, 2), "one left of two seen");
    assert_eq!(s.pop().map(|n| n.at), Some(ps(12)));
    assert_eq!((s.pop(), s.is_noted()), (None, false));
}

#[test]
fn a_rejoin_notes_every_line_s_value_at_its_instant_and_drops_the_changes_before() {
    let mut s = store();
    let _ = s.note(2, ps(10), NoteChange::Level(Level::High));
    let _ = s.note(2, ps(11), NoteChange::Level(Level::Low));
    let _ = s.note(1, ps(12), NoteChange::Level(Level::High));
    let notes = *s.notes;
    s.rejoin(ps(20));
    assert_eq!(*s.notes, notes + 1, "a read view over the store goes red");
    assert_eq!(
        s.pending().collect::<Vec<_>>(),
        [
            level(0, 20, Level::Low),
            level(1, 20, Level::High),
            level(2, 20, Level::Low),
            level(3, 20, Level::Low)
        ],
        "in line order"
    );
    assert_eq!(
        s.note(1, ps(21), NoteChange::Level(Level::Low)),
        Noted::Stored { first: false },
        "a change after the rejoin is noted after it"
    );
}

#[test]
fn a_rejoin_of_a_noted_stream_drops_its_occurrences_and_keeps_them_seen() {
    let mut s = NotedStream::<u8>::default();
    let _ = s.note(ps(10));
    let _ = s.note(ps(12));
    s.rejoin();
    assert_eq!((s.is_noted(), s.last_noted(), s.count()), (false, None, 2));
}
