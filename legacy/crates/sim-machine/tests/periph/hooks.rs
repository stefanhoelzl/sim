//! Read and write methods on the generated demo register list, and the window policies.
//!
//! A model on the generated demo register list (`sim-svd` golden fixture, less the two bits the macro refuses on a
//! register its read methods serve) with read and write methods next to its inputs and outputs: stream inputs, value
//! outputs, a stream output, a trigger on a stamp that masters the bus, and time-dependent views; and three small
//! models: one without methods (its storage), one with an access check, and one with a method on a register array.
//! A root-sampled input reacts 1 ps after its change (instants.md, `k = 1`).

#[expect(
    unreachable_pub,
    reason = "generated register module (`svd2regs` golden fixture): its `pub` API is private inside a test crate, \
              and these models use only its register list"
)]
#[path = "../../../sim-svd/tests/fixtures/demo_v1.rs"]
mod demo_v1;

use sim_machine::Harness;
use sim_periph::access::{NeutralAttrs, Request};
use sim_periph::model::Reply;
use sim_periph::{BusError, Instant, Size};
use sim_types::image::{ALLOW_LOAD, ALLOW_STORE};

/// Where `CMD` bit 1 copies the FIFO head.
const DMA_TARGET: u32 = 0x2000_0000;

const CTRL: u32 = 0x0;
const STATUS: u32 = 0x4;
const FLAGS: u32 = 0x8;
const DR: u32 = 0xC;
const CMD: u32 = 0x14;
const EXTRA: u32 = 0x18;

fn ns(n: u64) -> Instant {
    Instant::from_ps(n * 1_000)
}

/// The register list of `demo`: the generated demo list (`demo_v1.rs`, `demo_regs`) without the write-once bit of
/// `EXTRA` and the read-set bit of `FLAGS.ARM`, the bits the macro refuses on a register served by read methods,
/// which keeps no word for them (model.md "Register fields"). `CTRL`'s read method serves it too, so the model keeps
/// `PRESC` in a cell.
macro_rules! served_demo_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x20;
            CTRL @ 0x00 reset 0x100 {
                EN @ 0:1 rw;
                MODE @ 1:2 rw values { Off = 0, Slow = 1, Fast = 2 };
                SPEED @ 4:2 rw values { Low = 0, Mid = 1, High = 2, V4x = 3 };
                PRESC @ 8:4 rw;
                TAG @ 24:8 rw requires(tagging = Present);
            }
            STATUS @ 0x04 reset 0x1 reset(unit = One) 0x3 {
                READY @ 0:1 ro values { Busy = 0, Idle = 1 };
                ERR @ 1:1 ro + rc;
                BUSY @ 2:1 ro;
                FILL_LEVEL @ 8:8 ro;
            }
            FLAGS @ 0x08 reset 0x0 {
                OVF @ 0:1 rw + w1c;
                SET @ 1:1 rw + w1s;
                TGL @ 2:2 rw + w1t survives(System, Backup);
                ZC @ 4:1 rw + w0c;
                ARM @ 5:1 rw;
                TYPE @ 8:3 rw;
            }
            DR @ 0x0C reset 0x0 survives(System) {
                DATA @ 0:32 rw;
            }
            KEY @ 0x10 reset 0x0 {
                LOCK @ 0:8 wo + wonce;
                CFG @ 8:1 rw + wonce;
                F_2ND @ 9:1 rw + wonce;
            }
            CMD @ 0x14 reset 0x0 {
                GO @ 0:1 wo;
                ABORT @ 1:1 wo + w1c;
            }
            EXTRA @ 0x18 reset 0x5 {
                EXTRA @ 0:32 rw;
            }
        } }
    };
}

/// `CTRL.PRESC` writes are logged and warn; `CMD` bit 0 (written 1) and `DR` writes push into a FIFO whose head `DR`
/// shows and a `DR` read pops; `CMD` bit 1 starts a copy of the FIFO head to guest memory at `DMA_TARGET` (bus master:
/// a trigger at the write's instant, as a register method never masters the bus); `STATUS` is derived from the FIFO
/// (`READY` = empty, `FILL_LEVEL` = count). An asserted `rst` resets the whole model. Since the build or the last
/// reset: `CTRL` shows the ns in bits 24..32 next to its `PRESC`, `FLAGS` the elapsed 100 ns steps and the FIFO count
/// in bits 8..16, `EXTRA` a down counter with reload 9 on the `clock` input (1 GHz in the tests).
#[sim_regs_macro::model(regs = served_demo_regs, unmapped = Fault)]
pub mod demo {
    use sim_periph::model::{Effects, Stream};
    use sim_periph::time::{Anchored, Counter, Direction, Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{
        Bus, Clock, FieldWrite, Level, MasterAccess, Polled, Sampled, Size, State,
        access::NeutralAttrs,
    };
    use sim_regs_macro::{ModelWarning, ResetKind};
    use sim_types::Addr;

    /// A feature of the block.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        /// The block has it.
        Present,
        /// The block lacks it.
        Absent,
    }

    /// The instance, which decides the reset value of `STATUS`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Unit {
        /// `DEMO0`.
        Zero,
        /// `DEMO1`.
        One,
        /// `DEMO2`.
        Two,
    }

    /// The reset kinds the register list names.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset.
        System,
        /// The backup domain reset: everything.
        Backup,
    }

    /// The warnings of the demo model: a failed DMA copy, and a write of `CTRL.PRESC`.
    #[derive(Debug, ModelWarning)]
    pub enum DemoWarning {
        /// The copy's bus write failed.
        DmaFailed,
        /// `CTRL.PRESC` was written.
        Ctrl,
    }

    /// The demo's description.
    pub struct Demo {
        #[default(Feature::Present)]
        tagging: Feature,
        #[default(Unit::Zero)]
        unit: Unit,
    }

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        pub clock: Polled<Clock>,
        pub rst: Sampled<sim_periph::Reset>,
        pub go: Sampled<Stream<()>>,
        pub push_data: Sampled<Stream<u16>>,
        pub popped: Stream<u16>,
        fifo: State<Vec<u32>>,
        ctrl_log: State<Vec<(u8, u8)>>,
        /// `CTRL.PRESC`, which `CTRL`'s read method serves: its reset value from the list.
        #[default(1)]
        presc: State<u8>,
        /// The word the started copy writes.
        copy_word: State<u32>,
        copy: Stamp,
    }

    impl Model {
        /// The whole model back to its reset state while asserted.
        #[on(rst)]
        fn rst(&mut self) {
            if self.rst.is_asserted() {
                self.reset(Reset::Backup);
            }
        }

        /// Each item pushes `CTRL.PRESC`.
        #[on(go)]
        fn go(&mut self, items: &[()]) {
            for () in items {
                self.push(u32::from(*self.presc));
            }
        }

        /// Each item is pushed.
        #[on(push_data)]
        fn push_data(&mut self, items: &[u16]) {
            for &item in items {
                self.push(u32::from(item));
            }
        }

        /// Whole nanoseconds since the build or the last reset.
        #[continuous]
        fn uptime(&self) -> Counter {
            Counter::on(Clock::root().divide(1_000))
        }

        /// Whole 100 ns steps since the build or the last reset.
        #[continuous]
        fn steps(&self) -> Counter {
            Counter::on(Clock::root().divide(100_000))
        }

        /// `EXTRA`: a down counter with reload 9 on the clock input.
        #[continuous]
        fn counter(&self) -> Counter {
            Counter::on(*self.clock).wrap(9).direction(Direction::Down)
        }

        /// The copy `CMD` bit 1 started: a privileged access, through the bus until phase 5's transfer masters.
        #[on(Step::events(&self.copy))]
        fn copy(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            let at = MasterAccess {
                addr: Addr::new(super::DMA_TARGET),
                size: Size::Word,
                now: fx.instant(),
                attrs: NeutralAttrs::PRIVILEGED,
            };
            if bus.on(()).write(at, *self.copy_word).is_err() {
                fx.warn(DemoWarning::DmaFailed);
            }
        }

        /// Whether the FIFO holds an entry.
        #[must_use]
        pub fn fifo_irq(&self) -> Level {
            Level::from(!self.fifo.is_empty())
        }

        /// The FIFO's count.
        #[must_use]
        pub fn fill_level(&self) -> u32 {
            u32::try_from(self.fifo.len()).unwrap_or(u32::MAX)
        }

        #[write(CTRL.PRESC)]
        fn presc_written(&mut self, fx: &mut Effects, req: FieldWrite<DemoCtrl, u8>) {
            let presc = req.written();
            let old = *self.presc;
            self.ctrl_log.push((old, presc));
            *self.presc = presc;
            fx.warn(DemoWarning::Ctrl);
        }

        /// Bit 0 pushes `CTRL.PRESC`, bit 1 starts a copy of the FIFO head (none while the FIFO is empty).
        #[write(CMD)]
        fn cmd_written(&mut self, req: DemoCmdWrite) {
            let written = req.written().bits();
            if written & 1 != 0 {
                self.push(u32::from(*self.presc));
            }
            if let Some(head) = self.fifo.first().copied().filter(|_| written & 2 != 0) {
                *self.copy_word = head;
                self.copy.record();
            }
        }

        #[read(EXTRA)]
        fn countdown(&self) -> Anchored<Counter> {
            self.counter()
        }

        /// The head of the FIFO, which the read pops.
        #[read(DR)]
        fn dr(&mut self) -> u32 {
            let head = self.fifo.first().copied().unwrap_or(0);
            if !self.fifo.is_empty() {
                let v = self.fifo.remove(0);
                self.popped.push(u16::try_from(v).unwrap_or(u16::MAX));
            }
            head
        }

        #[write(DR)]
        fn dr_written(&mut self, req: DemoDrWrite) {
            self.push(req.written().bits());
        }

        #[read(STATUS.READY)]
        fn ready(&self) -> u32 {
            u32::from(self.fifo.is_empty())
        }

        #[read(STATUS.FILL_LEVEL)]
        fn fill(&self) -> u32 {
            self.fill_level().min(0xFF)
        }

        #[read(CTRL)]
        fn ctrl_uptime(&self) -> impl Timeline<Value = u32> {
            let presc = u32::from(*self.presc) << 8;
            self.uptime().map(move |ns| presc | ns.min(0xFF) << 24)
        }

        #[read(FLAGS)]
        fn coarse_uptime(&self) -> impl Timeline<Value = u32> {
            let count = self.fill_level().min(0xFF) << 8;
            self.steps().map(move |steps| steps.min(0xFF) | count)
        }

        fn push(&mut self, value: u32) {
            self.fifo.push(value);
        }
    }

    /// The tests, which read the private `Model` (`Harness::inspect`).
    mod inspected {
        use sim_machine::{Harness, Memory};
        use sim_periph::access::Request;
        use sim_periph::describe::{InputHandle, OutputHandle};
        use sim_periph::model::{Reply, Stream};
        use sim_periph::{Clock, Freq, Instant, Level, SimDuration, Warning};
        use sim_types::image::{ALLOW_LOAD, ALLOW_STORE};

        use super::super::{CMD, CTRL, DMA_TARGET, DR, EXTRA, FLAGS, STATUS, ns};
        use super::{Demo, DemoWarning, Model};

        /// The port handles of a demo.
        struct Ports {
            clock: InputHandle<Demo, Clock>,
            rst: InputHandle<Demo, sim_periph::Reset>,
            go: InputHandle<Demo, Stream<()>>,
            push_data: InputHandle<Demo, Stream<u16>>,
            popped: OutputHandle<Demo, Stream<u16>>,
            fifo_irq: OutputHandle<Demo, Level>,
            fill_level: OutputHandle<Demo, u32>,
        }

        /// A harness of a demo at 0, with 4 bytes of memory at `DMA_TARGET` if `memory`, and its port handles.
        fn demo(memory: bool) -> (Harness, Ports) {
            let d = Demo::default();
            let p = Ports {
                clock: d.clock(),
                rst: d.rst(),
                go: d.go(),
                push_data: d.push_data(),
                popped: d.popped(),
                fifo_irq: d.fifo_irq(),
                fill_level: d.fill_level(),
            };
            let h = Harness::default().at(0, d);
            let h = if memory {
                h.at(DMA_TARGET, Memory::new(4))
            } else {
                h
            };
            (h.build().expect("the harness builds"), p)
        }

        /// One step of time: a sampled input's change reaches the model at the sampling 1 ps after it.
        fn sampled(h: &mut Harness) {
            h.advance(SimDuration::from_ps(1));
        }

        #[test]
        fn methods_dispatch_through_the_model() {
            let (mut h, _) = demo(false);
            assert_eq!(
                h.access(Request::read(STATUS)),
                Reply::ok(0x1),
                "STATUS method: empty"
            );
            assert_eq!(h.access(Request::write(CTRL, 0x0000_0300)), Reply::ok(0));
            assert_eq!(h.inspect(|m: &Model| m.ctrl_log.to_vec()), [(1, 3)]);
            assert_eq!(h.warnings(), [Warning::from(DemoWarning::Ctrl)]);
        }

        #[test]
        fn read_methods_follow_the_fifo() {
            let (mut h, _) = demo(true);
            h.access(Request::write(CTRL, 0x0000_0300));
            h.access(Request::write(CMD, 0x1));
            h.access(Request::write(CMD, 0x2));
            assert_eq!(
                h.access(Request::read(STATUS)),
                Reply::ok(0x100),
                "recomputed after the write"
            );
            assert_eq!(h.peek(STATUS), Some(0x100));
            assert_eq!(
                h.access(Request::read(DR)),
                Reply::ok(3),
                "the head, then popped"
            );
            assert_eq!(
                h.access(Request::read(STATUS)),
                Reply::ok(0x1),
                "recomputed after the pop"
            );
            assert_eq!(h.access(Request::read(DR)), Reply::ok(0));
        }

        #[test]
        fn writes_to_viewed_registers() {
            let (mut h, _) = demo(false);
            h.access(Request::write(STATUS, 0xFFFF_FFFF));
            assert_eq!(
                h.access(Request::read(STATUS)),
                Reply::ok(0x1),
                "writes to a read-only register with a read method change nothing"
            );
            h.access(Request::write(DR, 0x42));
            assert_eq!(
                h.access(Request::read(DR)),
                Reply::ok(0x42),
                "read and write method on DR"
            );
        }

        /// The copy runs in the trigger at the write's instant; a start in a later instant runs it again
        /// (timelines.md "Triggers on timelines"), and a failed copy warns.
        #[test]
        fn a_command_starts_bus_traffic_in_a_trigger_at_the_write_time() {
            let (mut h, p) = demo(true);
            h.advance(SimDuration::from_ns(7).expect("a duration"));
            h.access(Request::write(CMD, 0x2));
            assert!(
                h.accesses(DMA_TARGET..DMA_TARGET + 4).is_empty(),
                "empty FIFO: nothing to copy"
            );
            h.push(&p.push_data, 0x77);
            sampled(&mut h);
            h.access(Request::write(CMD, 0x2));
            let at = Instant::from_ps(7_001);
            let copies = |h: &Harness| -> Vec<(Instant, Option<u32>)> {
                let accessed = h.accesses(DMA_TARGET..DMA_TARGET + 4);
                accessed.iter().map(|a| (a.at, a.value)).collect()
            };
            assert_eq!(
                copies(&h),
                [(at, Some(0x77))],
                "copied at the write's instant"
            );
            h.advance(SimDuration::from_ns(1).expect("a duration"));
            h.access(Request::write(CMD, 0x2));
            let later = Instant::from_ps(8_001);
            assert_eq!(copies(&h), [(at, Some(0x77)), (later, Some(0x77))]);
            assert_eq!(h.warnings(), [], "both copies went through");

            let (mut h, p) = demo(false);
            h.push(&p.push_data, 0x77);
            sampled(&mut h);
            h.access(Request::write(CMD, 0x2));
            assert_eq!(h.warnings(), [Warning::from(DemoWarning::DmaFailed)]);
        }

        #[test]
        fn peek_never_pops_the_fifo_a_read_does() {
            let (mut h, p) = demo(false);
            h.push(&p.push_data, 0x11);
            h.push(&p.push_data, 0x22);
            sampled(&mut h);
            assert_eq!(h.peek(DR), None, "a `&mut self` read method has no peek");
            assert_eq!(h.peek(STATUS), Some(0x200), "STATUS: two entries");
            assert_eq!(h.inspect(|m: &Model| m.fifo.to_vec()), [0x11, 0x22]);
            assert!(h.history(&p.popped).is_empty(), "no effect of a peek");
            assert_eq!(h.access(Request::read(DR)), Reply::ok(0x11));
            assert_eq!(
                h.inspect(|m: &Model| m.fifo.to_vec()),
                [0x22],
                "changed after read"
            );
            assert_eq!(h.output(&p.fill_level), 1);
            assert_eq!(h.history(&p.popped), [(Instant::from_ps(1), 0x11)]);
            assert_eq!(h.peek(STATUS), Some(0x100));
        }

        #[test]
        fn time_dependent_views_follow_the_clock() {
            let (mut h, p) = demo(false);
            assert_eq!(
                h.access(Request::read(CTRL)),
                Reply::ok(0x100),
                "stored bits, 0 ns"
            );
            h.advance(SimDuration::from_ns(250).expect("a duration"));
            assert_eq!(h.access(Request::read(CTRL)), Reply::ok(0xFA00_0100));
            assert_eq!(h.peek(CTRL), Some(0xFA00_0100), "peek at the current time");
            h.drive(&p.rst, sim_periph::Reset::Asserted);
            h.advance_to(Instant::from_ps(350_001));
            assert_eq!(
                h.access(Request::read(CTRL)),
                Reply::ok(0x6400_0100),
                "restarted by the reset, at its sampling 1 ps after the drive: 100 ns since 250.001 ns"
            );
        }

        #[test]
        fn linear_counters_count_with_the_clock() {
            let (mut h, p) = demo(false);
            h.clock(&p.clock, Freq::hz(1_000_000_000).ok());
            h.advance(SimDuration::from_ns(3).expect("a duration"));
            assert_eq!(
                h.access(Request::read(EXTRA)),
                Reply::ok(7),
                "0 -> 9 -> 8 -> 7"
            );
            assert_eq!(h.peek(EXTRA), Some(7));
            h.clock(&p.clock, None);
            h.advance(SimDuration::from_ns(5).expect("a duration"));
            assert_eq!(
                h.access(Request::read(EXTRA)),
                Reply::ok(7),
                "stopped with its clock"
            );
        }

        #[test]
        fn policies_come_from_the_attribute() {
            let (mut h, _) = demo(false);
            assert_eq!(
                h.access(Request::read(0x1C)),
                Reply::err(sim_periph::BusError::Unmapped)
            );
            assert_eq!(
                h.access(Request::read(0x1D).with_size(
                    sim_periph::Size::Byte,
                    sim_periph::Size::Byte.lanes_at(0x1D)
                )),
                Reply::err(sim_periph::BusError::Unmapped),
                "a byte inside the window, no register"
            );
            let plain = ALLOW_LOAD | ALLOW_STORE;
            assert_eq!(
                h.image_allowance(DR).map(|a| a & plain),
                Some(0),
                "a register with methods: never served from the image"
            );
        }

        #[test]
        fn typed_inputs_and_outputs_work_next_to_register_methods() {
            let (mut h, p) = demo(false);
            h.push(&p.go, ());
            h.push(&p.push_data, 0x1FF);
            sampled(&mut h);
            assert_eq!(h.output(&p.fill_level), 2);
            assert_eq!(
                h.access(Request::read(DR)),
                Reply::ok(1),
                "CTRL.PRESC reset value"
            );
            assert_eq!(h.access(Request::read(DR)), Reply::ok(0x1FF));
            let at = Instant::from_ps(1);
            assert_eq!(h.history(&p.popped), [(at, 1), (at, 0x1FF)]);
            assert_eq!(
                h.history(&p.fifo_irq),
                [(at, Level::High), (at, Level::Low)]
            );
        }

        /// The uptime counts from the build: `CTRL` shows 3 ns at 3 ns, `FLAGS` the 100 ns steps.
        #[test]
        fn the_uptime_counts_on_the_root_clock() {
            let (mut h, _) = demo(false);
            h.advance(SimDuration::from_ns(3).expect("a duration"));
            assert_eq!(
                h.access(Request::read(CTRL)).into_result().map(|v| v >> 24),
                Ok(3)
            );
            h.advance(SimDuration::from_ns(250).expect("a duration"));
            assert_eq!(
                h.access(Request::read(FLAGS))
                    .into_result()
                    .map(|v| v & 0xFF),
                Ok(2)
            );
            assert_eq!(h.now(), ns(253));
        }
    }
}

/// No methods at all: storage only, default policies, on the `DEMO1` reset values.
#[sim_regs_macro::model(regs = crate::demo_regs)]
pub mod plain {
    use sim_regs_macro::ResetKind;

    /// A feature of the block.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        /// The block has it.
        Present,
        /// The block lacks it.
        Absent,
    }

    /// The instance, which decides the reset value of `STATUS`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Unit {
        /// `DEMO0`.
        Zero,
        /// `DEMO1`.
        One,
        /// `DEMO2`.
        Two,
    }

    /// The reset kinds the register list names.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset.
        System,
        /// The backup domain reset.
        Backup,
    }

    /// The plain block's description.
    pub struct Plain {
        #[default(Feature::Absent)]
        tagging: Feature,
        #[default(Unit::One)]
        unit: Unit,
    }

    struct Model {}
}

#[test]
fn a_model_without_methods_is_its_storage() {
    let mut h = Harness::of(plain::Plain::default()).expect("the harness builds");
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(0x3),
        "DEMO1 STATUS reset"
    );
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(0x1),
        "ERR read-clear"
    );
    assert_eq!(h.access(Request::read(0x1C)), Reply::ok(0), "RazWi");
    h.access(Request::write(0xD, 0xAB).with_size(Size::Byte, Size::Byte.lanes_at(0xD)));
    assert_eq!(h.access(Request::read(0xC)), Reply::ok(0xAB00));
    let plain = ALLOW_LOAD | ALLOW_STORE;
    assert_eq!(
        h.image_allowance(0xC).map(|a| a & plain),
        Some(plain),
        "storage: served from the image"
    );
    assert_eq!(
        h.warnings(),
        [sim_periph::Warning::Unmapped { offset: 0x1C }],
        "the byte access raises none"
    );
}

/// The registers of `Locked`: two registers with a gap between them.
macro_rules! locked_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            LO @ 0x0 reset 0x0 { V @ 0:8 rw; }
            HI @ 0x8 reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

/// A model whose window is for privileged accesses only (also the offsets without a register), except `HI` writes
/// while `LO` bit 0 is set; software writes leave `HI` bit 7 alone (only the debugger writes it). Unmapped offsets
/// read as zero.
#[sim_regs_macro::model(regs = locked_regs, check = Model::check)]
pub mod locked {
    use sim_periph::regs::{AccessDir, RegId};
    use sim_periph::{Attrs, BusError};

    /// The locked block's description.
    pub struct Locked {}

    struct Model {}

    impl Model {
        /// Privileged accesses only, and `HI` writes while `LO` bit 0 is set.
        fn check(&self, reg: Option<RegId>, attrs: Attrs, dir: AccessDir) -> Result<(), BusError> {
            let open = *self.lo.v & 1 != 0;
            let hi = dir == AccessDir::Write && open && reg == Some(locked_regs::HI);
            if attrs.is_privileged() || hi {
                Ok(())
            } else {
                Err(BusError::Denied)
            }
        }

        /// Bit 7 keeps its value unless the debugger writes.
        #[write(HI)]
        fn hi_written(&mut self, req: LockedHiWrite) {
            let new = u8::try_from(req.written().bits() & 0xFF).unwrap_or(u8::MAX);
            let old = *self.hi.v;
            *self.hi.v = if req.attrs().debug {
                new
            } else {
                new & 0x7F | old & 0x80
            };
        }
    }
}

#[test]
fn a_checked_window_refuses_unprivileged_software_at_every_offset() {
    let mut h = Harness::of(locked::Locked::default()).expect("the harness builds");
    for offset in [0x0, 0x4, 0x8] {
        assert_eq!(
            h.access(Request::read(offset).with_attrs(NeutralAttrs::UNPRIVILEGED)),
            Reply::err(BusError::Denied),
            "{offset:#x}"
        );
        assert_eq!(
            h.access(Request::write(offset, 1).with_attrs(NeutralAttrs::UNPRIVILEGED)),
            Reply::err(BusError::Denied),
            "{offset:#x}"
        );
    }
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(0),
        "unmapped: RazWi for privileged software"
    );
    assert_eq!(
        h.image_allowance(0x0),
        Some(0),
        "checked: never served from the image"
    );
}

#[test]
fn checks_and_methods_decide_by_state_and_attributes() {
    let mut h = Harness::of(locked::Locked::default()).expect("the harness builds");
    h.access(Request::write(0x8, 0x1FF));
    assert_eq!(
        h.access(Request::read(0x8)),
        Reply::ok(0x7F),
        "bit 7: debugger only"
    );
    h.access(Request::write(0x8, 0x80).with_attrs(NeutralAttrs::DEBUG));
    assert_eq!(h.access(Request::read(0x8)), Reply::ok(0x80));
    h.access(Request::write(0x0, 1));
    let user = NeutralAttrs::UNPRIVILEGED;
    let opened = h.access(Request::write(0x8, 5).with_attrs(user));
    assert_eq!(opened, Reply::ok(0), "opened");
    assert_eq!(
        h.access(Request::read(0x8).with_attrs(user)),
        Reply::err(BusError::Denied)
    );
    assert_eq!(h.access(Request::read(0x8)), Reply::ok(0x85));
}

/// One register and a register array of four, for the write methods of arrays.
macro_rules! lane_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            MODE @ 0x0 reset 0x0 { V @ 0:8 rw; }
            LANE[4] @ 0x10 stride 0x8 reset 0x0 { V @ 0:16 rw; }
        } }
    };
}

/// Records the element of every `LANE` write and stores it: one write method, for `LANE` only (the element comes as
/// its index); `MODE` has no method and is storage.
#[sim_regs_macro::model(regs = lane_regs)]
pub mod lanes {
    use sim_periph::{FieldWrite, State};

    /// The lanes' description.
    pub struct Lanes {}

    struct Model {
        written: State<Vec<usize>>,
    }

    impl Model {
        /// The element comes as the index and the store goes to it.
        #[write(LANE[n].V)]
        fn lane_written(&mut self, req: FieldWrite<LanesLane, u16>, n: usize) {
            self.written.push(n);
            *self.lane[n].v = req.written();
        }
    }

    #[test]
    fn an_array_write_method_takes_the_element_as_its_index() {
        use sim_periph::Size;
        use sim_periph::access::Request;
        use sim_periph::model::Reply;

        let mut h = sim_machine::Harness::of(Lanes::default()).expect("the harness builds");
        h.access(Request::write(0x20, 0x1234));
        h.access(Request::write(0x28, 0xBEEF).with_size(Size::Half, Size::Half.lanes_at(0x28)));
        assert_eq!(h.inspect(|m: &Model| m.written.to_vec()), [2, 3]);
        let lanes: Vec<_> = (0..4)
            .map(|n| h.access(Request::read(0x10 + 8 * n)))
            .collect();
        assert_eq!(
            lanes,
            [0, 0, 0x1234, 0xBEEF].map(Reply::ok),
            "each store went to its element"
        );
        h.access(Request::write(0x0, 0x1FF));
        assert_eq!(
            h.access(Request::read(0x0)),
            Reply::ok(0xFF),
            "MODE: storage, no method"
        );
    }
}
