use super::*;

type Line = PortNumber<1, 3>;

#[test]
fn a_port_number_is_its_number_inside_its_range_only() {
    let line = Line::try_from(2).unwrap();
    assert_eq!((line.number(), usize::from(line), line.index()), (2, 2, 1));
    let out = PortOutOfRange {
        number: 4,
        first: 1,
        last: 3,
    };
    assert_eq!(Line::try_from(4), Err(out));
    assert_eq!(Line::try_from(0).unwrap_err().number, 0);
    assert_eq!(out.to_string(), "port number 4 is outside 1..=3");
    assert_eq!(
        PortNumber::<0, { usize::MAX }>::try_from(70_000).map(PortNumber::number),
        Ok(70_000),
        "a number past 16 bits inside the range"
    );
}

#[test]
fn a_port_number_range_counts_and_indexes_its_numbers() {
    assert_eq!(Line::COUNT, 3);
    assert_eq!(PortNumber::<5, 4>::COUNT, 0, "an empty range");
    assert_eq!(Line::from_index(0).map(PortNumber::number), Some(1));
    assert_eq!(Line::from_index(2).map(PortNumber::number), Some(3));
    assert_eq!(Line::from_index(3), None);
    assert_eq!(PortNumber::<1, 3>::from_index(usize::MAX), None);
    assert_eq!(Line::try_from(1).unwrap().name(), "");
}

#[test]
fn a_port_number_is_an_array_index_by_its_position() {
    use crate::model::cells::ElementIndex;
    let line = Line::from_element(1);
    assert_eq!((line.number(), line.element()), (2, 1));
    assert_eq!(
        PortNumber::<0, { usize::MAX }>::from_element(70_000).number(),
        70_000,
        "a position past 16 bits is its own number"
    );
}

#[test]
fn a_single_port_is_the_index_unit() {
    assert_eq!(<() as PortIndex>::COUNT, 1);
    assert_eq!(().index(), 0);
    assert_eq!(<() as PortIndex>::from_index(0), Some(()));
    assert_eq!(<() as PortIndex>::from_index(1), None);
    assert_eq!(().name(), "");
    assert_eq!(
        <() as PortIndex>::key_index(()),
        0,
        "a handle of a single port names it by `()`"
    );
}

#[test]
fn a_handle_names_a_numbered_port_by_its_number_and_one_outside_by_an_index_past_the_group() {
    assert_eq!(Line::key_index(1), 0);
    assert_eq!(Line::key_index(3), 2);
    assert_eq!(
        Line::key_index(4),
        3,
        "one past the group: the build refuses it"
    );
    assert_eq!(Line::key_index(0), usize::MAX, "below the group");
    assert_eq!(
        PortNumber::<0, 99_999>::key_index(69_999),
        69_999,
        "an index past 16 bits keeps its value"
    );
}

#[test]
fn a_group_has_one_port_per_index() {
    let mut lines: Each<Line, u32> =
        Each::from_fn(|line: Line| u32::try_from(line.number()).unwrap() * 10);
    let one = Line::try_from(1).unwrap();
    assert_eq!(lines[one], 10);
    lines[one] = 11;
    let all: Vec<(usize, u32)> = lines.iter().map(|(l, &v)| (l.number(), v)).collect();
    assert_eq!(all, [(1, 11), (2, 20), (3, 30)]);
}

#[test]
fn a_stream_keeps_its_items_until_released_and_counts_them_all() {
    let mut stream = Stream::default();
    for item in [1, 2, 3] {
        stream.push(item);
    }
    assert_eq!(
        (stream.count(), stream.since(0), stream.since(2)),
        (3, &[1, 2, 3][..], &[3][..])
    );
    stream.release(2);
    assert_eq!(stream.since(0), [3], "released items are gone");
    assert_eq!(stream.since(2), [3]);
    assert_eq!(stream.since(3), [] as [i32; 0]);
    assert_eq!(stream.since(9), [] as [i32; 0], "past the count");
    stream.release(9);
    stream.push(4);
    assert_eq!((stream.count(), stream.since(3)), (4, &[4][..]));
}

#[test]
fn a_finite_type_lists_its_whole_domain() {
    assert_eq!(bool::ALL, [false, true]);
    assert_eq!(Level::ALL, [Level::Low, Level::High]);
    assert_eq!(Ack::default(), Ack { last: false });
}

#[test]
fn an_unconnected_clock_input_reads_a_stopped_clock_and_a_value_input_its_default() {
    let clock = super::Polled::<crate::Clock>::default();
    assert!(!clock.runs(), "a stopped clock");
    assert_eq!(*super::Polled::<u8>::default(), 0);
}

/// Compiles only where `C`'s mirror is `M` and `M`'s is `C`.
fn mirrors<C: Connector<Mirror = M>, M: Connector<Mirror = C>>() -> (usize, usize) {
    (size_of::<C::Out>(), size_of::<M::Out>())
}

#[test]
fn the_dma_handshakes_ends_mirror_each_other_and_read_their_input_halves() {
    assert_eq!(
        mirrors::<Requester<u16>, Handshake<u16>>(),
        (2, size_of::<Stream<Ack>>()),
        "the request out, the acknowledges out"
    );
    let mut requester = Requester::<u16>::default();
    let _ = requester.acks_mut().note(sim_types::Instant::from_ps(5));
    assert_eq!((requester.count(), requester.is_noted()), (1, true));
    let mut handshake = Handshake::<u16>::default();
    assert_eq!(**handshake, 0, "an unconnected request reads the default");
    **handshake.req_mut().cell() = 3;
    assert_eq!(**handshake, 3);
    assert!(format!("{handshake:?}").starts_with("Handshake"));
    assert!(format!("{requester:?}").starts_with("Requester"));
}

#[test]
fn a_handshake_appends_its_acknowledges_and_releases_the_seen_ones() {
    let mut handshake = Handshake::<u16>::default();
    handshake.ack(Ack { last: false });
    handshake.ack(Ack { last: true });
    assert_eq!(handshake.acks().count(), 2);
    assert_eq!(handshake.acks().since(1), [Ack { last: true }]);
    handshake.release(1);
    assert_eq!(
        (handshake.acks().count(), handshake.acks().since(0)),
        (2, &[Ack { last: true }][..]),
        "the count stays, the seen item goes"
    );
}

#[test]
fn two_streams_are_equal_by_their_count_and_items() {
    let mut a = Stream::<u8>::default();
    let mut b = Stream::<u8>::default();
    assert_eq!(a, b);
    a.push(1);
    assert_ne!(a, b, "another count");
    b.push(2);
    assert_ne!(a, b, "the same count, other items");
    a.release(1);
    b.release(1);
    assert_eq!(a, b, "both released: the same count, nothing retained");
}

#[test]
fn a_stream_after_seen_items_hands_its_one_item_to_a_receiver_that_saw_them() {
    let stream = Stream::after(5, 9_u8);
    assert_eq!(stream.count(), 6);
    assert_eq!(stream.since(5), [9]);
    assert_eq!(stream.since(6), [] as [u8; 0]);
}

/// Each value of a finite type has a bit of its own, one bit wide.
fn bits_of<T: Finite>() -> Vec<u32> {
    T::ALL.iter().map(|v| v.bit()).collect()
}

#[test]
fn each_finite_value_has_a_bit_of_its_own() {
    assert_eq!(bits_of::<bool>(), [0b01, 0b10]);
    assert_eq!(bits_of::<Level>(), [0b01, 0b10]);
}
