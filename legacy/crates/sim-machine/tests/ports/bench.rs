//! The core bench (`sim_machine::CoreBench`, hidden): a machine around one `#[model(core)]` core.
//!
//! A probe core records what reaches it: its events with their instants, the lines it took, the steps of its reset
//! and power inputs, its timer, its run hook, and its register transfers.

/// The register list of `Probe`: `CTRL` (a read of a cell; a write of `0xDEAD` requests a system reset), `ALARM`
/// (a write arms the timer that many ps from now), and `DATA`, a plain stored word.
macro_rules! probe_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CTRL @ 0x0 reset 0x0 { V @ 0:32 rw; }
            ALARM @ 0x4 reset 0x0 { PS @ 0:32 rw; }
            DATA @ 0x8 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A core that runs no code of its own: at each event it records the instant, takes its noted lines, signals `txev`
/// for a `Ran`, and copies the word at 0x100 plus one to 0x104 over its bus.
#[sim_regs_macro::model(core, regs = probe_regs)]
pub mod probe {
    use sim_cortex_m::{CortexM, CortexMRegisters};
    use sim_ir::{TrapId, WaitKind};
    use sim_isa_thumb::{Config, Helper, ItState, Thumb, Trap, costs};
    use sim_periph::middleware::MasterPorts;
    use sim_periph::model::Effects;
    use sim_periph::model::noted::Note;
    use sim_periph::{
        Clock, Cpu, Each, FieldWrite, Halted, HelperCall, Instant, Level, Polled, PortNumber,
        Power, Reset, Sampled, Stamp, State, Step, Stream, Timeline, TimelineExt,
    };
    use sim_types::{
        AccessKind, ActiveSet, Addr, Attrs, CoreAccess, CoreBus, CoreEvent, CoreModel, Cycles,
        LayoutOf, RunMode, Size, WaitFor,
    };

    /// A line of the probe.
    pub type Line = PortNumber<0, 3>;

    /// The probe's description.
    pub struct Probe {}

    /// The probe issues on one master port.
    impl MasterPorts for Model {
        type Port = ();
    }

    /// What a step of the reset and power inputs was, as the probe records it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    pub enum Seen {
        /// The reset asserted.
        Asserted,
        /// The reset released.
        Released,
        /// The power off.
        Off,
        /// The power on.
        On,
    }

    struct Model {
        pub processor_clock: Polled<Clock>,
        #[noted]
        pub irq: Each<Line, Polled<Level>>,
        #[sampled(edges = 1)]
        pub reset: Sampled<Reset>,
        #[sampled(edges = 1)]
        pub power: Sampled<Power>,
        pub txev: Stream<()>,
        pub sysresetreq: Stream<()>,
        pub value: State<u32>,
        pub halted: State<bool>,
        pub events: State<Vec<Instant>>,
        pub lines: State<Vec<usize>>,
        pub steps: State<Vec<(Instant, Seen)>>,
        alarm_at: State<Option<Instant>>,
        pub alarms: State<u32>,
        pub runs: State<(u32, u64)>,
        pub transfers: State<u32>,
        /// The instant of the last logged step, event, or arming.
        at: Stamp,
    }

    impl Model {
        #[read(CTRL.V)]
        fn value(&self) -> u32 {
            *self.value
        }

        #[write(CTRL.V)]
        fn set_value(&mut self, req: FieldWrite<ProbeCtrl, u32>) {
            let v = req.written();
            *self.value = v;
            if v == 0xDEAD {
                self.sysresetreq.push(());
            }
        }

        #[write(ALARM.PS)]
        fn arm(&mut self, req: FieldWrite<ProbeAlarm, u32>) {
            self.at.record();
            let at = self
                .at
                .expect("recorded")
                .checked_add(sim_periph::SimDuration::from_ps(u64::from(req.written())));
            *self.alarm_at = at;
        }

        /// False until the armed instant, true from it on; false for good while unarmed.
        fn alarm_due(&self) -> impl Timeline<Value = bool> {
            match *self.alarm_at {
                Some(at) => Step::now(false).then_at(at, true).left(),
                None => Step::now(false).right(),
            }
        }

        #[on(self.alarm_due())]
        fn alarm(&mut self) {
            *self.alarm_at = None;
            *self.alarms += 1;
        }

        #[on(reset)]
        fn reset_changed(&mut self) {
            let seen = if self.reset.is_asserted() {
                Seen::Asserted
            } else {
                Seen::Released
            };
            self.at.record();
            self.steps.push((self.at.expect("recorded"), seen));
        }

        #[on(power)]
        fn power_changed(&mut self) {
            let seen = if self.power.is_on() {
                Seen::On
            } else {
                Seen::Off
            };
            self.at.record();
            self.steps.push((self.at.expect("recorded"), seen));
        }

        #[on_noted(irq)]
        fn line(&mut self, note: Note<Level>) {
            self.lines.push(note.line);
        }
    }

    /// A data access of the word at `addr`.
    const fn data(addr: u32) -> CoreAccess {
        CoreAccess {
            addr: Addr::new(addr),
            size: Size::Word,
            attrs: Attrs {
                kind: AccessKind::Data,
                ..Attrs::PRIVILEGED
            },
        }
    }

    impl CoreModel for Model {
        type Registers = CortexMRegisters;
        type Trap = Trap;
        const LAYOUT: &'static LayoutOf<CortexMRegisters> = CortexM::LAYOUT;

        fn run_mode(&self) -> RunMode {
            if *self.halted {
                RunMode::Halted
            } else {
                RunMode::Running
            }
        }
    }

    /// The instruction set of the core.
    static THUMB: Thumb = Thumb::new(&costs::CORTEX_M33);

    impl Cpu for Model {
        type Isa = Thumb;
        const WINDOW: (u32, u32) = (0xE000_0000, 0x10);

        fn instruction_set(&self) -> &Thumb {
            &THUMB
        }

        fn translation_config(&self, _: &CortexMRegisters) -> Config {
            Config::RESET
        }

        fn entry_state(&self, _: &CortexMRegisters) -> ItState {
            ItState::NONE
        }

        fn on_event(
            &mut self,
            fx: &mut Effects<'_>,
            _: &mut CortexMRegisters,
            ev: CoreEvent<Trap>,
            bus: &mut dyn CoreBus,
        ) -> Cycles {
            self.at.record();
            self.events.push(self.at.expect("recorded"));
            let notes: Vec<Note<Level>> = std::iter::from_fn(|| self.irq.pop()).collect();
            for note in notes {
                self.line(note);
            }
            if matches!(ev, CoreEvent::Ran) {
                self.txev.push(());
            }
            let copied = bus.read(data(0x100)).map_or(0xBAD, |v| v + 1);
            if bus.write(data(0x104), copied).is_err() {
                fx.warn(super::REFUSED);
            }
            Cycles::new(3)
        }

        fn helper(
            &mut self,
            _: &mut Effects<'_>,
            _: &mut CortexMRegisters,
            _: HelperCall<'_, Helper>,
            _: &mut dyn CoreBus,
        ) -> Result<u64, TrapId> {
            Ok(0)
        }

        fn debug_transfer(&mut self, _: Halted<'_, CortexMRegisters>) {
            *self.transfers += 1;
        }

        fn breakpoints(&self) -> impl Iterator<Item = u32> {
            core::iter::empty()
        }

        fn debug_restarts(&self) -> u32 {
            0
        }

        fn active_set(&self) -> ActiveSet {
            ActiveSet::default()
        }

        fn run_ended(&mut self, _: &mut Effects<'_>, cycles: u64, _: sim_periph::RunEnd) {
            self.runs.0 += 1;
            self.runs.1 += cycles;
        }

        fn pc(registers: &CortexMRegisters) -> u32 {
            registers.r[15]
        }

        fn set_pc(registers: &mut CortexMRegisters, pc: u32) {
            registers.r[15] = pc;
        }

        fn privileged(&self, _: &CortexMRegisters) -> bool {
            true
        }

        /// Its window is its private part, on no port.
        fn port_of(addr: u32) -> Option<()> {
            let (base, size) = Self::WINDOW;
            (!(base..base + size).contains(&addr)).then_some(())
        }

        fn is_exit_target(_: u32) -> bool {
            false
        }

        fn trap_resume(_: Trap, pc: u32) -> u32 {
            pc
        }

        fn wait_exit(_: WaitKind, pc: u32) -> (WaitFor, u32) {
            (WaitFor::Interrupt, pc.wrapping_add(2))
        }
    }

    /// The tests read the probe's private model, so they sit in its module.
    mod tests {
        use super::{Line, Probe, Seen};
        use sim_machine::CoreBench;
        use sim_periph::state::StateError;
        use sim_periph::time::Anchored;
        use sim_periph::{Attrs, BusError, Clock, Freq, Instant, Level, Size, Warning};
        use sim_types::{AccessKind, CoreEvent, RunMode};

        const OWN: u32 = 0xE000_0000;
        const CTRL: u32 = OWN;
        const ALARM: u32 = OWN + 4;
        const DATA: u32 = OWN + 8;

        const fn ps(n: u64) -> Instant {
            Instant::from_ps(n)
        }

        /// The bench of a probe.
        fn bench() -> CoreBench<Probe> {
            CoreBench::new(Probe::default()).expect("the bench builds")
        }

        fn line(n: u16) -> <Line as sim_periph::model::PortIndex>::Key {
            n.into()
        }

        #[test]
        fn a_bench_starts_at_power_on_with_its_first_instant_run() {
            let b = bench();
            assert_eq!(b.now(), Instant::ZERO);
            assert!(b.core().events.is_empty(), "no event yet");
            assert_eq!(b.machine().parts().next().map(|p| p.name), Some("cpu"));
            let core = b
                .machine()
                .core::<Probe>()
                .expect("the machine's typed view of its core");
            assert!(std::ptr::eq(core, b.instance()), "the bench's core");
        }

        #[test]
        fn an_event_reaches_on_event_at_the_benchs_instant_with_the_bench_memory_as_its_bus() {
            let mut b = bench();
            b.memory().preload(0x100, &[41]);
            b.advance_to(ps(5_000));
            assert_eq!(b.event(CoreEvent::Ran), RunMode::Running);
            assert_eq!(*b.core().events, [ps(5_000)], "the bench's instant");
            assert_eq!(b.memory().word(0x104), 42, "the core's store over its bus");
            assert_eq!(
                b.memory().log(),
                [
                    (AccessKind::Data, 0x100, None, true),
                    (AccessKind::Data, 0x104, Some(42), true)
                ]
            );
            assert_eq!(
                b.event_cycles(CoreEvent::Pending),
                3,
                "the cycles it reports"
            );
        }

        #[test]
        fn a_fault_range_answers_a_bus_error_and_the_log_records_the_access() {
            let mut b = bench();
            b.memory().fault(0x104..0x108);
            b.event(CoreEvent::Pending);
            assert_eq!(b.warnings(), [super::super::REFUSED], "the store faulted");
            assert_eq!(
                b.memory().log()[1],
                (AccessKind::Data, 0x104, Some(1), true)
            );
            b.memory().clear_log();
            assert_eq!(
                b.read(0x104),
                Err(BusError::Unmapped),
                "the guest's access too"
            );
            assert_eq!(b.memory().log(), [(AccessKind::Data, 0x104, None, true)]);
        }

        #[test]
        fn the_guest_reaches_the_bench_memory_on_its_lanes_below_and_above_the_cores_window() {
            let mut b = bench();
            b.memory().preload(0x2000_0000, &[0x1122_3344]);
            assert_eq!(b.write_sized(0x2000_0001, Size::Byte, 0xAB), Ok(()));
            assert_eq!(b.memory().word(0x2000_0000), 0x1122_AB44);
            assert_eq!(
                b.access(0x2000_0002, Size::Half, None, Attrs::PRIVILEGED),
                Ok(0x1122)
            );
            assert_eq!(b.write(0xF000_0000, 7), Ok(()), "above the window");
            assert_eq!(b.read(0xF000_0000), Ok(7));
        }

        #[test]
        fn a_write_through_with_core_reaches_a_tracked_cell() {
            let mut b = bench();
            assert_eq!(b.read(CTRL), Ok(0));
            b.with_core(|core, fx, regs| {
                *core.value = 7;
                regs.r[0] = 9;
                fx.warn(Warning::Model {
                    model: "Probe",
                    name: "Lent",
                });
            });
            assert_eq!(
                b.read(CTRL),
                Ok(7),
                "the read of the cell is no longer green"
            );
            assert_eq!(b.regs().r[0], 9);
            assert_eq!(
                b.warnings(),
                [Warning::Model {
                    model: "Probe",
                    name: "Lent"
                }]
            );
        }

        #[test]
        fn a_driven_line_is_noted_and_the_core_sees_it_at_its_next_event() {
            let mut b = bench();
            let irq = b.description().irq(line(1));
            b.drive(&irq, Level::High);
            assert!(b.core().lines.is_empty(), "noted, not taken");
            b.event(CoreEvent::Pending);
            assert_eq!(*b.core().lines, [1]);
        }

        #[test]
        fn a_debug_write_runs_the_transfer_of_a_halted_core_and_books_both() {
            let mut b = bench();
            let before = b.booked();
            assert_eq!(b.debug_write(DATA, 1), Ok(()));
            assert_eq!(
                (*b.core().transfers, b.booked() - before),
                (0, 1),
                "not halted: the write only"
            );
            assert!(!b.transfer_lent(), "not halted: no transfer");
            b.with_core(|core, _, _| *core.halted = true);
            let before = b.booked();
            assert_eq!(b.debug_write(DATA, 2), Ok(()));
            assert_eq!(
                (*b.core().transfers, b.booked() - before),
                (1, 2),
                "the write and the transfer"
            );
            assert_eq!(b.debug_read(DATA), Ok(2));
            assert!(b.transfer_lent(), "halted: the transfer ran");
            assert_eq!(*b.core().transfers, 3);
        }

        #[test]
        fn a_pure_read_books_nothing() {
            let mut b = bench();
            b.read(DATA).expect("a read");
            let before = b.booked();
            b.read(DATA).expect("a read");
            assert_eq!(b.booked(), before);
        }

        #[test]
        fn a_system_reset_and_a_power_cycle_reach_the_reactions_one_instant_per_step() {
            let mut b = bench();
            let (reset, power) = (b.description().reset(), b.description().power());
            b.system_reset(&reset);
            assert_eq!(
                *b.core().steps,
                [(ps(1), Seen::Asserted), (ps(2), Seen::Released)]
            );
            assert_eq!(b.now(), ps(2));
            b.power_cycle(&reset, &power);
            assert_eq!(
                b.core().steps[2..],
                [
                    (ps(3), Seen::Asserted),
                    (ps(4), Seen::Off),
                    (ps(5), Seen::On),
                    (ps(6), Seen::Released)
                ]
            );
        }

        #[test]
        fn advance_to_runs_a_timer_of_the_core_and_never_the_core() {
            let mut b = bench();
            b.write(ALARM, 1_000).expect("armed");
            assert_eq!(b.next_event(), Some(ps(1_000)));
            b.advance_to(ps(2_000));
            assert_eq!((*b.core().alarms, b.now()), (1, ps(2_000)));
            assert!(b.core().events.is_empty(), "no on_event");
            assert_eq!(b.next_event(), None);
        }

        #[test]
        fn jump_to_fires_nothing() {
            let mut b = bench();
            b.write(ALARM, 1_000).expect("armed");
            b.jump_to(ps(5_000));
            assert_eq!((*b.core().alarms, b.now()), (0, ps(5_000)));
            assert_eq!(b.next_event(), Some(ps(1_000)), "still due");
            b.advance_to(ps(5_000));
            assert_eq!(*b.core().alarms, 1);
        }

        #[test]
        fn a_driven_clock_reaches_the_cores_clock_input() {
            let mut b = bench();
            let clock = b.description().processor_clock();
            b.drive_clock(&clock, Freq::hz(1_000_000).ok());
            assert_eq!(b.core().processor_clock.freq(), Freq::hz(1_000_000).ok());
            b.drive_clock(&clock, None);
            assert_eq!(b.core().processor_clock.freq(), None, "stopped");
        }

        #[test]
        fn the_run_hook_reaches_the_core() {
            let mut b = bench();
            b.run_ended(7, sim_periph::RunEnd::Stopped);
            assert_eq!(*b.core().runs, (1, 7));
        }

        #[test]
        fn the_register_image_and_a_peek_show_a_stored_word() {
            let mut b = bench();
            b.write(DATA, 0x55).expect("a write");
            assert_eq!(b.image_word(DATA), Some(0x55));
            assert_eq!(b.image_word(0x2000_0000), None, "no image there");
            assert_eq!(b.peek(DATA), Some(0x55));
        }

        #[test]
        fn the_streams_of_the_core_are_recorded_with_their_instants() {
            let cpu = Probe::default();
            let (txev, sysresetreq) = (cpu.txev(), cpu.sysresetreq());
            let mut b = CoreBench::new(cpu).expect("the bench builds");
            b.advance_to(ps(10));
            b.event(CoreEvent::Ran);
            b.write(CTRL, 0xDEAD).expect("a write");
            assert_eq!(b.history(&txev), [(ps(10), ())]);
            assert_eq!(b.history(&sysresetreq), [(ps(10), ())]);
        }

        #[test]
        fn a_restore_of_the_bench_puts_back_the_core_and_its_recorders() {
            let cpu = Probe::default();
            let txev = cpu.txev();
            let mut b = CoreBench::new(cpu).expect("the bench builds");
            b.write(DATA, 1).expect("a write");
            let snapshot = b.snapshot().expect("a snapshot");
            b.write(DATA, 2).expect("a write");
            b.event(CoreEvent::Ran);
            b.restore(&snapshot).expect("it reads back");
            assert_eq!((b.read(DATA), b.history(&txev).len()), (Ok(1), 0));
            b.event(CoreEvent::Ran);
            assert_eq!(b.history(&txev).len(), 1, "recorded after the restore");
        }

        /// The core's registered image, as the machine's inspection seam shows it.
        fn image(b: &CoreBench<Probe>) -> std::sync::Arc<[sim_types::image::ImagePage]> {
            let images = b.machine().registered_images();
            let (_, cpu) = images
                .iter()
                .find(|(name, _)| *name == "cpu")
                .expect("the core");
            std::sync::Arc::clone(&cpu[0])
        }

        /// The in-place restore of the core keeps its image (the same pages, `Arc::ptr_eq`, as the machine's
        /// inspection seam shows them) and leaves every image word as it was; the restored core writes it.
        #[test]
        fn a_core_snapshot_reads_back_and_restores_in_place_into_the_same_image() {
            let mut b = bench();
            b.write(DATA, 0x11).expect("a write");
            b.with_core(|_, _, regs| regs.r[1] = 4);
            let snapshot = b.core_snapshot().expect("it reads back");
            assert_eq!(
                &snapshot.registers,
                b.regs(),
                "the registers beside the core"
            );
            let json = serde_json::to_string(b.instance()).expect("serde");
            assert!(json.starts_with(r#"{"core":["#), "{json}");
            b.write(DATA, 0x22).expect("a write");
            let words = |b: &CoreBench<Probe>| [CTRL, ALARM, DATA].map(|a| b.image_word(a));
            let restored = b.core_snapshot().expect("it reads back");
            let (before, pages) = (words(&b), image(&b));
            b.restore_core(&restored).expect("it restores");
            assert!(std::sync::Arc::ptr_eq(&pages, &image(&b)), "the same image");
            assert_eq!(words(&b), before, "the same words");
            b.restore_core(&snapshot).expect("it restores");
            assert_eq!((b.read(DATA), b.regs().r[1]), (Ok(0x11), 4));
            assert_eq!(
                b.image_word(DATA),
                Some(0x11),
                "the restored word in the image"
            );
            b.write(DATA, 0x33).expect("a write");
            assert_eq!(
                b.image_word(DATA),
                Some(0x33),
                "the restored core writes it"
            );
        }

        #[test]
        fn a_restored_core_schedules_its_timer_again() {
            let mut b = bench();
            b.write(ALARM, 1_000).expect("armed");
            let snapshot = b.core_snapshot().expect("it reads back");
            b.write(ALARM, 5_000).expect("armed again");
            assert_eq!(b.next_event(), Some(ps(5_000)));
            b.restore_core(&snapshot).expect("it restores");
            assert_eq!(b.next_event(), Some(ps(1_000)), "the snapshot's timer");
            b.advance_to(ps(5_000));
            assert_eq!(*b.core().alarms, 1, "it fires once");
        }

        /// A core part that doesn't read back is refused before anything changes: the core keeps its state. The
        /// three bytes end inside the first field of the probe's state, its processor clock.
        #[test]
        fn a_core_snapshot_that_does_not_read_back_restores_nothing() {
            let mut b = bench();
            b.write(DATA, 0x11).expect("a write");
            let mut bad = b.core_snapshot().expect("it reads back");
            bad.core = vec![0xFF; 3];
            assert_eq!(
                b.restore_core(&bad),
                Err(StateError {
                    what: std::any::type_name::<Anchored<Clock>>(),
                    reason: "Hit the end of buffer, expected more data".to_owned(),
                }),
                "refused"
            );
            assert_eq!(b.read(DATA), Ok(0x11), "the core's state stays");
        }

        #[test]
        fn a_bench_shows_its_machine() {
            let b = bench();
            assert!(format!("{b:?}").starts_with("CoreBench { machine: "));
        }
    }
}

use sim_periph::Warning;

/// The probe's warning for a write its bus refused.
const REFUSED: Warning = Warning::Model {
    model: "Probe",
    name: "Refused",
};
