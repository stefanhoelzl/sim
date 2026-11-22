//! A lazy pin in a harness.
//!
//! A lone pin whose input half is polled and that has no tap doesn't consume its drive (machine-description.md
//! "Pin nets"); a register read of its part resolves it, walking its drive from the last resolution on. A floating
//! lazy pin reads the level of its last resolution; a sampled lone pin stays eager.

use sim_machine::{Harness, Snapshot};
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{BusError, SimDuration};

use crate::lone_pin::pinned::Pinned;

/// `OUT` of `Pinned`: what `io` drives (0 released, 1 strong low, 2 strong high, 3 weak high, 4 weak low).
const OUT: u32 = 0x0;
/// `RES` of `Pinned`: the code of `io`'s resolution.
const RES: u32 = 0x4;
/// `SOUT` of `Pinned`: what `sense`, a sampled pin, drives.
const SOUT: u32 = 0xC;
/// `EDGES` of `Pinned`: the changes of `sense` its reaction saw.
const EDGES: u32 = 0x14;

/// The code of a clean resolution and of a floating one; 0x10 where the level read is high.
const CLEAN: u32 = 0;
const FLOATING: u32 = 3;
const HIGH: u32 = 0x10;

/// One step of the harness.
const STEP: SimDuration = SimDuration::from_ps(10_000);

/// Writes `value` to `offset` and lets a step pass, with no read.
fn set(h: &mut Harness, offset: u32, value: u32) {
    assert_eq!(
        h.access(Request::write(offset, value)),
        Reply::ok(0),
        "write {offset:#x}"
    );
    h.advance(STEP);
}

#[test]
fn a_read_after_unobserved_drive_changes_sees_the_last_drive() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    for out in [2, 1, 4, 3, 1, 2] {
        set(&mut h, OUT, out);
    }
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN | HIGH),
        "strong high, the last drive"
    );
    set(&mut h, OUT, 4);
    assert_eq!(h.access(Request::read(RES)), Reply::ok(CLEAN), "weak low");
}

#[test]
fn a_floating_lazy_pin_reads_the_level_of_its_last_resolution() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    set(&mut h, OUT, 1);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN),
        "resolved: strong low"
    );
    set(&mut h, OUT, 2);
    set(&mut h, OUT, 0);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(FLOATING),
        "the strong high was never resolved: the last resolution's level, low"
    );
    set(&mut h, OUT, 2);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN | HIGH),
        "resolved: strong high"
    );
    set(&mut h, OUT, 0);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(FLOATING | HIGH),
        "released after it"
    );
}

/// `RST` of `Pinned`: a write of 1 resets the model.
const RST: u32 = 0x18;

#[test]
fn a_model_reset_resolves_a_lazy_pin_before_it_releases_the_drive() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    set(&mut h, OUT, 2);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN | HIGH),
        "resolved before the reset"
    );
    set(&mut h, RST, 1);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(FLOATING | HIGH),
        "the reset's resolution changed nothing"
    );
    set(&mut h, OUT, 4);
    set(&mut h, RST, 1);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(FLOATING),
        "the weak low the reset resolved"
    );
}

#[test]
fn a_sampled_lone_pin_reacts_to_each_change_without_a_read() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    h.advance(STEP);
    for sout in [1, 2, 1, 2] {
        set(&mut h, SOUT, sout);
    }
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(4),
        "eager: one reaction per change"
    );
}

/// The resolutions of `io` read after a run of drive changes, with a snapshot taken after the first `split` of them
/// if `snapshot`.
fn run(snapshot: bool, split: usize) -> Vec<Reply<u32, BusError>> {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    let drives = [2, 1, 0, 3, 0, 4];
    let mut reads = Vec::new();
    for (i, out) in drives.into_iter().enumerate() {
        if snapshot && i == split {
            let _ = h.snapshot().expect("a snapshot");
        }
        set(&mut h, OUT, out);
        if i % 2 == 1 {
            reads.push(h.access(Request::read(RES)));
        }
    }
    reads.push(h.access(Request::read(RES)));
    reads
}

#[test]
fn a_snapshot_of_a_stale_lazy_pin_changes_nothing_of_the_run() {
    for split in 1..6 {
        assert_eq!(
            run(true, split),
            run(false, split),
            "snapshot before change {split}"
        );
    }
}

/// The delay from a write of `OUT` of [`Delayed`] to the drive it says.
const DELAY_PS: u64 = 5_000;
const DELAY: SimDuration = SimDuration::from_ps(DELAY_PS);

/// The registers of `Delayed`: `OUT` (what `io` drives [`DELAY`] after the write, the codes of `Pinned`'s) and `RES`
/// (the code of `io`'s resolution).
macro_rules! delayed_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            OUT @ 0x0 reset 0x0 { V @ 0:8 rw; }
            RES @ 0x4 reset 0x0 { V @ 0:8 ro; }
        } }
    };
}

/// A part with a polled pin `io` whose drive follows a write of `OUT` [`DELAY`] later: a timeline with one step, as a
/// GPIO port's drive is.
#[sim_regs_macro::model(regs = delayed_regs)]
pub mod delayed {
    use sim_periph::time::{Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{Drive, FieldWrite, Instant, Level, Pin, Polled, State};

    use super::DELAY;
    use crate::lone_pin::{code, drive};

    /// The part's description.
    pub struct Delayed {}

    struct Model {
        pub io: Pin<Polled<Level>>,
        /// The code driven before the last write of `OUT`, and the instant the written one takes over.
        step: State<(u8, Option<Instant>)>,
        /// The instant of the last write of `OUT`.
        at: Stamp,
    }

    impl Model {
        /// The code driven before the last write until [`DELAY`] after it, then the written one.
        #[must_use]
        pub fn io(&self) -> impl Timeline<Value = Drive> {
            let (from, at) = *self.step;
            let to = drive(*self.out.v);
            match at {
                Some(at) => Step::now(drive(from)).then_at(at, to).left(),
                None => Step::now(to).right(),
            }
        }

        #[write(OUT.V)]
        fn set_out(&mut self, req: FieldWrite<DelayedOut, u8>) {
            self.at.record();
            let now = self.at.expect("recorded");
            let driven = match *self.step {
                (from, Some(at)) if now < at => from,
                _ => *self.out.v,
            };
            *self.step = (driven, Some(now + DELAY));
            *self.out.v = req.written();
        }

        #[read(RES.V)]
        fn res(&self) -> u8 {
            code(self.io.resolved())
        }
    }
}

/// Where a run of [`resolution_after_a_restore`] stops at the snapshot instant.
#[derive(Clone, Copy, Debug)]
enum Split {
    /// It doesn't.
    None,
    /// It takes a snapshot there and goes on.
    Snapshot,
    /// It takes a snapshot there and restores it.
    Restore,
    /// It takes a snapshot there and goes on in a fresh harness that restores the snapshot's bytes.
    Fresh,
}

/// The resolution of a lazy pin that is stale at the snapshot instant: resolved strong low, then driven strong high
/// and released, both unresolved, with the release's step `pending` at the snapshot instant or passed before it;
/// read at the same instant after `split`.
fn resolution_after_a_restore(pending: bool, split: Split) -> Reply<u32, BusError> {
    use delayed::Delayed;
    let mut h = Harness::of(Delayed::default()).expect("the harness builds");
    set(&mut h, OUT, 1);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN),
        "resolved: strong low"
    );
    set(&mut h, OUT, 2);
    assert_eq!(
        h.access(Request::write(OUT, 0)),
        Reply::ok(0),
        "the release"
    );
    let to_snapshot = if pending { DELAY_PS / 2 } else { DELAY_PS * 2 };
    h.advance(SimDuration::from_ps(to_snapshot));
    match split {
        Split::None => {}
        Split::Snapshot => {
            let _ = h.snapshot().expect("a snapshot");
        }
        Split::Restore => {
            let snapshot = h.snapshot().expect("a snapshot");
            h.restore(&snapshot).expect("the restore");
        }
        Split::Fresh => {
            let bytes = h.snapshot().expect("a snapshot").to_bytes();
            h = Harness::of(Delayed::default()).expect("the harness builds");
            let snapshot = Snapshot::from_bytes(&bytes).expect("the bytes read back");
            h.restore(&snapshot).expect("the restore");
        }
    }
    h.advance(SimDuration::from_ps(DELAY_PS * 3 - to_snapshot));
    h.access(Request::read(RES))
}

#[test]
fn a_restore_of_a_stale_lazy_pin_resolves_as_the_run_without_it() {
    for pending in [false, true] {
        let unsplit = resolution_after_a_restore(pending, Split::None);
        assert_eq!(
            unsplit,
            Reply::ok(FLOATING | HIGH),
            "the walk from the last resolution sees the strong high before the release (pending {pending})"
        );
        for split in [Split::Snapshot, Split::Restore, Split::Fresh] {
            assert_eq!(
                resolution_after_a_restore(pending, split),
                unsplit,
                "{split:?}, the release's step pending at the snapshot: {pending}"
            );
        }
    }
}

/// `LVL` of `Pinned`: the level of `io`.
const LVL: u32 = 0x8;

/// What a run of [`peeked_run`] does at each of its points.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    /// Nothing.
    None,
    /// A peek of `RES` and `LVL`.
    Peek,
    /// A read of `RES` and `LVL`.
    Read,
}

/// What a run of [`peeked_run`] saw: the values of `RES` and `LVL` at each point it looked, the read of `RES` at
/// its end, its warnings, and the bytes of its snapshot there.
type Seen = (
    Vec<(Option<u32>, Option<u32>)>,
    Reply<u32, BusError>,
    usize,
    Vec<u8>,
);

/// `io` resolved strong low, then driven strong high (point 0), then released (point 1), with `looks[k]` at point
/// `k`, and `RES` read at the end: the floating case of
/// [`a_floating_lazy_pin_reads_the_level_of_its_last_resolution`].
fn peeked_run(looks: [Look; 2]) -> Seen {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    set(&mut h, OUT, 1);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN),
        "resolved: strong low"
    );
    let mut seen = Vec::new();
    for (out, look) in [2, 0].into_iter().zip(looks) {
        set(&mut h, OUT, out);
        match look {
            Look::None => {}
            Look::Peek => seen.push((h.peek(RES), h.peek(LVL))),
            Look::Read => seen.push((
                h.access(Request::read(RES)).into_result().ok(),
                h.access(Request::read(LVL)).into_result().ok(),
            )),
        }
    }
    let end = h.access(Request::read(RES));
    let snapshot = h.snapshot().expect("a snapshot").to_bytes();
    (seen, end, h.warnings().len(), snapshot)
}

#[test]
fn a_peek_of_a_lazy_pin_reads_what_a_read_at_its_instant_reads() {
    let peeked = peeked_run([Look::Peek, Look::None]).0;
    let read = peeked_run([Look::Read, Look::None]).0;
    assert_eq!(
        peeked,
        [(Some(CLEAN | HIGH), Some(1))],
        "the strong high, never resolved"
    );
    assert_eq!(peeked, read, "point 0");
    let peeked = peeked_run([Look::None, Look::Peek]).0;
    let read = peeked_run([Look::None, Look::Read]).0;
    assert_eq!(
        peeked,
        [(Some(FLOATING), Some(0))],
        "released after the strong low"
    );
    assert_eq!(peeked, read, "point 1");
}

#[test]
fn a_run_with_peeks_of_a_lazy_pin_is_the_run_without_them() {
    let (_, end, warnings, snapshot) = peeked_run([Look::None; 2]);
    assert_eq!(
        end,
        Reply::ok(FLOATING),
        "the strong high was never resolved"
    );
    let (seen, peeked_end, peeked_warnings, peeked_snapshot) = peeked_run([Look::Peek; 2]);
    assert_eq!(seen.len(), 2);
    assert_eq!(peeked_end, end, "a peek resolves nothing");
    assert_eq!(peeked_warnings, warnings);
    assert!(peeked_snapshot == snapshot, "the same state");
}
