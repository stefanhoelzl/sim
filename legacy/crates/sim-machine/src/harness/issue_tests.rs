//! The issue of a harness request allocates nothing: building it, stamping its port, and keeping it as the machine's
//! access of the test core ([`TestAccess::of`]); `h.access` itself logs the host call, and the harness is no named hot
//! path. The access gives back the request as its port issued it: its kind, address, size, lanes, data, attributes,
//! and port.

use sim_periph::Size;
use sim_periph::access::{Kind, MasterPort, Neutral, NeutralAttrs, Request};

use super::TestAccess;

/// The request of `addr`: a byte write of 7 by unprivileged software, issued on `port`.
fn issued(addr: u32, port: MasterPort) -> Request<Neutral> {
    let req = Request::write(addr, 7).with_size(Size::Byte, Size::Byte.lanes_at(addr));
    req.with_attrs(NeutralAttrs::UNPRIVILEGED).issued_by(port)
}

/// The values of `req` a step reads.
fn values(req: &Request<Neutral>) -> (Kind, u32, Size, u32, u32, NeutralAttrs, MasterPort) {
    let attrs = *req.attrs();
    let (kind, addr, size, lanes, data) =
        (req.kind(), req.addr(), req.size(), req.lanes(), req.data());
    (kind, addr, size, lanes, data, attrs, req.master())
}

#[test]
fn issuing_a_harness_request_allocates_nothing() {
    let port = MasterPort::from_parts(0, 1);
    let mut accesses = [None; 2];
    sim_engine::set_attribution(true);
    for (access, addr) in accesses.iter_mut().zip([0x10, 0x15]) {
        *access = Some(TestAccess::of(&issued(addr, port)));
    }
    let allocs = sim_engine::take_allocs();
    sim_engine::set_attribution(false);
    assert_eq!(allocs.count, 0, "{allocs:?}");
    let [_, Some(access)] = accesses else {
        panic!("both requests issued: {accesses:?}");
    };
    assert_eq!(values(&access.request()), values(&issued(0x15, port)));
}

#[test]
fn a_read_and_a_fetch_come_back_as_issued() {
    let port = MasterPort::from_parts(0, 0);
    let read = Request::read(0x10).issued_by(port);
    assert_eq!(values(&TestAccess::of(&read).request()), values(&read));
    let fetch = Request::new(
        sim_types::AccessKind::Fetch,
        0x12,
        Size::Half,
        None,
        NeutralAttrs::PRIVILEGED,
    );
    let fetch = fetch.issued_by(port);
    assert_eq!(fetch.kind(), Kind::Fetch);
    assert_eq!(values(&TestAccess::of(&fetch).request()), values(&fetch));
}
