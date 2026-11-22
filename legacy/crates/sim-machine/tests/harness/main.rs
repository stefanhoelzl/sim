//! The harness (testing.md "The harness machine"): placements, the test core's master port, its sources and
//! recorders, time, warnings, snapshots and inspection, on `#[model]` test models.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

pub mod acks;
pub mod clock_input;
pub mod counting_clock;
pub mod delivery_ahead;
mod image;
pub mod lazy_pin;
mod level_field;
pub mod lone_pin;
mod next_due;
pub mod note_ack;
pub mod pin_resolved;
pub mod pins;
pub mod reaction_warnings;
pub mod replies;
mod sampled_clock_change;
pub mod view_warnings;
pub mod wide_line;
pub mod with_middleware;

use sim_machine::{BuildError, Harness, Memory, TestPort};
use sim_periph::access::{MasterPort, NeutralAttrs, Request};
use sim_periph::model::{PortIndex, Reply};
use sim_periph::{BusError, Freq, Instant, MasterId, SimDuration, Size, Warning};

/// The registers of `Gate`: `DATA` (a write method that pushes its low byte into `tx`, warning on 0), `CTL.ON` (the
/// output `on`), `LOCK` (a write of 0xFF is refused), `SEEN` (the items `rx` took), `RATE` (`clk` in kHz), `WIDE`
/// (plain storage), `EDGES` (the reactions to `pin`), `COUNT` (a read action that counts the reads and returns the
/// count), `READS` (that count, read without an action), `LVL` (the value of `level`), and `WHO` (the master port
/// and privilege of the access that reads it; a write keeps the index of the writer's port). The window ends at
/// 0x30, one word without a register after `WHO`.
macro_rules! gate_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x30;
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
            CTL @ 0x4 reset 0x0 { ON @ 0 rw; }
            LOCK @ 0x8 reset 0x0 { V @ 0:8 rw; }
            SEEN @ 0xC reset 0x0 { N @ 0:8 ro; }
            RATE @ 0x10 reset 0x0 { KHZ @ 0:32 ro; }
            WIDE @ 0x14 reset 0x0 { V @ 0:32 rw; }
            EDGES @ 0x18 reset 0x0 { N @ 0:8 ro; }
            COUNT @ 0x1C reset 0x0 { N @ 0:8 ro; }
            READS @ 0x20 reset 0x0 { N @ 0:8 ro; }
            LVL @ 0x24 reset 0x0 { V @ 0:8 ro; }
            WHO @ 0x28 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A gate with a port of every kind: a polled value input, a polled clock input, a sampled stream input, a value
/// output, a value output that reads an input, a timeline output, and a stream output.
#[sim_regs_macro::model(regs = gate_regs)]
pub mod gate {
    use sim_periph::access::MasterPort;
    use sim_periph::model::Effects;
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{
        BusError, Clock, FieldWrite, Instant, Level, MasterId, Polled, Sampled, State, Stream,
        Warning,
    };

    /// The gate's description.
    pub struct Gate {}

    struct Model {
        pub level: Polled<u8>,
        pub clk: Polled<Clock>,
        pub rx: Sampled<Stream<u8>>,
        pub tx: Stream<u8>,
        pub pin: Sampled<Level>,
        seen: State<u8>,
        edges: State<u8>,
        reads: State<u8>,
        /// The master port of the last write of `WHO`, whose index its read method serves.
        writer: State<Option<MasterPort>>,
    }

    impl Model {
        /// `CTL.ON`.
        #[must_use]
        pub fn on(&self) -> bool {
            *self.ctl.on
        }

        /// `level` plus 1.
        #[must_use]
        pub fn next(&self) -> u8 {
            self.level.wrapping_add(1)
        }

        /// Low, then high from 5 ns on.
        #[must_use]
        pub fn wave(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(5_000), true)
        }

        /// The items `rx` took.
        #[must_use]
        fn took(&self) -> u8 {
            *self.seen
        }

        #[write(DATA.V)]
        fn data(&mut self, fx: &mut Effects, req: FieldWrite<GateData, u32>) {
            let v = req.written();
            *self.data.v = v;
            self.tx.push(v.to_le_bytes()[0]);
            if v == 0 {
                fx.warn(Warning::Model {
                    model: "Gate",
                    name: "Zero",
                });
            }
        }

        #[write(LOCK.V)]
        fn lock(&mut self, req: FieldWrite<GateLock, u8>) -> Result<(), BusError> {
            let v = req.written();
            if v == 0xFF {
                return Err(BusError::Denied);
            }
            *self.lock.v = v;
            Ok(())
        }

        #[read(SEEN.N)]
        fn seen(&self) -> u8 {
            *self.seen
        }

        #[read(RATE.KHZ)]
        fn rate(&self) -> u32 {
            let khz = self.clk.freq().map_or(0, |f| f.num() / f.den() / 1_000);
            u32::try_from(khz).unwrap_or(u32::MAX)
        }

        #[on(rx)]
        fn got(&mut self, items: &[u8]) {
            *self.seen += u8::try_from(items.len()).unwrap_or(u8::MAX);
        }

        #[read(EDGES.N)]
        fn edges(&self) -> u8 {
            *self.edges
        }

        #[on(pin)]
        fn edge(&mut self) {
            *self.edges += 1;
        }

        #[read(COUNT.N)]
        fn count(&mut self) -> u8 {
            *self.reads += 1;
            *self.reads
        }

        #[read(LVL.V)]
        fn lvl(&self) -> u8 {
            *self.level
        }

        #[read(READS.N)]
        fn reads(&self) -> u8 {
            *self.reads
        }

        /// The slot of the reader's master port in bits 8 to 15 over the stored port index of the writer's, bit 16 for
        /// an unprivileged reader, the index of the reader's port in bits 24 to 31.
        #[read(WHO)]
        fn who(&self, req: GateWhoRequest) -> u32 {
            let (master, attrs) = (req.master(), req.attrs());
            let port = u32::try_from(master.index()).unwrap_or(u32::MAX) << 24;
            let unprivileged = u32::from(!attrs.is_privileged()) << 16;
            let writer = self
                .writer
                .map_or(0, |w| u32::try_from(w.index()).unwrap_or(u32::MAX));
            port | unprivileged | MasterId::from(master).index() << 8 | writer
        }

        #[write(WHO)]
        fn set_who(&mut self, req: GateWhoWrite) {
            *self.writer = Some(req.master());
        }
    }

    mod tests {
        use sim_machine::{Harness, TestPort};
        use sim_periph::SimDuration;
        use sim_periph::access::Request;

        use super::{Gate, Model};

        /// `inspect` reads the private `Model` inside its module: the items `rx` took, which no register shows.
        #[test]
        fn inspect_reads_the_private_model_inside_its_module() {
            let gate = Gate::default();
            let rx = gate.rx();
            let mut h = Harness::of(gate).expect("the harness builds");
            h.push(&rx, 1);
            h.advance(SimDuration::from_ps(10));
            assert_eq!(h.inspect(|m: &Model| m.took()), 1);
        }

        /// `h.on(TestPort::P1)` stamps `P1` as the request's master: the write method of `WHO` reads it as
        /// `h.port(TestPort::P1)`, through the old access path's master.
        #[test]
        fn on_stamps_the_test_port() {
            let mut h = Harness::of(Gate::default()).expect("the harness builds");
            h.on(TestPort::P1).access(Request::write(crate::WHO, 0));
            assert_eq!(h.inspect(|m: &Model| *m.writer), Some(h.port(TestPort::P1)));
            assert_ne!(h.port(TestPort::P1), h.port(TestPort::P0));
        }
    }
}

/// The register of `Copier`: `ARM` (plain storage, for a window to place).
macro_rules! copier_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            ARM @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A bus master: when `go` rises, it copies the word at `SRAM` to `SRAM + 4`. Its action takes the bus as a
/// parameter until the transfer masters of phase 5 replace it.
#[sim_regs_macro::model(regs = copier_regs)]
pub mod copier {
    use sim_periph::model::Effects;
    use sim_periph::{MasterAccess, Sampled, Size, State, access::NeutralAttrs};
    use sim_types::Addr;

    /// The copier's description.
    pub struct Copier {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        pub go: Sampled<bool>,
        copies: State<u8>,
    }

    impl Model {
        #[on(go)]
        fn copy(&mut self, fx: &mut Effects, bus: &mut dyn sim_periph::Bus) {
            let at = |addr| MasterAccess {
                addr: Addr::new(addr),
                size: Size::Word,
                now: fx.instant(),
                attrs: NeutralAttrs::PRIVILEGED,
            };
            let word = bus.on(()).read(at(super::SRAM)).unwrap_or(0);
            let _ = bus.on(()).write(at(super::SRAM + 4), word);
            *self.copies += 1;
        }
    }
}

/// A model without registers.
#[sim_regs_macro::model]
pub mod supply {
    use sim_periph::Polled;

    /// The supply's description.
    pub struct Supply {}

    struct Model {
        pub trim: Polled<u8>,
    }

    impl Model {
        /// Always 3.
        #[must_use]
        pub fn out(&self) -> u8 {
            3
        }

        /// The trim it is driven with.
        #[must_use]
        pub fn spare(&self) -> u8 {
            *self.trim
        }
    }
}

use copier::Copier;
use gate::Gate;
use supply::Supply;

/// Where the tests place memory.
const SRAM: u32 = 0x2000_0000;
/// Where they place a gate next to it.
const GATE: u32 = 0x4000_0000;

const DATA: u32 = 0x0;
const CTL: u32 = 0x4;
const LOCK: u32 = 0x8;
const SEEN: u32 = 0xC;
const RATE: u32 = 0x10;
const WIDE: u32 = 0x14;
const EDGES: u32 = 0x18;
const COUNT: u32 = 0x1C;
const READS: u32 = 0x20;
const LVL: u32 = 0x24;
const WHO: u32 = 0x28;

fn of(gate: Gate) -> Harness {
    Harness::of(gate).expect("the harness builds")
}

#[test]
fn of_places_the_model_at_0_and_its_accesses_answer() {
    let mut h = of(Gate::default());
    assert_eq!(h.access(Request::write(DATA, 0x1234)), Reply::ok(0));
    assert_eq!(h.access(Request::read(DATA)), Reply::ok(0x1234));
    assert_eq!(
        h.access(Request::write(LOCK, 0xFF)),
        Reply::err(BusError::Denied),
        "a refused write"
    );
    assert_eq!(h.access(Request::read(LOCK)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(0x1000)),
        Reply::err(BusError::Unmapped),
        "nothing placed there"
    );
    let shown = format!("{h:?}");
    assert!(shown.starts_with("Harness { machine: Machine"), "{shown}");
}

#[test]
fn a_model_and_memories_are_placed_at_their_addresses() {
    let builder = Harness::default()
        .at(SRAM, Memory::new(0x1000))
        .at(GATE, Gate::default())
        .at(SRAM + 0x1000, Memory::new(0x1000));
    assert_eq!(
        format!("{builder:?}"),
        "[(536870912, \"memory\"), (1073741824, \"gate\"), (536875008, \"memory\")]"
    );
    let mut h = builder.build().expect("the harness builds");
    h.access(Request::write(SRAM + 8, 7));
    h.access(Request::write(SRAM + 0x1004, 9));
    h.access(Request::write(GATE + DATA, 5));
    let reads = [SRAM + 8, SRAM + 0x1004, GATE + DATA].map(|a| h.access(Request::read(a)));
    assert_eq!(reads, [Reply::ok(7), Reply::ok(9), Reply::ok(5)]);
}

#[test]
fn overlapping_placements_are_a_build_error() {
    let e = Harness::default()
        .at(SRAM, Memory::new(0x100))
        .at(SRAM + 0x80, Memory::new(0x100))
        .build()
        .map(|_| ())
        .expect_err("they overlap");
    let overlap = BuildError::OutputOverlap(SRAM..SRAM + 0x100, SRAM + 0x80..SRAM + 0x180);
    assert_eq!(e, overlap, "the outputs of the harness's interconnect");
    let e = Harness::default()
        .at(GATE, Gate::default())
        .at(GATE + 4, Gate::default())
        .build()
        .map(|_| ());
    assert!(
        matches!(e, Err(BuildError::OutputOverlap(a, b)) if (a.start, b.start) == (GATE, GATE + 4))
    );
}

#[test]
fn a_placed_bus_master_reaches_a_placed_memory_over_the_test_bus() {
    let copier = Copier::default();
    let go = copier.go();
    let mut h = Harness::default()
        .at(SRAM, Memory::new(0x1000))
        .at(GATE, copier)
        .build()
        .expect("the harness builds");
    h.access(Request::write(SRAM, 0xCAFE));
    h.drive(go, true);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.access(Request::read(SRAM + 4)), Reply::ok(0xCAFE));
}

/// `h.access` makes a word write and a word read, and a narrow access by `with_size`: a byte write of its low byte
/// into the lane it names, and a byte read of that lane.
#[test]
fn harness_access_reads_and_writes() {
    let mut h = of(Gate::default());
    assert_eq!(h.access(Request::write(WIDE, 0x1122_3344)), Reply::ok(0));
    assert_eq!(h.access(Request::read(WIDE)), Reply::ok(0x1122_3344));
    let byte = Request::write(WIDE + 2, 0xAB).with_size(Size::Byte, 0x00FF_0000);
    assert_eq!(h.access(byte), Reply::ok(0));
    assert_eq!(h.access(Request::read(WIDE)), Reply::ok(0x11AB_3344));
    let lane = Request::read(WIDE + 2).with_size(Size::Byte, 0x00FF_0000);
    assert_eq!(h.access(lane), Reply::ok(0xAB));
}

#[test]
fn a_byte_and_a_halfword_access_reach_the_lanes_their_size_names() {
    let mut h = of(Gate::default());
    h.access(Request::write(WIDE, 0x1122_3344));
    assert_eq!(
        h.access(Request::read(WIDE + 1).with_size(Size::Byte, Size::Byte.lanes_at(WIDE + 1))),
        Reply::ok(0x33)
    );
    assert_eq!(
        h.access(Request::read(WIDE + 2).with_size(Size::Half, Size::Half.lanes_at(WIDE + 2))),
        Reply::ok(0x1122)
    );
    h.access(Request::write(WIDE + 1, 0xAB).with_size(Size::Byte, Size::Byte.lanes_at(WIDE + 1)));
    assert_eq!(h.access(Request::read(WIDE)), Reply::ok(0x1122_AB44));
    h.access(Request::write(WIDE + 2, 0xCDEF).with_size(Size::Half, Size::Half.lanes_at(WIDE + 2)));
    assert_eq!(h.access(Request::read(WIDE)), Reply::ok(0xCDEF_AB44));
}

#[test]
fn an_access_carries_the_attributes_it_is_made_with() {
    let mut h = of(Gate::default());
    assert_eq!(
        h.access(Request::read(WHO)),
        Reply::ok(0),
        "privileged software on port P0 of the test core in slot 0"
    );
    h.on(TestPort::P3).access(Request::write(WHO, 0));
    assert_eq!(
        h.access(Request::read(WHO)),
        Reply::ok(3),
        "the writer's port"
    );
    assert_eq!(
        h.on(TestPort::P2).access(Request::read(WHO)),
        Reply::ok(0x0200_0003),
        "the reader's port P2 over the writer's"
    );
    assert_eq!(
        h.access(Request::read(WHO).with_attrs(NeutralAttrs::UNPRIVILEGED)),
        Reply::ok(0x1_0003)
    );
}

/// Inside `same_instant`, `s.access` and `s.on(port).access` return nothing; `same_instant` returns their replies
/// in issue order (`OD4-15`).
#[test]
fn same_instant_access() {
    let mut h = of(Gate::default());
    let replies = h.same_instant(|s| {
        s.on(TestPort::P1).access(Request::write(WHO, 0));
        s.on(TestPort::P2).access(Request::read(WHO));
        s.access(Request::read(WHO));
    });
    assert_eq!(
        replies,
        [Reply::ok(0), Reply::ok(0x0200_0001), Reply::ok(1)],
        "the write, then the reads of ports P2 and P0 over the writer's port P1"
    );
}

/// A register method's request gives the index of the master port that issued the access, and the attributes
/// without the master (`OD4-21`). Every port of the harness is in slot 0; the slot of another master is
/// `tests/machine/masters.rs` `the_dma_master_has_its_part_path`, on the mailbox of `tests/machine/models.rs`.
#[test]
fn a_model_request_gives_the_issuing_port() {
    let mut h = of(Gate::default());
    let user = NeutralAttrs::UNPRIVILEGED;
    h.on(TestPort::P1)
        .access(Request::write(WHO, 0).with_attrs(user));
    assert_eq!(
        h.on(TestPort::P1)
            .access(Request::read(WHO).with_attrs(user)),
        Reply::ok(0x0101_0001),
        "port 1 of the test core's slot 0, unprivileged, over the writer's port 1"
    );
}

/// `h.accesses` records the master of each access as `h.port(..)` gives it.
#[test]
fn accesses_record_the_master() {
    let mut h = Harness::default()
        .at(0x2000_0000, Memory::new(8))
        .build()
        .expect("the harness builds");
    h.on(TestPort::P3).access(Request::write(0x2000_0000, 1));
    h.access(Request::read(0x2000_0004));
    let masters: Vec<_> = (h.accesses(0x2000_0000..0x2000_0008).iter())
        .map(|a| a.master)
        .collect();
    assert_eq!(masters, [h.port(TestPort::P3), h.port(TestPort::P0)]);
    assert_ne!(h.port(TestPort::P3), h.port(TestPort::P0));
}

/// `h.part_of` of a test core's port is the test core's part path; `None` for the debugger's port, a slot the
/// harness lacks, and the placeholder of an unissued request (`OD4-22`).
#[test]
fn part_of_a_test_port_is_the_test_core() {
    let h = of(Gate::default());
    let core = h.part_of(h.port(TestPort::P0));
    assert_eq!(core, h.part_of(h.port(TestPort::P1)));
    assert_eq!(core, Some("test_core"));
    let debugger = MasterPort::from(MasterId::new(u32::MAX));
    assert_eq!(h.part_of(debugger), None, "the debugger's port");
    assert_eq!(
        h.part_of(MasterPort::from_parts(9, 0)),
        None,
        "a slot the harness lacks"
    );
    assert_eq!(
        h.part_of(Request::read(WHO).master()),
        None,
        "the placeholder"
    );
}

/// A request built by `Request::read` and issued through `h.on(TestPort::P1)` carries `P1`, not the placeholder
/// (`OD4-22`).
#[test]
fn an_issued_request_carries_its_port_not_the_placeholder() {
    let mut h = of(Gate::default());
    let req = Request::read(WHO);
    let placeholder = req.master();
    assert_eq!(
        h.on(TestPort::P1).access(req),
        Reply::ok(0x0100_0000),
        "the model read port 1 of slot 0"
    );
    assert_ne!(placeholder, h.port(TestPort::P1));
    assert_eq!(h.part_of(placeholder), None);
}

/// The test core's ports form a port group: each port's index is its position, its name the variant's.
#[test]
fn test_ports_are_a_port_index() {
    let ports = [TestPort::P0, TestPort::P1, TestPort::P2, TestPort::P3];
    assert_eq!(TestPort::COUNT, 4);
    for (i, port) in ports.into_iter().enumerate() {
        assert_eq!((port.index(), TestPort::from_index(i)), (i, Some(port)));
        assert_eq!(TestPort::key_index(port), i);
        assert_eq!(port.name(), format!("{port:?}"));
    }
    assert_eq!(TestPort::from_index(4), None);
}

#[test]
fn a_value_and_a_clock_source_drive_unconnected_inputs() {
    let gate = Gate::default();
    let (level, clk, next) = (gate.level(), gate.clk(), gate.next());
    let mut h = of(gate);
    assert_eq!(
        h.output(&next),
        1,
        "the source starts at the type's default"
    );
    h.drive(level, 4);
    assert_eq!(h.output(&next), 5);
    assert_eq!(
        h.access(Request::read(RATE)),
        Reply::ok(0),
        "a clock source starts stopped"
    );
    h.clock(&clk, Freq::hz(2_000_000).ok());
    assert_eq!(h.access(Request::read(RATE)), Reply::ok(2_000));
    h.advance(SimDuration::from_ps(1_000_000));
    h.clock(&clk, None);
    assert_eq!(h.access(Request::read(RATE)), Reply::ok(0));
}

#[test]
fn a_stream_source_pushes_items_to_a_stream_input() {
    let gate = Gate::default();
    let rx = gate.rx();
    let mut h = of(gate);
    h.push(&rx, 1);
    h.push(&rx, 2);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.access(Request::read(SEEN)), Reply::ok(2));
    h.push(&rx, 3);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.access(Request::read(SEEN)),
        Reply::ok(3),
        "only the new item"
    );
}

#[test]
fn recorders_keep_every_change_of_a_value_and_a_stream_output_with_its_instant() {
    let gate = Gate::default();
    let (on, tx) = (gate.on(), gate.tx());
    let mut h = of(gate);
    h.advance(SimDuration::from_ps(100));
    h.access(Request::write(CTL, 1));
    let rise = h.now();
    h.advance(SimDuration::from_ps(100));
    h.access(Request::write(CTL, 0));
    let fall = h.now();
    assert_eq!(h.history(&on), [(rise, true), (fall, false)]);
    assert!(!h.output(on));
    h.access(Request::write(DATA, 0x0107));
    let at = h.now();
    assert_eq!(h.history(tx), [(at, 7)]);
}

#[test]
fn advance_to_stops_at_its_instant_and_runs_every_entry_due_then() {
    let gate = Gate::default();
    let wave = gate.wave();
    let mut h = of(gate);
    let t = Instant::from_ps(5_000);
    h.advance_to(t);
    assert_eq!(h.now(), t);
    assert_eq!(h.history(wave), [(t, true)], "the change due at `t` ran");
    h.advance_to(Instant::from_ps(10));
    assert_eq!(h.now(), t, "an instant before now runs nothing");
}

#[test]
fn warnings_are_kept_in_order_with_the_frameworks() {
    let mut h = of(Gate::default());
    h.access(Request::write(DATA, 0));
    h.access(Request::write(0x2C, 0));
    let zero = Warning::Model {
        model: "Gate",
        name: "Zero",
    };
    assert_eq!(h.warnings(), [zero, Warning::Unmapped { offset: 0x2C }]);
}

#[test]
fn a_restore_reproduces_the_snapshot() {
    let mut h = of(Gate::default());
    h.access(Request::write(DATA, 5));
    h.advance(SimDuration::from_ps(50));
    let snapshot = h.snapshot().expect("a snapshot");
    h.access(Request::write(DATA, 9));
    h.advance(SimDuration::from_ps(50));
    h.restore(&snapshot).expect("the restore");
    assert_eq!(h.now(), Instant::from_ps(50));
    assert_eq!(h.access(Request::read(DATA)), Reply::ok(5));
}

/// A part's range ends at or below `0xFFFF_FFFF`, exclusive: a memory that would cover the last byte of the address
/// space is refused as a placement (`BuildError::Placement`), one past it too, and one that ends a page below the top
/// builds and answers.
#[test]
fn a_memory_at_the_top_of_the_address_space_is_refused_as_a_placement() {
    for (addr, size) in [(0xFFFF_F000, 0x1000), (0xFFFF_FFF0, 0x20)] {
        let e = Harness::default()
            .at(addr, Memory::new(size))
            .build()
            .map(|_| ());
        assert_eq!(e, Err(BuildError::Placement("memory".into())), "{addr:#x}");
    }
    let mut h = Harness::default()
        .at(0xFFFF_E000, Memory::new(0x1000))
        .build()
        .expect("a memory that ends below the top builds");
    h.access(Request::write(0xFFFF_EFFC, 7));
    assert_eq!(h.access(Request::read(0xFFFF_EFFC)), Reply::ok(7));
}

#[test]
fn a_description_without_registers_is_refused_as_a_placement() {
    let e = Harness::of(Supply::default()).map(|_| ());
    assert_eq!(e, Err(BuildError::Placement("supply".into())));
}

#[test]
fn same_instant_runs_its_accesses_then_its_deliveries_and_commits_once() {
    let gate = Gate::default();
    let (on, level, next) = (gate.on(), gate.level(), gate.next());
    let mut h = of(gate);
    h.advance(SimDuration::from_ps(100));
    let seen = h.same_instant(|s| {
        assert!(format!("{s:?}").starts_with("SameInstant"));
        s.access(Request::write(CTL, 1));
        s.access(Request::write(CTL, 0));
        s.drive(&level, 7);
        s.access(Request::read(CTL));
    });
    assert_eq!(
        seen,
        [Reply::ok(0); 3],
        "the writes and the read before the commit"
    );
    assert_eq!(
        h.history(&on),
        [],
        "raised and lowered in one instant: no change"
    );
    assert_eq!(h.output(&next), 8, "the delivery after the accesses");
    assert_eq!(h.now(), Instant::from_ps(100));
}

#[test]
fn same_instant_takes_every_source_and_read_of_the_harness() {
    let gate = Gate::default();
    let (clk, rx) = (gate.clk(), gate.rx());
    let mut h = of(gate);
    let rate = h.same_instant(|s| {
        s.clock(&clk, Freq::hz(1_000_000).ok());
        s.push(&rx, 9);
        s.access(Request::read(RATE));
    });
    assert_eq!(rate, [Reply::ok(0)], "the clock arrives after the read");
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        (h.access(Request::read(RATE)), h.access(Request::read(SEEN))),
        (Reply::ok(1_000), Reply::ok(1))
    );
}

#[test]
fn a_driven_timeline_reaches_a_sampled_input_at_its_changes() {
    use sim_periph::Level;
    use sim_periph::time::Step;
    let gate = Gate::default();
    let pin = gate.pin();
    let mut h = of(gate);
    let at = Instant::from_ps;
    let wave = Step::now(Level::Low)
        .then_at(at(1_000), Level::High)
        .then_at(at(3_000), Level::Low);
    h.drive(&pin, wave);
    h.advance(SimDuration::from_ps(500));
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(0),
        "low until its first change"
    );
    h.advance_to(at(2_000));
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(1),
        "the rise at 1 ns, sampled once"
    );
    h.advance_to(at(5_000));
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(2),
        "the fall at 3 ns"
    );
    assert_eq!(h.now(), at(5_000));
    h.drive(&pin, Level::High);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(3),
        "a value replaces the timeline"
    );
    h.drive(&pin, Step::now(Level::High).then_at(at(9_000), Level::Low));
    h.drive(&pin, Level::High);
    h.advance_to(at(10_000));
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(3),
        "the value replaced the timeline before its fall"
    );
}

#[test]
#[should_panic(expected = "a recorder of the output")]
fn a_wired_output_gets_no_recorder() {
    let (a, b) = (Gate::default(), Gate::default());
    let next = a.next();
    a.next().to(b.level());
    let h = Harness::default()
        .at(GATE, a)
        .at(GATE + 0x100, b)
        .build()
        .expect("the harness builds");
    let _ = h.history(&next);
}

/// The registers of `Asker`: `ACKED` (the acknowledges it took).
macro_rules! asker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            ACKED @ 0x0 reset 0x0 { N @ 0:8 ro; }
        } }
    };
}

/// A DMA requester: a command raises the request, an acknowledge lowers it.
#[sim_regs_macro::model(regs = asker_regs)]
pub mod asker {
    use sim_periph::model::Requester;
    use sim_periph::{Clock, Polled, Sampled, State};

    /// The asker's description.
    pub struct Asker {}

    struct Model {
        pub cmd: Sampled<u8>,
        #[sampled(clock = *self.hclk)]
        pub dma: Requester<bool>,
        pub hclk: Polled<Clock>,
        held: State<bool>,
        acked: State<u8>,
    }

    impl Model {
        /// The request.
        #[must_use]
        pub fn dma(&self) -> bool {
            *self.held
        }

        #[read(ACKED.N)]
        fn acked(&self) -> u8 {
            *self.acked
        }

        #[on(cmd)]
        fn command(&mut self) {
            *self.held = true;
        }

        #[on_noted(dma)]
        fn ack(&mut self) {
            *self.held = false;
            *self.acked += 1;
        }
    }
}

#[test]
fn a_partner_records_the_connector_s_output_and_drives_its_input() {
    let asker = asker::Asker::default();
    let (cmd, hclk, dma) = (asker.cmd(), asker.hclk(), asker.dma());
    let mut h = Harness::of(asker).expect("the harness builds");
    let partner = h.partner(&dma);
    assert!(format!("{partner:?}").starts_with("Partner"));
    h.clock(&hclk, Freq::hz(1_000_000).ok());
    h.drive(&cmd, 1);
    h.advance(SimDuration::from_ps(10));
    assert!(h.output(partner.input()), "the request is up");
    h.push(partner.output(), sim_periph::Ack { last: true });
    h.advance(SimDuration::from_ps(2_000_000));
    assert_eq!(
        h.access(Request::read(0x0)),
        Reply::ok(1),
        "the acknowledge was taken"
    );
    let levels: Vec<bool> = h
        .history(partner.input())
        .into_iter()
        .map(|(_, l)| l)
        .collect();
    assert_eq!(levels, [true, false]);
}

#[test]
fn peek_reads_through_the_read_views_and_runs_no_read_action() {
    let mut h = Harness::default()
        .at(0, Gate::default())
        .at(SRAM, Memory::new(0x1000))
        .build()
        .expect("the harness builds");
    h.access(Request::write(DATA, 5));
    assert_eq!(h.peek(DATA), Some(5), "storage");
    assert_eq!(h.peek(SEEN), Some(0), "a read view");
    assert_eq!(h.peek(COUNT), None, "a read that changes the model");
    assert_eq!(h.peek(READS), Some(0), "the read action did not run");
    assert_eq!(h.access(Request::read(COUNT)), Reply::ok(1));
    assert_eq!(h.peek(READS), Some(1));
    assert_eq!(h.peek(0x1000), None, "no register there");
    assert_eq!(h.peek(SRAM), None, "memory has no register");
}

#[test]
fn a_joined_part_without_registers_delivers_to_a_placed_one_and_has_sources_and_recorders() {
    let (supply, gate) = (Supply::default(), Gate::default());
    let (trim, spare) = (supply.trim(), supply.spare());
    supply.out().to(gate.level());
    let builder = Harness::default().at(GATE, gate).join(supply);
    assert_eq!(
        format!("{builder:?}"),
        "[(1073741824, \"gate\"), \"supply\"]"
    );
    let mut h = builder.build().expect("the harness builds");
    assert_eq!(
        h.access(Request::read(GATE + LVL)),
        Reply::ok(3),
        "the joined part's output reached the placed one"
    );
    h.advance(SimDuration::from_ps(10));
    h.drive(&trim, 9);
    assert_eq!(h.output(&spare), 9);
    assert_eq!(
        h.history(&spare),
        [(h.now(), 9)],
        "its unconnected output is recorded"
    );
}

#[test]
fn a_description_with_registers_is_refused_as_a_join() {
    let e = Harness::default()
        .join(Gate::default())
        .join(Copier::default())
        .build()
        .map(|_| ());
    assert_eq!(
        e,
        Err(BuildError::Placement("gate".into())),
        "the first refused join"
    );
}

/// A divider without registers: its clock output is its clock input divided by 2.
#[sim_regs_macro::model]
pub mod divider {
    use sim_periph::{Clock, Polled};

    /// The divider's description.
    pub struct Divider {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl Model {
        /// The input clock divided by 2.
        #[continuous]
        pub fn half(&self) -> Clock {
            self.clk.divide(2)
        }
    }
}

use divider::Divider;

#[test]
fn a_clock_recorder_sees_the_start_a_frequency_change_and_a_stop_with_their_instants() {
    let divider = Divider::default();
    let (clk, half) = (divider.clk(), divider.half());
    let mut h = Harness::default()
        .join(divider)
        .build()
        .expect("the harness builds");
    assert_eq!(
        h.output(&half),
        None,
        "a clock its net never handed is stopped"
    );
    h.advance(SimDuration::from_ps(1_000));
    h.clock(&clk, Freq::hz(2_000_000).ok());
    let start = h.now();
    assert_eq!(h.output(&half), Freq::hz(1_000_000).ok());
    h.advance(SimDuration::from_ps(1_000));
    h.clock(&clk, Freq::hz(8_000_000).ok());
    let change = h.now();
    h.advance(SimDuration::from_ps(1_000));
    h.clock(&clk, None);
    let stop = h.now();
    assert_eq!(
        h.history(&half),
        [
            (start, Freq::hz(1_000_000).ok()),
            (change, Freq::hz(4_000_000).ok()),
            (stop, None),
        ]
    );
    assert_eq!(h.output(&half), None);
}

/// A crystal without registers: a clock output of 1 MHz from the start.
#[sim_regs_macro::model]
pub mod crystal {
    use sim_periph::{Clock, State};

    /// The crystal's description.
    pub struct Crystal {}

    struct Model {
        /// Root edges per edge.
        #[default(1_000_000)]
        period: State<u32>,
    }

    impl Model {
        /// 1 MHz: one edge every 1 000 000 ps of the root clock.
        #[continuous]
        pub fn out(&self) -> Clock {
            Clock::root().divide(*self.period)
        }
    }
}

#[test]
fn a_clock_recorder_records_a_clock_that_runs_from_the_start_at_the_start() {
    let (crystal, divider) = (crystal::Crystal::default(), Divider::default());
    crystal.out().to(divider.clk());
    let half = divider.half();
    let h = Harness::default()
        .join(crystal)
        .join(divider)
        .build()
        .expect("the harness builds");
    assert_eq!(h.history(&half), [(Instant::ZERO, Freq::hz(500_000).ok())]);
    assert_eq!(h.output(&half), Freq::hz(500_000).ok());
}

/// The registers of `Backup`: `KEEP` survives a system reset (`survives(System)` in the list), `LOSE` doesn't,
/// `RST` resets the model, `CELL` reads the cell that survives.
macro_rules! backup_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            KEEP @ 0x0 reset 0x0 survives(System) { V @ 0:32 rw; }
            LOSE @ 0x4 reset 0x0 { V @ 0:32 rw; }
            RST @ 0x8 reset 0x0 { GO @ 0 rw; }
            CELL @ 0xC reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A model with one reset kind, `System`.
#[sim_regs_macro::model(regs = backup_regs)]
pub mod backup {
    use sim_periph::{FieldWrite, State};
    use sim_regs_macro::ResetKind;

    /// The one reset kind.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset.
        System,
    }

    /// The model's description.
    pub struct Backup {}

    struct Model {
        #[survives(System)]
        kept: State<u32>,
    }

    impl Model {
        #[write(RST.GO)]
        fn go(&mut self, req: FieldWrite<BackupRst, bool>) {
            if req.written() {
                self.reset(Reset::System);
            }
        }

        #[write(CELL.V)]
        fn set(&mut self, req: FieldWrite<BackupCell, u32>) {
            *self.kept = req.written();
        }

        #[read(CELL.V)]
        fn cell(&self) -> u32 {
            *self.kept
        }
    }
}

#[test]
fn a_model_with_one_reset_kind_keeps_its_survivors_over_a_reset_of_it() {
    let mut h = Harness::of(backup::Backup::default()).expect("the harness builds");
    h.access(Request::write(0x0, 7));
    h.access(Request::write(0x4, 8));
    h.access(Request::write(0xC, 9));
    h.access(Request::write(0x8, 1));
    assert_eq!(
        h.access(Request::read(0x0)),
        Reply::ok(7),
        "a list field that survives System"
    );
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(0),
        "a list field that doesn't"
    );
    assert_eq!(
        h.access(Request::read(0xC)),
        Reply::ok(9),
        "a cell that survives System"
    );
}

/// A timeline output over a counter of a polled clock input: high from the counter's fourth edge on.
#[sim_regs_macro::model]
pub mod ticker {
    use sim_periph::time::{self, TimelineExt};
    use sim_periph::{Clock, Level, Polled, Timeline};

    /// The ticker's description.
    pub struct Ticker {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl Model {
        /// The edges of `clk`.
        #[continuous]
        fn edges(&self) -> time::Counter {
            time::Counter::on(*self.clk)
        }

        /// High from the fourth edge of `clk` on.
        pub fn fourth(&self) -> impl Timeline<Value = Level> {
            self.edges().map(|n| Level::from(n >= 4))
        }
    }
}

#[test]
fn a_timeline_output_s_next_change_follows_a_change_of_the_clock_it_counts() {
    let ticker = ticker::Ticker::default();
    let (clk, fourth) = (ticker.clk(), ticker.fourth());
    let mut h = Harness::default()
        .join(ticker)
        .build()
        .expect("the harness builds");
    h.clock(&clk, Freq::hz(1_000_000).ok());
    h.advance_to(Instant::from_ps(1_500_000));
    h.clock(&clk, Freq::hz(4_000_000).ok());
    h.advance_to(Instant::from_ps(10_000_000));
    assert_eq!(
        h.history(&fourth),
        [(Instant::from_ps(2_250_000), sim_periph::Level::High)],
        "the rise at the fourth edge of the faster clock, not at the 1 MHz prediction (4 us)"
    );
}

/// The histories of a gate's `on` and `tx` and its `EDGES` register.
type Observed = (
    Vec<(Instant, bool)>,
    Vec<(Instant, u8)>,
    Reply<u32, BusError>,
);

/// What a gate observes from 500 ps on, after `CTL.ON` rose, `DATA` pushed 7 and a wave was set on `pin` before:
/// `CTL.ON` falls, `DATA` pushes 8, and the wave's rise at 1 ns and fall at 3 ns reach `pin`; with a snapshot at
/// 500 ps that the same steps run past and that is restored before they run again if `restored`. The histories of
/// `on` and `tx` and the edges `pin` took.
fn gate_from_500_ps(restored: bool) -> Observed {
    use sim_periph::Level;
    use sim_periph::time::Step;
    let gate = Gate::default();
    let (on, tx, pin) = (gate.on(), gate.tx(), gate.pin());
    let mut h = of(gate);
    let at = Instant::from_ps;
    h.access(Request::write(CTL, 1));
    h.access(Request::write(DATA, 7));
    h.drive(
        &pin,
        Step::now(Level::Low)
            .then_at(at(1_000), Level::High)
            .then_at(at(3_000), Level::Low),
    );
    h.advance_to(at(500));
    let steps = |h: &mut Harness| {
        h.access(Request::write(CTL, 0));
        h.access(Request::write(DATA, 8));
        h.advance_to(at(5_000));
    };
    if restored {
        let snapshot = h.snapshot().expect("a snapshot");
        steps(&mut h);
        h.restore(&snapshot).expect("the restore");
        assert_eq!(h.history(&on).len(), 1, "back to the rise");
    }
    steps(&mut h);
    (
        h.history(&on),
        h.history(&tx),
        h.access(Request::read(EDGES)),
    )
}

/// A restore puts the value and stream recorders back to the snapshot, and the drive's wave goes on at its next
/// change after the restored time: the run from there records what the run without the snapshot recorded.
#[test]
fn a_restore_puts_the_histories_back_and_the_drives_go_on_from_its_time() {
    let straight = gate_from_500_ps(false);
    assert_eq!(straight.0.len(), 2, "the rise and the fall of `on`");
    assert_eq!(
        straight.1.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        [7, 8]
    );
    assert_eq!(straight.2, Reply::ok(2), "the wave's rise and fall");
    assert_eq!(gate_from_500_ps(true), straight);
}

/// A restore puts a clock recorder back to the snapshot: the frequencies after it are recorded as in a run without
/// the snapshot.
#[test]
fn a_restore_puts_a_clock_history_back() {
    let run = |restored: bool| {
        let divider = Divider::default();
        let (clk, half) = (divider.clk(), divider.half());
        let mut h = Harness::default()
            .join(divider)
            .build()
            .expect("the harness builds");
        h.clock(&clk, Freq::hz(2_000_000).ok());
        h.advance(SimDuration::from_ps(1_000));
        let steps = |h: &mut Harness| {
            h.clock(&clk, Freq::hz(8_000_000).ok());
            h.advance(SimDuration::from_ps(1_000));
            h.clock(&clk, None);
        };
        if restored {
            let snapshot = h.snapshot().expect("a snapshot");
            steps(&mut h);
            h.restore(&snapshot).expect("the restore");
        }
        steps(&mut h);
        h.history(&half)
    };
    let straight = run(false);
    assert_eq!(straight.len(), 3, "the start, the change and the stop");
    assert_eq!(run(true), straight);
}

/// A snapshot of another harness is refused: of another description, or of the same parts with other recorders
/// (the test core's histories do not read back), and the harness goes on unchanged.
#[test]
fn a_snapshot_of_another_harness_is_refused() {
    use sim_machine::SnapshotError;
    let recorded = {
        let gate = Gate::default();
        let _ = gate.on();
        of(gate)
    };
    let mut h = of(Gate::default());
    h.access(Request::write(DATA, 5));
    let other = recorded.snapshot().expect("a snapshot");
    assert!(matches!(h.restore(&other), Err(SnapshotError::State(_))));
    let memory = Harness::default().at(SRAM, Memory::new(4)).build();
    let memory = memory.expect("the harness builds").snapshot();
    assert!(matches!(
        h.restore(&memory.expect("a snapshot")),
        Err(SnapshotError::Mismatch)
    ));
    assert_eq!(h.access(Request::read(DATA)), Reply::ok(5), "unchanged");
}
