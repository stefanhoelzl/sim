//! The STM32 bus between the bus masters and the peripheral windows.
//!
//! Specs: memory-access.md "The middleware traits". The AHB-to-APB bridge ([`ApbBridge`]) is the middleware of every
//! APB bus's input from its AHB bus (`apb.input(ahb).with(bridge.middleware())`); AHB ranges need none. The RCC's
//! gate in front of a peripheral answers by the STM32 off-rule while the peripheral's enable bit is off
//! ([`crate::rcc::BusGate`]).

use sim_periph::Size;

pub use apb_bridge::ApbBridge;

/// Whether the bridge widens an access of `size` at `addr`: a byte or half-word inside one word.
const fn widened(addr: u32, size: Size) -> bool {
    !matches!(size, Size::Word) && (addr & 3) + size.bytes() <= 4
}

/// The STM32 AHB-to-APB bridge, a `#[model]` middleware: it goes on the input of an APB bus with its handle
/// `bridge.middleware()`.
#[sim_regs_macro::model]
pub mod apb_bridge {
    use super::{replicated, widened};
    use sim_armv8m_bus::Armv8mAhb5;
    use sim_periph::Size;
    use sim_periph::access::{Kind, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The STM32 AHB-to-APB bridge.
    ///
    /// An 8- or 16-bit access to an APB register becomes a 32-bit access, the bridge
    /// duplicating the written byte or half-word into all lanes; a read is a full 32-bit read with all its side
    /// effects, of which the bridge returns the addressed lanes. The widening raises no bus error and no trace
    /// warning. Word accesses and accesses that cross a word boundary pass unchanged (the window decides about the
    /// latter). The APB models therefore only see 32-bit accesses.
    ///
    /// [RM0456 r7 §2.1.12 p.133: "When an 8- or 16-bit access is performed on an APB register, the access is
    /// transformed into a 32-bit access: the bridge duplicates the 8- or 16-bit data to feed the 32-bit vector."]
    pub struct ApbBridge {}

    /// The bridge's model: it has no state.
    struct Model {}

    /// The bridge as middleware on the input of an APB bus (`bridge.middleware()`): a widened access goes on as the
    /// aligned word access in every lane, a written byte or half-word duplicated into all of them, and the framework
    /// returns the addressed lanes of the word's reply to the narrow access (memory-access.md "Places and `within`").
    /// The answer reads only the request's size and address, so it holds for the life of the build.
    impl MemoryAccessMiddleware<Armv8mAhb5> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Armv8mAhb5>) -> Route<Armv8mAhb5> {
            let size = req.size();
            if !widened(req.addr(), size) {
                return Route::pass();
            }
            let word = req
                .with_addr(req.addr() & !3)
                .with_size(Size::Word, u32::MAX);
            Route::forward(match req.kind() {
                Kind::Write => word.with_data(replicated(req.data(), size)),
                Kind::Read | Kind::Fetch => word,
            })
        }
    }
}

/// The written `data` of an access of `size`, duplicated into every lane of a word: its low `size` bytes times the
/// pattern of a 1 in each unit (`0x0101_0101` for a byte, `0x0001_0001` for a half-word).
const fn replicated(data: u32, size: Size) -> u32 {
    (data & size.mask()) * (u32::MAX / size.mask())
}

/// The bridge's middleware form in a harness, in front of a test memory that records what reaches it.
#[cfg(test)]
mod middleware_tests {
    use super::ApbBridge;
    use sim_machine::{Accessed, Harness, Memory, TestPort};
    use sim_periph::access::{Neutral, Request};
    use sim_periph::model::Reply;
    use sim_periph::{BusError, Size};

    /// The base of the memory behind the bridge.
    const APB: u32 = 0x4000_0000;

    /// The bytes of that memory.
    const SPAN: u32 = 0x20;

    /// A harness with a test memory at [`APB`], behind the bridge if `bridge`, its word at `APB + 0x0C` written with
    /// `0x1122_3344` first.
    fn harness(bridge: bool) -> Harness {
        let h = Harness::default().at(APB, Memory::new(SPAN));
        let h = if bridge {
            let bridge = ApbBridge::default();
            let position = bridge.middleware();
            h.with(APB..APB + SPAN, position).join(bridge)
        } else {
            h
        };
        let mut h = h.build().expect("the harness builds");
        assert_eq!(
            h.access(Request::write(APB + 0x0C, 0x1122_3344)),
            Reply::ok(0)
        );
        h
    }

    /// `req` on a fresh [`harness`]: the reply and the accesses the memory saw after the first write; no access
    /// warns.
    fn through(bridge: bool, req: Request<Neutral>) -> (Reply<u32, BusError>, Vec<Accessed>) {
        let mut h = harness(bridge);
        let reply = h.access(req);
        assert_eq!(h.warnings(), [], "no warning");
        (reply, h.accesses(APB..APB + SPAN).split_off(1))
    }

    /// A word access the memory saw at `APB + 0x0C`, by the harness's own port at instant 0.
    fn word(value: Option<u32>) -> Accessed {
        Accessed {
            at: sim_periph::Instant::ZERO,
            master: harness(false).port(TestPort::P0),
            addr: APB + 0x0C,
            size: Size::Word,
            value,
        }
    }

    /// A read and a write of `size` at `APB + offset`, the write of `data`.
    fn both(offset: u32, size: Size, data: u32) -> [Request<Neutral>; 2] {
        let (addr, lanes) = (APB + offset, size.lanes_at(APB + offset));
        [Request::read(addr), Request::write(addr, data)].map(|r| r.with_size(size, lanes))
    }

    /// RM0456 r7 §2.1.12 p.133: an 8- or 16-bit access to an APB register becomes a 32-bit access, the written
    /// byte or half-word duplicated into all lanes, and a read returns the addressed lanes of the word; word accesses
    /// and accesses that cross a word boundary pass unchanged, as if the bridge were not there.
    #[test]
    fn apb_bridge_widening_and_lanes() {
        for (offset, size, data, lanes, duplicated) in [
            (0x0D, Size::Byte, 0x56, 0x33, 0x5656_5656),
            (0x0E, Size::Half, 0x1234, 0x1122, 0x1234_1234),
            (0x0C, Size::Byte, 0xAB_CD, 0x44, 0xCDCD_CDCD),
        ] {
            let [read, write] = both(offset, size, data);
            let at = format!("{offset:#x} {size:?}");
            let lanes_read = (Reply::ok(lanes), vec![word(None)]);
            assert_eq!(through(true, read), lanes_read, "{at}: read");
            let written = (Reply::ok(0), vec![word(Some(duplicated))]);
            assert_eq!(through(true, write), written, "{at}: write");
        }
        for (offset, size) in [(0x0C, Size::Word), (0x0F, Size::Half), (0x0E, Size::Word)] {
            for req in both(offset, size, 0x1234_5678) {
                let plain = through(false, req.clone());
                assert_eq!(through(true, req), plain, "{offset:#x} {size:?}: unchanged");
            }
        }
    }

    /// The register list of the refusing target: one register.
    macro_rules! refusing_regs {
        (@model { $($args:tt)* } { $($module:tt)* }) => {
            ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
                DR @ 0x0 reset 0x0 { V @ 0:32 rw; }
            } }
        };
    }

    /// A target that refuses every access to its register with a bus error (an access rule).
    #[sim_regs_macro::model(regs = refusing_regs)]
    pub mod refusing {
        use sim_periph::BusError;
        use sim_periph::access::{NeutralAttrs, RegisterAccess};

        /// The description.
        pub struct Refusing {}

        struct Model {}

        impl Model {
            #[access(DR)]
            fn refused(&self, _attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
                RegisterAccess::Refuse(BusError::BadAccess)
            }
        }
    }

    /// The target's bus error on the widened word access comes back to the narrow access unchanged, and the bridge
    /// warns of nothing.
    #[test]
    fn the_apb_bridge_middleware_passes_the_targets_bus_error_on() {
        let bridge = ApbBridge::default();
        let position = bridge.middleware();
        let built = Harness::default()
            .at(APB, refusing::Refusing::default())
            .with(APB..APB + 4, position)
            .join(bridge)
            .build();
        let mut h = built.expect("the harness builds");
        for (offset, size) in [(1, Size::Byte), (2, Size::Half)] {
            for req in both(offset, size, 0x5A) {
                let reply = h.access(req);
                let refused = Reply::err(BusError::BadAccess);
                assert_eq!(reply, refused, "{offset:#x} {size:?}: the target's error");
            }
        }
        assert_eq!(h.warnings(), [], "no warning of the bridge");
    }
}
