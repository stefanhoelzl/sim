//! The harness's memories and its access log (testing a model, "Several models and memory"): a `Memory` of any
//! multiple of 4 bytes, a gap between placements answers as unmapped, `h.accesses(range)` gives every access a memory
//! served with its instant, master, address, size, and written value, and a deferred writer defers into a memory,
//! its beats recorded at their own instants, the same in the reference configuration (`.per_beat()`) as by default.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

use sim_machine::{Accessed, Harness, HarnessBuilder, Memory, TestPort};
use sim_periph::access::{MasterPort, Request};
use sim_periph::model::Reply;
use sim_periph::{BusError, Instant, SimDuration, Size};

/// Where the tests place memory.
const SRAM: u32 = 0x2000_0000;
/// The copier's source and destination.
const SRC: u32 = SRAM;
const DST: u32 = SRAM + 0x100;
/// The copier's registers.
const COPIER: u32 = 0x4000_0000;
const FROM: u32 = 0x0;
const LEN: u32 = 0x4;
const COPIED: u32 = 0x8;
const GRANTED: u32 = 0xC;
/// One beat per `PERIOD_PS` after the start.
const PERIOD_PS: u64 = 10;

/// `FROM` (the source address), `LEN` (writing it starts a copy of that many words from `FROM` to `DST`), `COPIED`
/// (the words copied so far), `GRANTED` (bit 0 while the machine grants the source, bit 1 the destination).
macro_rules! copier_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            FROM @ 0x0 reset 0x2000_0000 { V @ 0:32 rw; }
            LEN @ 0x4 reset 0x0 { N @ 0:32 rw; }
            COPIED @ 0x8 reset 0x0 { N @ 0:32 ro; }
            GRANTED @ 0xC reset 0x0 { G @ 0:32 ro; }
        } }
    };
}

/// A deferred writer: word `i` of a copy started at `t` moves at `t + (i + 1) * PERIOD_PS` (a read, then a write),
/// all of them in its catch-ups; a catch-up that may batch tries a bulk copy of the beats due first.
#[sim_regs_macro::model(regs = copier_regs)]
pub mod copier {
    use sim_periph::model::Effects;
    use sim_periph::{
        Bus, CatchUpRequest, Covered, Deferral, FieldWrite, Instant, MasterAccess, SimDuration,
        Size, State, access::NeutralAttrs,
    };
    use sim_types::Addr;

    /// The copier's description.
    pub struct Copier {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        deferral: Deferral,
        start: State<Instant>,
        copied: State<u32>,
    }

    impl Model {
        #[write(LEN.N)]
        fn start(&mut self, fx: &mut Effects, req: FieldWrite<CopierLen, u32>) {
            let len = req.written();
            *self.len.n = len;
            *self.start = fx.instant();
            *self.copied = 0;
            let (from, bytes) = (*self.from.v, 4 * len);
            self.deferral.cover([
                Covered::source(from..from + bytes),
                Covered::destination(crate::DST..crate::DST + bytes),
            ]);
        }

        #[read(COPIED.N)]
        fn copied(&self) -> u32 {
            *self.copied
        }

        #[read(GRANTED.G)]
        fn granted(&self) -> u32 {
            let bytes = 4 * *self.len.n;
            let source = self.deferral.granted(*self.from.v, bytes, false);
            let destination = self.deferral.granted(crate::DST, bytes, true);
            u32::from(source) | u32::from(destination) << 1
        }

        #[catch_up]
        fn catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {
            let now = req.now().instant();
            let due = (0..*self.len.n).take_while(|&i| self.due(i) <= now).count();
            let due = u32::try_from(due).unwrap_or(u32::MAX);
            let first = *self.copied;
            if req.batch && due > first {
                let (src, dst) = (*self.from.v + 4 * first, crate::DST + 4 * first);
                let at = self.due(due - 1);
                if bus
                    .on(())
                    .copy(Addr::new(src), Addr::new(dst), 4 * (due - first), at)
                {
                    *self.copied = due;
                }
            }
            while *self.copied < due {
                self.beat(*self.copied, bus);
                *self.copied += 1;
            }
        }
    }

    impl Model {
        /// The instant of beat `i`.
        fn due(&self, i: u32) -> Instant {
            *self.start + SimDuration::from_ps(u64::from(i + 1) * crate::PERIOD_PS)
        }

        /// Beat `i`: word `i` from the source to the destination, at its instant.
        fn beat(&self, i: u32, bus: &mut dyn Bus) {
            let at = |addr: u32| MasterAccess {
                addr: Addr::new(addr + 4 * i),
                size: Size::Word,
                now: self.due(i),
                attrs: NeutralAttrs::PRIVILEGED,
            };
            let word = bus.on(()).read(at(*self.from.v)).unwrap_or(0);
            let _ = bus.on(()).write(at(crate::DST), word);
        }
    }
}

/// `SEEN` (the word the peeker read).
macro_rules! peeker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SEEN @ 0x0 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A second bus master: at 125 ps, inside a run, it reads `DST + 4`, which the copier's beat at 120 ps writes.
#[sim_regs_macro::model(regs = peeker_regs)]
pub mod peeker {
    use sim_periph::model::Effects;
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Bus, Instant, MasterAccess, Size, State, access::NeutralAttrs};
    use sim_types::Addr;

    /// The peeker's description.
    pub struct Peeker {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        seen: State<u32>,
    }

    impl Model {
        /// High from 125 ps on.
        #[must_use]
        pub fn at(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(125), true)
        }

        #[on(self.at())]
        fn peek(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            let access = MasterAccess {
                addr: Addr::new(crate::DST + 4),
                size: Size::Word,
                now: fx.instant(),
                attrs: NeutralAttrs::PRIVILEGED,
            };
            *self.seen = bus.on(()).read(access).unwrap_or(0);
        }

        #[read(SEEN.V)]
        fn seen(&self) -> u32 {
            *self.seen
        }
    }
}

/// The records of `range` as (ps, master, address, size, value).
fn log(h: &Harness, range: std::ops::Range<u32>) -> Vec<(u64, MasterPort, u32, Size, Option<u32>)> {
    let row = |a: Accessed| (a.at.as_ps(), a.master, a.addr, a.size, a.value);
    h.accesses(range).into_iter().map(row).collect()
}

#[test]
fn an_access_between_placements_or_past_a_memory_is_unmapped() {
    let mut h = Harness::default()
        .at(SRAM, Memory::new(8))
        .at(SRAM + 12, Memory::new(4))
        .build()
        .expect("the harness builds");
    assert_eq!(h.access(Request::write(SRAM + 4, 7)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(SRAM + 8)),
        Reply::err(BusError::Unmapped),
        "the gap"
    );
    assert_eq!(h.access(Request::write(SRAM + 12, 9)), Reply::ok(0));
    assert_eq!(h.access(Request::read(SRAM + 12)), Reply::ok(9));
    assert_eq!(
        h.access(Request::read(SRAM + 16)),
        Reply::err(BusError::Unmapped),
        "past the last"
    );
    assert_eq!(
        h.access(Request::read(SRAM + 6).with_size(Size::Half, Size::Half.lanes_at(SRAM + 6))),
        Reply::ok(0),
        "the last half-word of the first"
    );
    let unmapped = log(&h, SRAM + 8..SRAM + 12);
    assert_eq!(unmapped, [], "no memory served the gap");
}

#[test]
fn every_access_a_memory_serves_is_recorded_with_its_instant_master_size_and_value() {
    let mut h = Harness::default()
        .at(SRAM, Memory::new(0x10))
        .at(SRAM + 0x10, Memory::new(0x10))
        .build()
        .expect("the harness builds");
    let (core, dma) = (h.port(TestPort::P0), h.port(TestPort::P3));
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.access(Request::write(SRAM + 0x14, 0x1234_5678)),
        Reply::ok(0)
    );
    h.advance(SimDuration::from_ps(10));
    let half = Request::write(SRAM + 2, 0xFFFF_ABCD).with_size(Size::Half, 0xFFFF_0000);
    assert_eq!(h.on(TestPort::P3).access(half), Reply::ok(0));
    let byte = Request::read(SRAM + 0x15).with_size(Size::Byte, 0x0000_FF00);
    assert_eq!(h.on(TestPort::P3).access(byte), Reply::ok(0x56));
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.access(Request::read(SRAM)), Reply::ok(0xABCD_0000));
    let all = [
        (10, core, SRAM + 0x14, Size::Word, Some(0x1234_5678)),
        (20, dma, SRAM + 2, Size::Half, Some(0xABCD)),
        (20, dma, SRAM + 0x15, Size::Byte, None),
        (30, core, SRAM, Size::Word, None),
    ];
    assert_eq!(
        log(&h, SRAM..SRAM + 0x20),
        all,
        "in the order served, across memories"
    );
    assert_eq!(
        log(&h, SRAM..SRAM + 0x10),
        [all[1], all[3]],
        "the first memory's"
    );
    assert_eq!(log(&h, SRAM + 0x15..SRAM + 0x16), [all[2]], "by address");
}

#[test]
fn a_restore_keeps_the_records_and_restores_the_bytes() {
    let mut h = Harness::default()
        .at(SRAM, Memory::new(4))
        .build()
        .expect("the harness builds");
    h.access(Request::write(SRAM, 1));
    let snapshot = h.snapshot().expect("a snapshot");
    h.access(Request::write(SRAM, 2));
    h.restore(&snapshot).expect("the restore");
    assert_eq!(
        h.access(Request::read(SRAM)),
        Reply::ok(1),
        "the bytes of the snapshot"
    );
    let values: Vec<_> = h.accesses(SRAM..SRAM + 4).iter().map(|a| a.value).collect();
    assert_eq!(
        values,
        [Some(1), Some(2), None],
        "every access since the build"
    );
}

/// A harness with the copier and a memory of the source and destination, `SRC` word `i` = `0xA0 + i`.
fn copying(builder: HarnessBuilder) -> Harness {
    let mut h = builder
        .at(COPIER, copier::Copier::default())
        .at(SRAM, Memory::new(0x200))
        .build()
        .expect("the harness builds");
    for i in 0..4 {
        h.access(Request::write(SRC + 4 * i, 0xA0 + i));
    }
    h
}

/// Starts a copy of 4 words at 100 ps, reads `DST + 8` between beats and after the last one: the log of `DST`.
fn copy_script(h: &mut Harness) -> Vec<(u64, MasterPort, u32, Size, Option<u32>)> {
    h.advance_to(Instant::from_ps(100));
    h.access(Request::write(COPIER + LEN, 4));
    assert_eq!(
        h.access(Request::read(COPIER + GRANTED)),
        Reply::ok(3),
        "both granted"
    );
    h.advance(SimDuration::from_ps(25));
    assert_eq!(
        h.access(Request::read(DST + 8)),
        Reply::ok(0),
        "the third beat is due at 130 ps"
    );
    h.advance(SimDuration::from_ps(25));
    assert_eq!(h.access(Request::read(DST + 8)), Reply::ok(0xA2));
    assert_eq!(h.access(Request::read(COPIER + COPIED)), Reply::ok(4));
    log(h, DST..DST + 0x10)
}

#[test]
fn a_deferred_writer_defers_into_a_memory_and_its_beats_are_recorded_at_their_instants() {
    let mut h = copying(Harness::default());
    let dst = copy_script(&mut h);
    let copier = dst[0].1;
    assert_ne!(copier, h.port(TestPort::P0), "the copier masters its beats");
    let beat = |i: u32| {
        (
            100 + 10 * u64::from(i + 1),
            copier,
            DST + 4 * i,
            Size::Word,
            Some(0xA0 + i),
        )
    };
    let core = |ps| (ps, h.port(TestPort::P0), DST + 8, Size::Word, None);
    assert_eq!(
        dst,
        [beat(0), beat(1), core(125), beat(2), beat(3), core(150)]
    );
    let reads: Vec<_> = log(&h, SRC..SRC + 0x10)
        .into_iter()
        .filter(|a| a.1 == copier)
        .map(|a| (a.0, a.2, a.4))
        .collect();
    let read = |i: u32| (100 + 10 * u64::from(i + 1), SRC + 4 * i, None);
    assert_eq!(
        reads,
        [read(0), read(1), read(2), read(3)],
        "each source read at its beat"
    );
}

#[test]
fn per_beat_and_batched_catch_ups_give_the_same_access_log() {
    let mut batched = copying(Harness::default());
    let mut per_beat = copying(Harness::default().per_beat());
    let (a, b) = (copy_script(&mut batched), copy_script(&mut per_beat));
    assert_eq!(a.len(), 6);
    assert_eq!(a, b);
    assert_eq!(
        batched.accesses(SRAM..SRAM + 0x200),
        per_beat.accesses(SRAM..SRAM + 0x200)
    );
}

#[test]
fn another_masters_access_to_covered_bytes_makes_the_writer_catch_up_first() {
    const PEEKER: u32 = 0x4000_1000;
    let mut h = copying(Harness::default().at(PEEKER, peeker::Peeker::default()));
    h.advance_to(Instant::from_ps(100));
    h.access(Request::write(COPIER + LEN, 4));
    h.advance(SimDuration::from_ps(50));
    assert_eq!(
        h.access(Request::read(PEEKER)),
        Reply::ok(0xA1),
        "the beat at 120 ps came first"
    );
    let peek = log(&h, DST + 4..DST + 8);
    let (copier, peeker) = (peek[0].1, peek[1].1);
    assert_eq!(
        peek,
        [
            (120, copier, DST + 4, Size::Word, Some(0xA1)),
            (125, peeker, DST + 4, Size::Word, None),
        ]
    );
}

#[test]
fn a_writer_is_granted_no_range_in_a_models_window() {
    let mut h = copying(Harness::default());
    h.access(Request::write(COPIER + FROM, COPIER));
    h.access(Request::write(COPIER + LEN, 1));
    assert_eq!(
        h.access(Request::read(COPIER + GRANTED)),
        Reply::ok(2),
        "the destination only"
    );
    h.access(Request::write(COPIER + FROM, SRAM + 0x1FC));
    h.access(Request::write(COPIER + LEN, 2));
    assert_eq!(
        h.access(Request::read(COPIER + GRANTED)),
        Reply::ok(2),
        "a source past the memory's end"
    );
}

/// The catch-up at the end of a run makes the writer's beats, which touch the memory's slot; an instant at the run's
/// end ends those touches, so the harness is at a quiet point after a run: the snapshot taken mid-copy restores to
/// the same run.
#[test]
fn a_snapshot_after_the_catch_up_at_a_run_s_end_restores_to_the_same_run() {
    let mut h = copying(Harness::default());
    h.advance_to(Instant::from_ps(100));
    h.access(Request::write(COPIER + LEN, 4));
    h.advance(SimDuration::from_ps(25));
    let copied = h.peek(COPIER + COPIED);
    assert_eq!(copied, Some(2), "the run's end caught the writer up");
    let snapshot = h.snapshot().expect("a quiet point after the catch-up");
    let run = |h: &mut Harness| {
        (0..3)
            .map(|_| {
                h.advance(SimDuration::from_ps(10));
                (
                    h.now(),
                    h.peek(COPIER + COPIED),
                    h.access(Request::read(DST + 12)),
                )
            })
            .collect::<Vec<_>>()
    };
    let straight = run(&mut h);
    assert_eq!(
        straight[2],
        (Instant::from_ps(155), Some(4), Reply::ok(0xA3))
    );
    h.restore(&snapshot).expect("the restore");
    assert_eq!(h.peek(COPIER + COPIED), copied, "back mid-copy");
    assert_eq!(run(&mut h), straight);
}
