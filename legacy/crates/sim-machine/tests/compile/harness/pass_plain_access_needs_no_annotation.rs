//! The plain `h.access(Request::read(addr))` and `h.access(Request::write(addr, data))` build with no type
//! annotation: the constructors are on the request of the framework's memory system, the type `access` takes.
use sim_machine::{Harness, Memory, TestPort};
use sim_periph::access::Request;

fn main() {
    let mut h = Harness::default()
        .at(0x2000_0000, Memory::new(8))
        .build()
        .unwrap();
    let _ = h.access(Request::write(0x2000_0000, 1));
    let _ = h.access(Request::read(0x2000_0000));
    let _ = h.on(TestPort::P1).access(Request::read(0x2000_0004));
    let _ = h.same_instant(|s| {
        s.access(Request::write(0x2000_0004, 2));
        s.on(TestPort::P2).access(Request::read(0x2000_0004));
    });
}
