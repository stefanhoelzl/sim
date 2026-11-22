//! Unit tests of `Request`, `Route`, `Kind`, and `MasterPort`.

use super::*;
use crate::access::{BusError, Route, Way};
use crate::model::Reply;
use sim_types::mem::Domain;

/// A memory system of the tests with attributes of its own.
#[derive(Debug)]
enum Tagged {}

impl MemorySystem for Tagged {
    type Attrs = u8;
    type Error = BusError;
}

fn halfword() -> Request<Tagged> {
    Request::new(AccessKind::Data, 0x4001_3806, Size::Half, Some(0xBEEF), 7)
}

/// The reads a route walk records while `f` runs.
fn walked(f: impl FnOnce()) -> Vec<track::Read> {
    let mut reads = Vec::new();
    track::walk(Table::Machine, &mut reads, f);
    reads
}

#[test]
fn request_methods() {
    let req = halfword();
    assert_eq!(
        (req.kind(), req.addr(), req.size(), req.lanes(), req.data()),
        (Kind::Write, 0x4001_3806, Size::Half, 0xFFFF_0000, 0xBEEF)
    );
    assert_eq!(*req.attrs(), 7);
    let way = |route: Route<Tagged>| format!("{:?}", route.into_parts());
    assert_eq!(way(Route::pass()), "(Pass, None)");
    assert_eq!(
        way(Route::answer(Reply::err(BusError::Denied)).within(0x2000_0000..0x2000_1000)),
        "(Answer(Reply(Err(Denied))), Some(536870912..536875008))"
    );
    let (forwarded, within) = Route::forward(req.with_addr(0x0800_0006)).into_parts();
    let Way::Forward(forwarded) = forwarded else {
        panic!("a forward")
    };
    assert_eq!((forwarded.addr(), within), (0x0800_0006, None));
}

#[test]
fn kind_from_access_kind_and_direction() {
    let kind = |why, data| Request::<Tagged>::new(why, 0, Size::Word, data, 0).kind();
    for why in [AccessKind::Data, AccessKind::Stack, AccessKind::VectorFetch] {
        assert_eq!(kind(why, None), Kind::Read, "a load for {why:?}");
    }
    assert_eq!(kind(AccessKind::Fetch, None), Kind::Fetch);
    for why in [
        AccessKind::Data,
        AccessKind::Stack,
        AccessKind::VectorFetch,
        AccessKind::Fetch,
    ] {
        assert_eq!(kind(why, Some(1)), Kind::Write, "a store for {why:?}");
    }
    let read = Request::<Tagged>::new(AccessKind::Data, 0, Size::Word, None, 0);
    assert_eq!(read.data(), 0, "a read carries no data");
}

#[test]
fn read_and_write_build_word_accesses() {
    let read = Request::read(0x2000_0010);
    assert_eq!(
        (
            read.kind(),
            read.addr(),
            read.size(),
            read.lanes(),
            read.data()
        ),
        (Kind::Read, 0x2000_0010, Size::Word, 0xFFFF_FFFF, 0)
    );
    assert_eq!(*read.attrs(), NeutralAttrs::PRIVILEGED);
    let write = Request::write(0x2000_0011, 0x5A);
    assert_eq!(
        (write.kind(), write.size(), write.data()),
        (Kind::Write, Size::Word, 0x5A)
    );
    let byte = write.with_size(Size::Byte, 0x0000_FF00);
    assert_eq!(
        (byte.size(), byte.lanes(), byte.addr(), byte.data()),
        (Size::Byte, 0x0000_FF00, 0x2000_0011, 0x5A)
    );
}

#[test]
fn with_copies_leave_the_original() {
    let req = halfword().issued_by(MasterPort::from_parts(2, 1));
    let moved = req.with_addr(0x0800_0006);
    let attributed = req.with_attrs(9);
    let narrowed = req.with_size(Size::Byte, 0x00FF_0000);
    let data = req.with_data(0x12);
    assert_eq!(moved.addr(), 0x0800_0006);
    assert_eq!(*attributed.attrs(), 9);
    assert_eq!(
        (narrowed.size(), narrowed.lanes()),
        (Size::Byte, 0x00FF_0000)
    );
    assert_eq!(data.data(), 0x12);
    for copy in [&moved, &attributed, &narrowed, &data, &req.clone()] {
        assert_eq!(copy.master(), req.master(), "each copy keeps the master");
        assert_eq!(copy.kind(), Kind::Write);
    }
    assert_eq!(
        (
            req.addr(),
            req.size(),
            req.lanes(),
            req.data(),
            *req.attrs()
        ),
        (0x4001_3806, Size::Half, 0xFFFF_0000, 0xBEEF, 7),
        "the original is unchanged"
    );
}

/// `with_addr` keeps the lanes a `with_size` gave and moves them with the offset of the address in its word.
#[test]
fn with_addr_moves_the_lanes_with_the_offset() {
    let widened = Request::write(0x2000_0010, 0x5A).with_size(Size::Word, 0x0000_FF00);
    assert_eq!(
        widened.with_addr(0x0800_0010).lanes(),
        0x0000_FF00,
        "aligned to aligned"
    );
    let byte = Request::write(0x2000_0011, 0x5A).with_size(Size::Byte, 0x0000_FF00);
    assert_eq!(
        byte.with_addr(0x2000_0012).lanes(),
        0x00FF_0000,
        "offset 1 to 2"
    );
    assert_eq!(
        byte.with_addr(0x2000_0010).lanes(),
        0x0000_00FF,
        "offset 1 to 0"
    );
}

#[test]
fn request_attrs_read_is_recorded() {
    let req = halfword();
    let attrs_read = [track::Read {
        table: Table::Machine,
        cell: track::ATTRS_CELL,
    }];
    let fields = walked(|| {
        let _ = (
            req.kind(),
            req.addr(),
            req.size(),
            req.lanes(),
            req.data(),
            req.master(),
        );
    });
    assert_eq!(fields, [], "the framework's fields are no attribute read");
    assert_eq!(walked(|| assert_eq!(*req.attrs(), 7)), attrs_read);
    let printed = walked(|| {
        let _ = format!("{req:?}");
    });
    assert_eq!(
        printed, attrs_read,
        "printing the request reads its attributes"
    );
}

#[test]
fn master_port_is_copy_and_stamped() {
    let port = MasterPort::from_parts(3, 1);
    let copy = port;
    assert_eq!(
        (port, copy.index()),
        (MasterPort::from_parts(3, 1), 1),
        "a port is Copy"
    );
    let unissued = Request::read(0).master();
    assert_eq!(Request::read(0).issued_by(port).master(), port);
    let debugger = MasterPort::from_parts(u32::MAX, 0);
    assert!(
        ![debugger, MasterPort::from_parts(0, 0), port].contains(&unissued),
        "an unissued request names no slot's port and not the debugger's"
    );
}

#[test]
fn master_id_and_master_port_convert_both_ways() {
    let second = MasterPort::from_parts(3, 1);
    assert_eq!(
        MasterId::from(second),
        MasterId::with_port(3, 1),
        "slot and index"
    );
    assert_eq!(MasterPort::from(MasterId::from(second)), second, "lossless");
    let master = MasterId::new(5);
    assert_eq!(
        (
            MasterPort::from(master),
            MasterId::from(MasterPort::from(master))
        ),
        (MasterPort::from_parts(5, 0), master),
        "a master from its slot is port 0 of that slot"
    );
    assert_eq!(
        MasterId::from(second).index(),
        3,
        "the old master's index is the slot"
    );
    assert_eq!(
        MasterPort::from(MasterId::new(u32::MAX)),
        MasterPort::from_parts(u32::MAX, 0),
        "the debugger's sentinel is the debugger's port"
    );
}

#[test]
fn a_request_prints_its_fields() {
    let req = Request::<Neutral>::new(
        AccessKind::Stack,
        0x2000_0000,
        Size::Word,
        None,
        NeutralAttrs {
            security: Domain(1),
            ..NeutralAttrs::UNPRIVILEGED
        },
    )
    .issued_by(MasterPort::from_parts(0, 1));
    let printed = format!("{req:?}");
    assert!(printed.starts_with(
        "Request { kind: Read, addr: 536870912, size: Word, lanes: 4294967295, data: 0"
    ));
    assert!(
        printed.ends_with("master: MasterPort { slot: 0, index: 1 } }"),
        "{printed}"
    );
}

#[test]
fn a_master_port_keeps_a_port_index_of_any_size() {
    let wide = MasterPort::from_parts(1, usize::MAX);
    assert_eq!(wide.index(), usize::MAX);
    assert_eq!(MasterPort::from(MasterId::from(wide)), wide);
}

/// A request of the neutral memory system reads back from its form ([`RequestForm`]) with every value, for each
/// direction and reason, and the values a step replaced; a form whose direction or reason is no code reads back as
/// none.
#[test]
fn a_request_reads_back_from_its_form() {
    let whys = [
        AccessKind::Data,
        AccessKind::Fetch,
        AccessKind::Stack,
        AccessKind::VectorFetch,
    ];
    let attrs = |kind| NeutralAttrs {
        privilege: 1,
        security: Domain(1),
        debug: true,
        kind,
    };
    let port = MasterPort::from_parts(3, 1);
    for why in whys {
        for data in [None, Some(0x5A)] {
            let req = Request::<Neutral>::new(why, 0x2000_0005, Size::Byte, data, attrs(why));
            let req = req.issued_by(port);
            for req in [req.clone(), req.with_data(0x77), req.with_attrs(attrs(why))] {
                let read = request_of_form(request_form(&req)).unwrap();
                let values =
                    |r: &Request<Neutral>| (r.kind, r.addr, r.size, r.lanes, r.data, r.master);
                assert_eq!(values(&read), values(&req));
                assert_eq!((read.attrs, read.attrs.kind), (req.attrs, why));
                let replaced = |r: &Request<Neutral>| (r.replaced.attrs, r.replaced.data);
                assert_eq!(replaced(&read), replaced(&req));
            }
        }
    }
    let form = request_form(&Request::read(0x10));
    let json = serde_json::to_value(form).unwrap();
    for field in ["kind", "why"] {
        let mut bad = json.clone();
        bad[field] = 9.into();
        let bad: RequestForm = serde_json::from_value(bad).unwrap();
        assert!(request_of_form(bad).is_none(), "{field}");
    }
}
