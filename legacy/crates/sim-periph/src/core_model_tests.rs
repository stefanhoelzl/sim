//! A `#[model(core)]` model in its core instance ([`CoreInstance::of_model`]): the lending
//! of the core with a reset it requests, the run hook, a debugger's register transfer, the snapshot, and what
//! `#[model(core)]` generates for the build.

use super::NoBus;
use crate::core_instance::{CoreInstance, CoreSnapshot, DebugTransfer};
use crate::host::Booking;
use crate::model::{Description, ModelInput, PartVisitor};
use crate::{Anchored, Clock, Cpu, Env, Instant, RunEnd, SlotId, StandInHost};
use sim_ir::{HelperId, TrapId, WaitKind};
use sim_isa::{BlockStart, InstructionSet, TranslateError, Translation};
use sim_types::{ActiveSet, CoreEvent, CoreModel, Cycles, RunMode, WaitFor};
use toy::Toy;

/// An instruction set that fetches the first halfword of a block and translates nothing.
#[derive(Debug)]
#[expect(
    unreachable_pub,
    reason = "the instruction set of the test core, named by its `Cpu` impl, in a private test module"
)]
pub struct NoIsa;

impl InstructionSet for NoIsa {
    type Trap = ();
    type Helper = ();
    type Config = ();
    type Entry = ();

    fn translate(
        &self,
        fetch: &mut dyn FnMut(u32) -> Option<u16>,
        start: BlockStart<()>,
        (): (),
        _: u32,
    ) -> Result<Translation, TranslateError> {
        let addr = start.pc;
        let _ = fetch(addr);
        Err(TranslateError::Fetch { addr })
    }

    fn trap(&self, _: TrapId) {}

    fn helper(&self, _: HelperId) {}

    fn helper_may_make_work_due(&self, _: HelperId, _: &[u64]) -> bool {
        false
    }
}

/// A core that counts its events in its register, halts at a wait, resets itself at a trap, counts its retired
/// cycles, and marks its register in a debugger's transfer. Each event raises its `busy` output and records the
/// instant that lowers it, 5 ps later (a trigger on a stamp). A counter `ticks` steps every 10 ps and wraps after 9; a
/// trigger on its reach of `cmp` and its wraps, watched once a call sets `watch`, counts in `compares` and records
/// its moment in `compared_at`: its wraps change no value, and its reach changes one only while `cmp` is in the count
/// (10, past the wrap, at creation). The latch `since_compared` is set by those moments since the clear a call records
/// in `cleared`.
#[sim_regs_macro::model(core)]
pub mod toy {
    use super::NoIsa;
    use crate::middleware::MasterPorts;
    use crate::model::Effects;
    use crate::time::{Counter, Latch, LatchSource, TimelineExt};
    use crate::{Clock, Cpu, Halted, Level, Polled, RunEnd, SimDuration, Stamp, State, Step};
    use sim_ir::{TrapId, WaitKind};
    use sim_types::{ActiveSet, CoreBus, CoreEvent, CoreModel, Cycles, LayoutOf, RunMode, WaitFor};

    /// The core's description.
    pub struct Toy {}

    struct Model {
        pub processor_clock: Polled<Clock>,
        events: State<u32>,
        retired: State<u64>,
        halted: State<bool>,
        transfers: State<u32>,
        busy: State<bool>,
        nap_at: Stamp,
        watch: State<bool>,
        #[default(10)]
        cmp: State<u32>,
        compares: State<u32>,
        compared_at: Stamp,
        /// The clear of `since_compared`, which a call records, or the end of a run while `clear_at_run`.
        cleared: Stamp,
        /// Whether the end of a run clears `since_compared`.
        clear_at_run: State<bool>,
    }

    impl Model {
        /// The cycles retired, a value output: a run hook that changes them is booked.
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub fn`, in a private test module"
        )]
        pub fn cycles(&self) -> u64 {
            *self.retired
        }

        /// High from an event until its nap.
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub fn`, in a private test module"
        )]
        pub fn busy(&self) -> Level {
            Level::from(*self.busy)
        }

        #[on(Step::events(&self.nap_at))]
        fn nap(&mut self) {
            *self.busy = false;
        }

        #[continuous]
        fn ticks(&self) -> Counter {
            Counter::on(Clock::root().divide(10)).wrap(9)
        }

        /// Set by each run of the trigger on `ticks` since the last clear a call recorded.
        #[continuous]
        fn since_compared(&self) -> Latch<impl LatchSource> {
            Latch::since(Step::events(&self.compared_at), &self.cleared)
        }

        #[on(
            self.ticks().reaches(*self.cmp).zip(self.ticks().wraps().map(|_| 0u8)),
            when = *self.watch
        )]
        fn compared(&mut self) {
            *self.compares += 1;
            self.compared_at.record();
        }
    }

    /// The events since the last reset and the debugger's transfers of `model`.
    pub(super) fn counts(model: &Model) -> (u32, u32) {
        (*model.events, *model.transfers)
    }

    /// Whether `model` is busy.
    pub(super) fn busy(model: &Model) -> bool {
        *model.busy
    }

    /// `model` watches its trigger on `ticks`, with `cmp` at `cmp` (a call's write).
    pub(super) fn watch(model: &mut Model, cmp: u32) {
        *model.watch = true;
        *model.cmp = cmp;
    }

    /// How often the trigger on `ticks` ran.
    pub(super) fn compares(model: &Model) -> u32 {
        *model.compares
    }

    /// The moment of the last run of the trigger on `ticks`.
    pub(super) fn compared_at(model: &Model) -> impl PartialEq + core::fmt::Debug + use<> {
        model.compared_at.moment()
    }

    /// `model` clears `since_compared` (a call's record).
    pub(super) fn clear(model: &mut Model) {
        model.cleared.record();
    }

    /// The end of each run of `model` clears `since_compared` (a call's write).
    pub(super) fn clear_at_run(model: &mut Model) {
        *model.clear_at_run = true;
    }

    /// Whether `since_compared` is set at `at`.
    pub(super) fn since_compared_at(model: &Model, at: crate::Instant) -> bool {
        crate::Timeline::value_at(&model.since_compared(), at)
    }

    /// `model` loads `ticks` with `value` (a call's write).
    pub(super) fn load(model: &mut Model, value: u32) {
        model.ticks_mut().load(value);
    }

    /// The count of `ticks` at `at`.
    pub(super) fn ticks_at(model: &Model, at: crate::Instant) -> u32 {
        crate::Timeline::value_at(&model.ticks(), at)
    }

    impl CoreModel for Model {
        type Registers = u32;
        type Trap = ();
        const LAYOUT: &'static LayoutOf<u32> = sim_types::state_layout!(&[], u32);

        fn run_mode(&self) -> RunMode {
            if *self.halted {
                RunMode::Halted
            } else {
                RunMode::Running
            }
        }
    }

    /// The toy issues on one master port.
    impl MasterPorts for Model {
        type Port = ();
    }

    impl Cpu for Model {
        type Isa = NoIsa;
        const WINDOW: (u32, u32) = (0xE000_0000, 0x10);

        fn instruction_set(&self) -> &NoIsa {
            &NoIsa
        }

        fn translation_config(&self, _: &u32) {}

        fn entry_state(&self, _: &u32) {}

        fn on_event(
            &mut self,
            _: &mut Effects<'_>,
            regs: &mut u32,
            ev: CoreEvent<()>,
            _: &mut dyn CoreBus,
        ) -> Cycles {
            *self.events += 1;
            *regs += 1;
            *self.busy = true;
            self.nap_at.record_after(SimDuration::from_ps(5));
            match ev {
                CoreEvent::Wait(_) => *self.halted = true,
                CoreEvent::Trap(()) => self.reset(),
                _ => {}
            }
            Cycles::new(2)
        }

        fn helper(
            &mut self,
            _: &mut Effects<'_>,
            regs: &mut u32,
            _: crate::HelperCall<'_, ()>,
            _: &mut dyn CoreBus,
        ) -> Result<u64, TrapId> {
            Ok(u64::from(*regs))
        }

        fn debug_transfer(&mut self, regs: Halted<'_, u32>) {
            *regs.registers() = 99;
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

        /// A run that retired nothing writes no cycles.
        fn run_ended(&mut self, _: &mut Effects<'_>, cycles: u64, _: RunEnd) {
            if *self.clear_at_run {
                self.cleared.record();
            }
            if cycles != 0 {
                *self.retired += cycles;
            }
        }

        fn pc(registers: &u32) -> u32 {
            *registers
        }

        fn set_pc(registers: &mut u32, pc: u32) {
            *registers = pc;
        }

        fn privileged(&self, _: &u32) -> bool {
            true
        }

        fn port_of(_: u32) -> Option<()> {
            Some(())
        }

        fn is_exit_target(_: u32) -> bool {
            false
        }

        fn trap_resume((): (), pc: u32) -> u32 {
            pc
        }

        fn wait_exit(_: WaitKind, pc: u32) -> (WaitFor, u32) {
            (WaitFor::Interrupt, pc + 2)
        }
    }
}

/// The model of the toy core.
type Model = <Toy as Description>::Model;
/// The toy core in its instance.
type ToyCore = CoreInstance<Model>;

/// The toy core in slot 0, started at 0.
fn core() -> ToyCore {
    let mut cpu = CoreInstance::of_model(SlotId::new(0).row(), Toy::default().create());
    cpu.instance_mut::<StandInHost>().start(&mut Env {
        now: Instant::ZERO,
        host: &mut StandInHost::default(),
    });
    cpu
}

/// `on_event` with `ev` at `ps` through the booking host `host`: the core's cycles.
fn event(cpu: &mut ToyCore, host: &mut Booking, (ev, ps): (CoreEvent<()>, u64)) -> Cycles {
    cpu.with_core(&mut host.env(ps), |core, fx, regs, _| {
        core.on_event(fx, regs, ev, &mut NoBus)
    })
}

#[test]
fn a_call_lends_the_core_with_its_registers_and_books_its_effects() {
    let (mut cpu, mut host) = (core(), Booking::default());
    assert_eq!(
        event(&mut cpu, &mut host, (CoreEvent::Ran, 4)),
        Cycles::new(2)
    );
    assert_eq!(*cpu.registers(), 1, "the registers beside the core");
    assert_eq!(toy::counts(cpu.model()), (1, 0));
    assert_eq!(host.touched, [(SlotId::new(0), 4)], "touched once");
    assert_eq!(host.booked.len(), 1, "booked when the call returned");
}

#[test]
fn a_warning_of_a_call_is_kept_with_the_models_warnings() {
    let (mut cpu, mut host) = (core(), Booking::default());
    cpu.with_core(&mut host.env(4), |_, fx, _, _| fx.warn(super::CALLED));
    let mut warnings = Vec::new();
    cpu.instance_mut::<StandInHost>()
        .take_warnings(&mut warnings);
    assert_eq!(warnings, [super::CALLED]);
}

#[test]
fn a_reset_the_core_requests_in_a_call_resets_its_cells() {
    let (mut cpu, mut host) = (core(), Booking::default());
    event(&mut cpu, &mut host, (CoreEvent::Ran, 1));
    event(&mut cpu, &mut host, (CoreEvent::Trap(()), 2));
    assert_eq!(toy::counts(cpu.model()), (0, 0), "the trap's reset");
    assert_eq!(*cpu.registers(), 2, "the guest registers are no cells");
    event(&mut cpu, &mut host, (CoreEvent::Pending, 3));
    assert_eq!(toy::counts(cpu.model()), (1, 0), "counting again");
}

#[test]
fn a_run_hook_is_booked_only_when_it_writes_what_the_framework_acts_on() {
    let (mut cpu, mut host) = (settled(), Booking::default());
    event(&mut cpu, &mut host, (CoreEvent::Ran, 1));
    // The event's instant ends at its quiet point before the run (its trigger scheduled).
    quiet(&mut cpu);
    let booked = host.booked.len();
    cpu.run_ended(0, RunEnd::Stopped, &mut host.env(2));
    assert_eq!(
        host.booked.len(),
        booked,
        "a run that retired nothing writes nothing"
    );
    cpu.run_ended(7, RunEnd::Stopped, &mut host.env(3));
    assert_eq!(
        host.booked.len(),
        booked + 1,
        "the output of the cycles is red"
    );
    assert_eq!(cpu.model().cycles(), 7);
    assert_eq!(host.touched.len(), 1, "a run hook doesn't touch the core");
}

/// The memo of an output nothing consumes is never evaluated, so it stays red; a run hook that writes only what such
/// an output reads books nothing.
#[test]
fn a_run_hook_that_changes_only_an_unconsumed_output_books_nothing() {
    let (mut cpu, mut host) = (settled(), Booking::default());
    cpu.instance_mut::<StandInHost>().consume(&mut |_| false);
    event(&mut cpu, &mut host, (CoreEvent::Ran, 1));
    quiet(&mut cpu);
    let booked = host.booked.len();
    cpu.run_ended(7, RunEnd::Stopped, &mut host.env(3));
    assert_eq!(host.booked.len(), booked, "nothing consumes the cycles");
    assert_eq!(cpu.model().cycles(), 7);
}

/// A run hook that writes only a cell a `#[continuous]` method reads (the end's clear of `since_compared`) is
/// booked: the method's memo turns red, though no output or trigger reads the cell and the queue's head stays.
#[test]
fn a_run_hook_that_changes_what_a_continuous_method_reads_is_booked() {
    let (mut cpu, mut host) = (settled(), Booking::default());
    cpu.instance_mut::<StandInHost>().consume(&mut |_| false);
    cpu.with_core(&mut host.env(1), |core, _, _, _| toy::clear_at_run(core));
    quiet(&mut cpu);
    let booked = host.booked.len();
    let head = cpu.instance_mut::<StandInHost>().next_timer();
    cpu.run_ended(0, RunEnd::Stopped, &mut host.env(2));
    assert_eq!(host.booked.len(), booked + 1, "the clear is booked");
    let instance = cpu.instance_mut::<StandInHost>();
    assert_eq!(instance.next_timer(), head, "the head stays");
}

#[test]
fn a_debuggers_transfer_runs_only_while_the_core_is_halted() {
    fn env(host: &mut StandInHost) -> Env<'_, StandInHost> {
        Env {
            now: Instant::from_ps(5),
            host,
        }
    }
    let (mut cpu, mut host) = (core(), StandInHost::default());
    cpu.after_debug_access(&mut env(&mut host));
    assert_eq!((toy::counts(cpu.model()), *cpu.registers()), ((0, 0), 0));
    cpu.with_core(&mut env(&mut host), |core, fx, regs, _| {
        core.on_event(fx, regs, CoreEvent::Wait(WaitFor::Event), &mut NoBus)
    });
    assert_eq!(cpu.model().run_mode(), RunMode::Halted);
    cpu.after_debug_access(&mut env(&mut host));
    assert_eq!((toy::counts(cpu.model()), *cpu.registers()), ((1, 1), 99));
    let (instance, registers) = cpu.lend::<StandInHost>();
    assert!(registers.after_debug_access(instance, &mut env(&mut host)));
    assert_eq!(toy::counts(cpu.model()).1, 2, "through the lent registers");
}

#[test]
fn the_snapshot_holds_the_instance_bytes_and_the_registers() {
    let (mut cpu, mut host) = (core(), Booking::default());
    event(&mut cpu, &mut host, (CoreEvent::Ran, 1));
    let json = serde_json::to_string(&cpu).unwrap();
    assert!(json.starts_with(r#"{"core":["#), "{json}");
    assert!(json.ends_with(r#"],"registers":1}"#), "{json}");
    let snapshot: CoreSnapshot<Model> = serde_json::from_str(&json).unwrap();
    let mut fresh = core();
    let checked = fresh.check(&snapshot).unwrap();
    let shown = format!("CheckedCore {{ core: {}, .. }}", snapshot.core.len());
    assert_eq!(format!("{checked:?}"), shown, "the size, not the registers");
    fresh.restore_state(checked, Instant::from_ps(1));
    assert_eq!(
        (toy::counts(fresh.model()), *fresh.registers()),
        ((1, 0), 1)
    );
    assert_eq!(serde_json::to_string(&fresh).unwrap(), json);
    let bad = CoreSnapshot::<Model> {
        core: vec![0xFF; 3],
        registers: 0,
    };
    assert!(fresh.check(&bad).is_err(), "bytes that don't read back");
    let saved: CoreSnapshot<Model> = serde_json::from_str(&json).unwrap();
    let back = fresh.into_snapshot();
    assert_eq!((back.core, back.registers), (saved.core, 1));
}

#[test]
fn debug_shows_the_instance_of_the_model() {
    let text = format!("{:?}", core());
    assert!(
        text.starts_with("CoreInstance { instance: InstanceOf { slot: SlotId(0), model: \""),
        "{text}"
    );
    assert!(text.contains("toy::__model::Model"), "{text}");
}

/// A model without registers or ports, no core.
#[sim_regs_macro::model]
pub mod plain {
    /// The model's description.
    pub struct Plain {}

    struct Model {}
}

/// The processor clock input a core description hands to the build, `None` for a model's description.
struct ClockPort<D>(std::marker::PhantomData<D>);

impl<D: Description> PartVisitor<D> for ClockPort<D> {
    type Out = Option<(u16, usize)>;

    fn model(self) -> Self::Out {
        None
    }

    fn core(self, processor_clock: ModelInput<D::Model, Anchored<Clock>>) -> Self::Out
    where
        D::Model: Cpu + Send,
    {
        Some((processor_clock.input, processor_clock.index))
    }
}

#[test]
fn a_core_description_hands_its_processor_clock_to_the_build() {
    assert_eq!(
        Toy::visit_part(ClockPort(std::marker::PhantomData)),
        Some((0, 0))
    );
    let plain = plain::Plain::visit_part(ClockPort(std::marker::PhantomData));
    assert_eq!(plain, None, "a model's description is no core");
}

#[test]
fn the_toy_cores_instruction_set_translates_nothing() {
    let cpu = core();
    let isa = cpu.model().instruction_set();
    let start = BlockStart { pc: 8, entry: () };
    let error = isa.translate(&mut |_| None, start, (), 4).err();
    assert_eq!(error, Some(TranslateError::Fetch { addr: 8 }));
    isa.trap(TrapId(0));
    isa.helper(HelperId(0));
    assert!(!isa.helper_may_make_work_due(HelperId(0), &[]));
}

#[test]
fn the_toy_cores_other_members_answer_as_a_core_without_code() {
    let mut cpu = core();
    let model = cpu.model();
    model.translation_config(&0);
    model.entry_state(&0);
    assert_eq!(model.breakpoints().collect::<Vec<_>>(), Vec::<u32>::new());
    assert_eq!(
        (model.debug_restarts(), model.active_set()),
        (0, ActiveSet::default())
    );
    assert!(model.privileged(&0));
    let mut regs = 0;
    Model::set_pc(&mut regs, 6);
    assert_eq!(Model::pc(&regs), 6);
    assert!(!Model::is_exit_target(6));
    assert_eq!(Model::trap_resume((), 6), 6);
    assert_eq!(Model::wait_exit(WaitKind(0), 6), (WaitFor::Interrupt, 8));
    let mut lent = Booking::default();
    let got = cpu.with_core(&mut lent.env(1), |core, fx, regs, _| {
        *regs = 3;
        core.helper(
            fx,
            regs,
            crate::HelperCall { id: (), args: &[] },
            &mut NoBus,
        )
    });
    assert_eq!(got, Ok(3));
}

/// The toy core of [`core`] with its first instant ended at its quiet point (its anchors committed, its triggers
/// scheduled), as an owner ends it.
fn settled() -> ToyCore {
    let mut cpu = core();
    quiet(&mut cpu);
    cpu
}

/// The commit of the instant of `cpu` at its quiet point, then its end.
fn quiet(cpu: &mut ToyCore) {
    let instance = cpu.instance_mut::<StandInHost>();
    instance.commit_clocks(&mut |_, _| {}, &mut StandInHost::default());
    instance.end_instant(&mut StandInHost::default());
}

#[test]
fn the_cores_effects_are_collected_when_the_call_returns() {
    let mut cpu = settled();
    assert!(!toy::busy(cpu.model()));
    let mut lent = StandInHost::default();
    let mut env = Env {
        now: Instant::ZERO,
        host: &mut lent,
    };
    let events = cpu.with_core(&mut env, |core, fx, regs, _| {
        core.on_event(fx, regs, CoreEvent::Ran, &mut NoBus);
        toy::counts(core).0
    });
    assert_eq!(events, 1, "the call's result");
    let instance = cpu.instance_mut::<StandInHost>();
    assert_eq!(
        instance.changes().len(),
        1,
        "collected when the call returned"
    );
    instance.commit(&mut StandInHost::default());
    let busy = Toy::default().busy().end();
    assert_eq!(instance.output_value(busy), Some(&crate::Level::High));
    // The trigger's next change is scheduled at the instant's quiet point (timelines.md "Triggers on timelines").
    instance.commit_clocks(&mut |_, _| {}, &mut StandInHost::default());
    assert_eq!(
        instance.next_timer().map(|(t, _)| t),
        Some(Instant::from_ps(5))
    );
    instance.end_instant(&mut StandInHost::default());
    env.now = Instant::from_ps(5);
    assert!(instance.fire_timer(&mut env).ran());
    assert!(!toy::busy(cpu.model()), "the timer the core started ran");
}

#[test]
fn lending_the_core_touches_it_and_books_its_effects() {
    let (mut cpu, mut host) = (settled(), Booking::default());
    event(&mut cpu, &mut host, (CoreEvent::Ran, 4));
    assert_eq!(host.touched, [(SlotId::new(0), 4)], "touched once");
    // The trigger's next change is scheduled at the instant's quiet point, not by the call.
    let effects = crate::HandlerEffects {
        outputs: true,
        timer: None,
    };
    assert_eq!(
        host.booked,
        [(SlotId::new(0), effects)],
        "booked when the call returned"
    );
    let instance = cpu.instance_mut::<StandInHost>();
    instance.commit_clocks(&mut |_, _| {}, &mut StandInHost::default());
    let key = crate::timer::key(
        SlotId::new(0),
        crate::timer::LineEntry::timeline(crate::timer::place(0)),
        false,
    );
    assert_eq!(instance.next_timer(), Some((Instant::from_ps(9), key)));
}

#[test]
fn exits_report_cycles_and_registers_are_reached_in_place() {
    let mut cpu = settled();
    assert_eq!(*cpu.registers(), 0, "the power-on value");
    let mut host = Booking::default();
    assert_eq!(
        event(&mut cpu, &mut host, (CoreEvent::Ran, 10)),
        Cycles::new(2)
    );
    let instance = cpu.instance_mut::<StandInHost>();
    instance.commit_clocks(&mut |_, _| {}, &mut StandInHost::default());
    assert_eq!(
        instance.next_timer().map(|(t, _)| t),
        Some(Instant::from_ps(15)),
        "collected at the lending time"
    );
    *cpu.registers_mut() += 4;
    assert_eq!((toy::counts(cpu.model()).0, *cpu.registers()), (1, 5));
}

#[test]
fn a_call_gets_the_core_its_registers_and_the_hosts_bus() {
    let mut lent = StandInHost::default();
    let mut env = Env {
        now: Instant::from_ps(7),
        host: &mut lent,
    };
    let mut cpu = core();
    cpu.with_core(&mut env, |_, _, regs, bus| {
        *regs = 9;
        let access = crate::MasterAccess {
            addr: sim_types::Addr::new(0x2000_0000),
            size: sim_types::Size::Word,
            now: Instant::from_ps(7),
            attrs: crate::access::NeutralAttrs::PRIVILEGED,
        };
        assert_eq!(bus.on(()).write(access, 0x55), Ok(()));
    });
    assert_eq!(*cpu.registers(), 9);
    assert_eq!(lent.bus.accesses().len(), 1, "the host's bus");
}

#[test]
fn debug_shows_the_lent_registers_and_the_snapshot() {
    let mut cpu = core();
    *cpu.registers_mut() = 7;
    let (_, registers) = cpu.lend::<StandInHost>();
    assert_eq!(format!("{registers:?}"), "DebugRegisters(7)");
    let snapshot = cpu.into_snapshot();
    assert!(format!("{snapshot:?}").ends_with("registers: 7 }"));
}

/// A run hook (the core's run bookkeeping) that writes nothing the framework acts on books nothing, unless the open of
/// its instant moved the head of the queue: then it books, so the owner's key follows the entry. The watched trigger
/// on the wraps of `ticks` (at 100, 200, ...) changes no value, so the open of an instant past a wrap decides it and
/// moves it to the next wrap. (No output is consumed, so no expired output memo books it.)
#[test]
fn a_run_hook_books_when_the_open_of_its_instant_moved_the_queue_head() {
    for (at, head, booked) in [(60, 100, 0), (250, 300, 1)] {
        let mut cpu = settled();
        cpu.instance_mut::<StandInHost>().consume(&mut |_| false);
        let mut host = Booking::default();
        cpu.with_core(&mut host.env(55), |core, _, _, _| toy::watch(core, 10));
        quiet(&mut cpu);
        let before = host.booked.len();
        cpu.run_ended(0, RunEnd::Stopped, &mut host.env(at));
        let instance = cpu.instance_mut::<StandInHost>();
        assert_eq!(
            instance.next_timer().map(|(t, _)| t),
            Some(Instant::from_ps(head)),
            "at {at}"
        );
        assert_eq!(
            host.booked.len() - before,
            booked,
            "at {at}: booked when the head moved"
        );
    }
}

/// A run hook after a call of the run that left an anchor red (a load of `ticks` not committed yet) books nothing for
/// it: the anchor commits at the call's instant, the instant of the run's slow paths, not at the hook's later one.
#[test]
fn a_run_hook_leaves_an_anchor_its_run_made_red_to_the_calls_instant() {
    let mut cpu = settled();
    cpu.instance_mut::<StandInHost>().consume(&mut |_| false);
    let mut host = Booking::default();
    cpu.with_core(&mut host.env(55), |core, _, _, _| toy::load(core, 7));
    let booked = host.booked.len();
    cpu.run_ended(0, RunEnd::Stopped, &mut host.env(65));
    assert_eq!(host.booked.len(), booked, "the hook books nothing");
    quiet(&mut cpu);
    assert_eq!(
        toy::ticks_at(cpu.model(), Instant::from_ps(65)),
        8,
        "loaded at 55, one edge at 60"
    );
}

/// The watched trigger on `ticks` runs at the real change of its timeline only: with `cmp` at 3, at the reach of 3
/// (30 ps), not at the wraps.
#[test]
fn the_watched_trigger_runs_at_the_reach_of_cmp() {
    let mut cpu = settled();
    let mut host = StandInHost::default();
    let mut env = Env {
        now: Instant::ZERO,
        host: &mut host,
    };
    cpu.with_core(&mut env, |core, _, _, _| toy::watch(core, 3));
    quiet(&mut cpu);
    let instance = cpu.instance_mut::<StandInHost>();
    assert_eq!(
        instance.next_timer().map(|(t, _)| t),
        Some(Instant::from_ps(30))
    );
    env.now = Instant::from_ps(30);
    assert!(instance.fire_timer(&mut env).ran());
    assert_eq!(toy::compares(cpu.model()), 1);
}

/// The order of stamps (model.md "The order of actions in one instant"): the core's run hook, a call, the commit of
/// clocks, and the end of an instant are the framework's bookkeeping, which a split of a run adds at its instant;
/// they number nothing, so the trigger on `ticks` at 30 ps records the same moment after them as without them.
#[test]
fn the_bookkeeping_of_a_split_at_an_instant_moves_no_place_of_it() {
    let moment = |split: bool| {
        let mut cpu = settled();
        let mut host = Booking::default();
        cpu.with_core(&mut host.env(0), |core, _, _, _| toy::watch(core, 3));
        quiet(&mut cpu);
        if split {
            cpu.run_ended(0, RunEnd::Stopped, &mut host.env(30));
            cpu.with_core(&mut host.env(30), |_, _, _, _| ());
            quiet(&mut cpu);
        }
        let mut stand_in = StandInHost::default();
        let instance = cpu.instance_mut::<StandInHost>();
        let env = &mut Env {
            now: Instant::from_ps(30),
            host: &mut stand_in,
        };
        assert!(instance.fire_timer(env).ran(), "the reach of 3");
        toy::compared_at(cpu.model())
    };
    assert_eq!(moment(true), moment(false));
}

/// A stamp a call records (the framework's bookkeeping, which numbers nothing) at the instant of a restore, after an
/// action of that instant that ran before the snapshot (a quiet point comes after every action due at its instant):
/// the call clears the latch over that action's stamp in the run restored at the instant, into a fresh core or in
/// place, as in the run without the restore (snapshots.md "Guarantees": a run from a restored snapshot gives the same
/// result as the original run). The clear must not lie before the action's place: numbered from 0 after the restore,
/// the call's place would come before the set and leave the latch set.
#[test]
fn a_stamp_a_call_records_at_the_instant_of_a_restore_clears_as_without_the_restore() {
    let run = |restored: Option<bool>| {
        let mut cpu = settled();
        let mut host = Booking::default();
        cpu.with_core(&mut host.env(0), |core, _, _, _| toy::watch(core, 3));
        quiet(&mut cpu);
        let mut stand_in = StandInHost::default();
        let env = &mut Env {
            now: Instant::from_ps(30),
            host: &mut stand_in,
        };
        assert!(
            cpu.instance_mut::<StandInHost>().fire_timer(env).ran(),
            "the reach of 3"
        );
        quiet(&mut cpu);
        if let Some(fresh) = restored {
            let snapshot: CoreSnapshot<Model> =
                serde_json::from_str(&serde_json::to_string(&cpu).unwrap()).unwrap();
            if fresh {
                cpu = core();
            }
            let checked = cpu.check(&snapshot).unwrap();
            cpu.restore_state(checked, Instant::from_ps(30));
        }
        assert!(
            toy::since_compared_at(cpu.model(), Instant::from_ps(30)),
            "set"
        );
        cpu.with_core(&mut host.env(30), |core, _, _, _| toy::clear(core));
        quiet(&mut cpu);
        [30, 31].map(|ps| toy::since_compared_at(cpu.model(), Instant::from_ps(ps)))
    };
    let unsplit = run(None);
    assert_eq!(unsplit, [false; 2], "the clear lies after the set");
    assert_eq!(run(Some(true)), unsplit, "restored into a fresh core");
    assert_eq!(run(Some(false)), unsplit, "restored in place");
}
