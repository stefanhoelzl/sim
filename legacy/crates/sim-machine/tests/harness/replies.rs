//! The replies of read and write methods through the harness: errors, latencies, and stalls.
//!
//! An error answer reaches the test; an access with a latency completes after it, and a stalled one repeats where
//! its timeline has the value (memory-access.md "Replies and latency"). The harness returns each access complete,
//! at its completion instant (testing.md "The running harness"). A timed access crosses to the master once, after
//! the register's lanes, read actions, and writes.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{BusError, Freq, Instant, Size};

use slow::Slow;

/// The registers of `Slow`: `DR` (a read answered after three edges of `bus`), `SR` (a read refused while locked),
/// `KEYR` (the key that unlocks, refused if wrong), `CR` (storage whose write stalls while busy, until 1 us), `HUNG`
/// (a read stalled on a timeline that never changes), `IDLE` (a read answered after an edge of the clock `idle`,
/// which no test starts), `ATT` (the attempts of `CR`'s and `GO`'s writes), `TRC` (a read-clear storage field `HIT`
/// beside a field `V` read after an edge), `TW` (a storage field `A` beside a field `B` written after an edge), `SW`
/// (a storage field `A` beside a field `B` whose write stalls while busy), `KEPT` (`SW.B` and `SW.A` as `B`'s
/// last attempt found them), `GO` (a write whose first attempt stalls until a timeline that already has the value),
/// `LOOP` (a read stalled until a timeline that already has the value, every time), `ZERO` (a read after no edge of
/// `bus`), `STC` (a read-clear storage field `HIT` beside a field `V` whose read stalls while busy), and `WIN` (a
/// read stalled outside the window from 50 ns to 100 ns, which reads 1 inside it).
macro_rules! slow_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DR @ 0x0 reset 0x0 { V @ 0:32 ro; }
            SR @ 0x4 reset 0x0 { V @ 0:32 ro; }
            KEYR @ 0x8 reset 0x0 { KEY @ 0:32 wo; }
            CR @ 0xC reset 0x0 { V @ 0:32 rw; }
            HUNG @ 0x10 reset 0x0 { V @ 0:32 ro; }
            IDLE @ 0x14 reset 0x0 { V @ 0:32 ro; }
            ATT @ 0x18 reset 0x0 { N @ 0:32 ro; }
            TRC @ 0x1C reset 0x0 { HIT @ 0 rw + rc; V @ 8:8 ro; }
            TW @ 0x20 reset 0x0 { A @ 0:8 rw; B @ 8:8 rw; }
            SW @ 0x24 reset 0x0 { A @ 0:8 rw; B @ 8:8 rw; }
            KEPT @ 0x28 reset 0x0 { B @ 0:8 ro; A @ 8:8 ro; }
            GO @ 0x2C reset 0x0 { V @ 0:32 wo; }
            LOOP @ 0x30 reset 0x0 { V @ 0:32 ro; }
            ZERO @ 0x34 reset 0x0 { V @ 0:32 ro; }
            STC @ 0x38 reset 0x0 { HIT @ 0 rw + rc; V @ 8:8 ro; }
            WIN @ 0x3C reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A peripheral that answers with errors, latencies, and stalls.
#[sim_regs_macro::model(regs = slow_regs)]
pub mod slow {
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Latency, Now, Seek, Step};
    use sim_periph::{BusError, Clock, FieldWrite, Instant, Polled, State};

    /// The key `KEYR` unlocks with.
    pub const KEY: u32 = 0x4567_0123;

    /// The value `DR` reads.
    pub const VALUE: u32 = 0xA1B2_C3D4;

    /// The description.
    pub struct Slow {}

    struct Model {
        pub bus: Polled<Clock>,
        pub idle: Polled<Clock>,
        #[default(true)]
        locked: State<bool>,
        /// The attempts of `CR`'s and `GO`'s writes.
        attempts: State<u32>,
        /// `SW.B` and `SW.A` as the last attempt of `B`'s write found them.
        kept: State<u8>,
        kept_a: State<u8>,
        /// Set by `GO`'s first attempt.
        ready: State<bool>,
    }

    impl Model {
        /// Busy until 1 us.
        fn busy() -> impl Seek<Value = bool> {
            Step::now(true).then_at(Instant::from_ps(1_000_000), false)
        }

        /// One edge of `bus`.
        fn edge(&self) -> Latency {
            Latency::edges(&*self.bus, 1)
        }

        #[read(DR)]
        fn dr(&self) -> Reply<u32, BusError> {
            Reply::ok(VALUE).after(Latency::edges(&*self.bus, 3))
        }

        #[read(SR)]
        fn sr(&self) -> Result<u32, BusError> {
            if *self.locked {
                Err(BusError::Denied)
            } else {
                Ok(1)
            }
        }

        #[write(KEYR.KEY)]
        fn keyr(&mut self, req: FieldWrite<SlowKeyr, u32>) -> Result<(), BusError> {
            if req.written() != KEY {
                return Err(BusError::Denied);
            }
            *self.locked = false;
            Ok(())
        }

        #[write(CR)]
        fn cr(&mut self, fx: &mut Effects, req: SlowCrWrite) -> Reply<(), BusError> {
            *self.attempts += 1;
            if fx.value(&Self::busy()) {
                return Reply::stall_until(&Self::busy(), false);
            }
            *self.cr.v = req.written().bits();
            Reply::ok(())
        }

        #[read(HUNG)]
        fn hung(&self) -> Reply<u32, BusError> {
            Reply::stall_until(&Step::now(true), false)
        }

        #[read(IDLE)]
        fn idle(&self) -> Reply<u32, BusError> {
            Reply::ok(1).after(Latency::edges(&*self.idle, 1))
        }

        #[read(ATT)]
        fn att(&self) -> u32 {
            *self.attempts
        }

        #[read(TRC.V)]
        fn trc_v(&self) -> Reply<u8, BusError> {
            Reply::ok(1).after(self.edge())
        }

        #[write(TW.B)]
        fn tw_b(&mut self, req: FieldWrite<SlowTw, u8>) -> Reply<(), BusError> {
            *self.tw.b = req.written();
            Reply::ok(()).after(self.edge())
        }

        #[write(SW.B)]
        fn sw_b(&mut self, fx: &mut Effects, req: FieldWrite<SlowSw, u8>) -> Reply<(), BusError> {
            *self.kept = *self.sw.b;
            *self.kept_a = *self.sw.a;
            *self.sw.b = req.written();
            if fx.value(&Self::busy()) {
                return Reply::stall_until(&Self::busy(), false);
            }
            Reply::ok(())
        }

        #[read(KEPT.B)]
        fn kept_b(&self) -> u8 {
            *self.kept
        }

        #[read(KEPT.A)]
        fn kept_sw_a(&self) -> u8 {
            *self.kept_a
        }

        #[read(STC.V)]
        fn stc_v(&self) -> Reply<u8, BusError> {
            if Now::default().value(&Self::busy()) {
                return Reply::stall_until(&Self::busy(), false);
            }
            Reply::ok(1)
        }

        #[write(GO)]
        fn go(&mut self) -> Reply<(), BusError> {
            *self.attempts += 1;
            if *self.ready {
                return Reply::ok(());
            }
            // The timeline already has the value: the access repeats in this instant.
            *self.ready = true;
            Reply::stall_until(&Step::now(true), true)
        }

        #[read(ZERO)]
        fn zero(&self) -> Reply<u32, BusError> {
            Reply::ok(9).after(Latency::edges(&*self.bus, 0))
        }

        /// Open from 50 ns to 100 ns.
        fn window() -> impl Seek<Value = bool> {
            Step::now(false)
                .then_at(Instant::from_ps(50_000), true)
                .then_at(Instant::from_ps(100_000), false)
        }

        #[read(WIN)]
        fn win(&self) -> Reply<u32, BusError> {
            if !Now::default().value(&Self::window()) {
                return Reply::stall_until(&Self::window(), true);
            }
            Reply::ok(1)
        }

        #[read(LOOP)]
        fn looping(&self) -> Reply<u32, BusError> {
            Reply::stall_until(&Step::now(true), true)
        }
    }
}

const DR: u32 = 0x0;
const SR: u32 = 0x4;
const KEYR: u32 = 0x8;
const CR: u32 = 0xC;
const HUNG: u32 = 0x10;
const IDLE: u32 = 0x14;
const ATT: u32 = 0x18;
const TRC: u32 = 0x1C;
const TW: u32 = 0x20;
const SW: u32 = 0x24;
const KEPT: u32 = 0x28;
const GO: u32 = 0x2C;
const LOOP: u32 = 0x30;
const ZERO: u32 = 0x34;
const STC: u32 = 0x38;
const WIN: u32 = 0x3C;

const fn ns(v: u64) -> Instant {
    Instant::from_ps(v * 1_000)
}

/// A harness of `Slow` with `bus` at 25 MHz from 0: an edge every 40 ns.
fn slow() -> Harness {
    let slow = Slow::default();
    let bus = slow.bus();
    let mut h = Harness::of(slow).expect("the harness builds");
    h.clock(&bus, Freq::hz(25_000_000).ok());
    h
}

#[test]
fn harness_access_returns_at_completion() {
    let mut h = slow();
    h.advance_to(ns(10));
    assert_eq!(h.access(Request::read(DR)), Reply::ok(slow::VALUE));
    assert_eq!(h.now(), ns(120), "the third 25 MHz edge after 10 ns");
}

/// A timed read of a byte answers that byte: the lanes are taken before the access crosses.
#[test]
fn a_timed_byte_read_answers_its_lane() {
    let mut h = slow();
    assert_eq!(
        h.access(Request::read(DR + 1).with_size(Size::Byte, Size::Byte.lanes_at(DR + 1))),
        Reply::ok(0xC3)
    );
    assert_eq!(h.now(), ns(120));
}

/// A timed read applies the read actions of the register: its read-clear field clears.
#[test]
fn a_timed_read_clears_its_read_clear_field() {
    let mut h = slow();
    assert_eq!(h.access(Request::write(TRC, 1)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(TRC)),
        Reply::ok(0x101),
        "HIT and V, after an edge"
    );
    assert_eq!(h.now(), ns(40));
    assert_eq!(
        h.access(Request::read(TRC)),
        Reply::ok(0x100),
        "HIT cleared by the read"
    );
}

/// A timed field write stores the storage field beside it.
#[test]
fn a_timed_field_write_stores_the_storage_field_beside_it() {
    let mut h = slow();
    assert_eq!(h.access(Request::write(TW, 0x0201)), Reply::ok(0));
    assert_eq!(h.now(), ns(40));
    assert_eq!(h.access(Request::read(TW)), Reply::ok(0x0201));
}

/// The attempt of a stalled field write commits its method's own stores: the repeat finds `B` stored, and the storage
/// field `A` beside it unchanged until the repeat.
#[test]
fn a_stalled_field_write_keeps_its_own_bits() {
    let mut h = slow();
    assert_eq!(h.access(Request::write(SW, 0x0201)), Reply::ok(0));
    assert_eq!(h.now(), ns(1_000));
    assert_eq!(
        h.access(Request::read(KEPT)),
        Reply::ok(0x0002),
        "B as the stalled attempt stored it, A not yet written"
    );
    assert_eq!(h.access(Request::read(SW)), Reply::ok(0x0201));
}

/// A stalled read is no access until its repeat: the read-clear field clears once, at the repeat, and the read
/// answers it set.
#[test]
fn a_stalled_read_clears_its_read_clear_field_at_the_repeat() {
    let mut h = slow();
    assert_eq!(h.access(Request::write(STC, 1)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(STC)),
        Reply::ok(0x0101),
        "HIT and V, at the repeat"
    );
    assert_eq!(h.now(), ns(1_000));
    assert_eq!(
        h.access(Request::read(STC)),
        Reply::ok(0x0100),
        "HIT cleared once, by the repeat"
    );
}

/// A tool's read hands no timed answer over, so a later untimed error stays an error at once.
#[test]
fn a_peek_of_a_timed_register_leaves_no_timed_answer() {
    let mut h = slow();
    assert_eq!(h.peek(DR), Some(slow::VALUE));
    assert_eq!(sim_types::track::take_timed(), None);
    assert_eq!(h.peek(DR), Some(slow::VALUE));
    assert_eq!(h.access(Request::read(SR)), Reply::err(BusError::Denied));
    assert_eq!(h.now(), Instant::ZERO);
}

#[test]
fn a_read_method_result_answers_the_error() {
    let mut h = slow();
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::err(BusError::Denied),
        "locked"
    );
    assert_eq!(h.access(Request::write(KEYR, slow::KEY)), Reply::ok(0));
    assert_eq!(h.access(Request::read(SR)), Reply::ok(1), "unlocked");
    assert_eq!(h.now(), Instant::ZERO, "untimed answers take no time");
}

#[test]
fn a_wrong_key_answers_the_bus_error() {
    let mut h = slow();
    assert_eq!(
        h.access(Request::write(KEYR, 0x1234)),
        Reply::err(BusError::Denied)
    );
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::err(BusError::Denied),
        "still locked"
    );
}

/// Each attempt of a stalled write commits its writes, and the repeat at 1 us, against the state then, stores.
#[test]
fn a_stalled_write_repeats_where_its_timeline_has_the_value() {
    let mut h = slow();
    assert_eq!(h.access(Request::write(CR, 5)), Reply::ok(0));
    assert_eq!(h.now(), ns(1_000));
    assert_eq!(
        h.access(Request::read(ATT)),
        Reply::ok(2),
        "the stalled attempt and the repeat"
    );
    assert_eq!(h.access(Request::read(CR)), Reply::ok(5));
}

/// A stall on a timeline that already has the value repeats once in its own instant, and the repeat passes. The test
/// that fails without the rule is `a_stall_that_repeats_in_its_own_instant_again_panics`, which hangs.
#[test]
fn a_stall_its_attempt_ends_repeats_in_its_own_instant() {
    let mut h = slow();
    assert_eq!(h.access(Request::write(GO, 1)), Reply::ok(0));
    assert_eq!(h.now(), Instant::ZERO);
    assert_eq!(h.access(Request::read(ATT)), Reply::ok(2));
}

/// A latency of no edge is none: the read answers at once, untimed, even inside `same_instant`.
#[test]
fn a_read_after_zero_edges_answers_untimed() {
    let mut h = slow();
    assert_eq!(
        h.same_instant(|s| s.access(Request::read(ZERO))),
        [Reply::ok(9)]
    );
    assert_eq!(sim_types::track::take_timed(), None, "no timed answer");
    assert_eq!(h.now(), Instant::ZERO);
}

/// The machine holds a stall repeated in its own instant that asks for that instant again until a change of what its
/// attempt read, which no write and no action of the model ever makes here: the access never completes
/// (`harness-access-completes`). A stall that a model's own action wakes completes (`held_wake_tests.rs`).
#[test]
#[should_panic(
    expected = "a held access that completes within 1 s of simulated time: Read of 0x30 on port 0 \
                (harness-access-completes)"
)]
fn a_stall_that_repeats_in_its_own_instant_again_panics() {
    let _ = slow().access(Request::read(LOOP));
}

/// Accesses with a latency and a stall inside `same_instant` complete before it returns, their replies in issue
/// order; the harness's time is then the last completion (`OD4-15`).
#[test]
fn same_instant_returns_after_the_last_completion() {
    let mut h = slow();
    h.advance_to(ns(10));
    let replies = h.same_instant(|s| {
        s.access(Request::read(DR));
        s.access(Request::write(CR, 5));
        s.access(Request::read(SR));
    });
    assert_eq!(
        replies,
        [
            Reply::ok(slow::VALUE),
            Reply::ok(0),
            Reply::err(BusError::Denied)
        ]
    );
    assert_eq!(h.now(), ns(1_000), "the stalled write's repeat at 1 us");
    assert_eq!(
        h.access(Request::read(ATT)),
        Reply::ok(2),
        "the stalled attempt and the repeat"
    );
    assert_eq!(h.access(Request::read(CR)), Reply::ok(5));
}

/// Inside `same_instant`, a latency issued first and completing at 120 ns and a stall issued after it whose repeat
/// comes at 50 ns: the stall repeats at 50 ns, inside its window (from 100 ns on it would stall forever), before the
/// latency's completion; the replies stay in issue order.
#[test]
fn same_instant_completes_its_held_accesses_in_the_order_of_their_instants() {
    let mut h = slow();
    h.advance_to(ns(10));
    let replies = h.same_instant(|s| {
        s.access(Request::read(DR));
        s.access(Request::read(WIN));
    });
    assert_eq!(replies, [Reply::ok(slow::VALUE), Reply::ok(1)]);
    assert_eq!(h.now(), ns(120), "the latency's completion, the last");
}

/// A latency inside `same_instant` alone: the harness's time is its completion.
#[test]
fn a_latency_inside_same_instant_ends_at_its_completion() {
    let mut h = slow();
    h.advance_to(ns(10));
    let replies = h.same_instant(|s| s.access(Request::read(DR)));
    assert_eq!(replies, [Reply::ok(slow::VALUE)]);
    assert_eq!(h.now(), ns(120), "the third 25 MHz edge after 10 ns");
}

#[test]
#[should_panic(
    expected = "a held access that completes within 1 s of simulated time: Read of 0x10 on port 0 \
                (harness-access-completes)"
)]
fn a_stall_without_a_known_change_panics() {
    let _ = slow().access(Request::read(HUNG));
}

#[test]
#[should_panic(
    expected = "a held access that completes within 1 s of simulated time: Read of 0x14 on port 0 \
                (harness-access-completes)"
)]
fn a_latency_on_a_stopped_clock_panics() {
    let _ = slow().access(Request::read(IDLE));
}
