//! The chip's bus in the machine's address decoding (memory-access.md "Interconnects"): the middleware of an output
//! is on the path of every access to the window it leads to (its warnings attributed to the middleware's own slot),
//! windows at other outputs are reached without it; an alias reaches the same window through the middleware of its
//! own output. Driven by debugger accesses (a bus master like the CPU) when the probe is attached or woken.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{
    BuildOptions, BusMatrix, Composite, EngineConfig, Handle, Interest, Machine, Memory,
    MemoryBlock, ProbeId, TakenWarnings, Tap, Warned,
};
use sim_periph::{Freq, Instant, SimDuration, Size, Warning};
use sim_periph_generic::FixedClock;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

use crate::desc::TestBoard;
use crate::models::SCRATCH;
use crate::models::device::Device;
use crate::models::widening::{Widening, WideningWarning};
use crate::support::{BUSY, DEV, Testbed, TestbedParts, testbed_with};
use chatty::{Chatty, ChattyWarning};
use seer::{Seer, SeerWarning};
use talker::{Talker, TalkerWarning};

/// Where the widening tests place an alias of the device `dev` (behind a [`Widening`] bridge, [`widened_alias`]).
const DEV_ALIAS: u32 = 0x5000_0000;

/// Places an alias of `dev` at [`DEV_ALIAS`], an output behind a [`Widening`] bridge, the part `widening`.
fn widened_alias(d: &mut TestBoard, parts: &TestbedParts) {
    let widening = d.part("widening", Widening::default());
    (d.bus.output(DEV_ALIAS..DEV_ALIAS + 0x400))
        .with(widening.middleware())
        .to(&*parts.dev);
}

/// One debugger access: a read of `n` bytes, or a write of the bytes.
enum Poke {
    Read(u32, usize),
    Write(u32, Vec<u8>),
}

/// Makes its accesses in steps, each in its own instant: the first when attached, every further one at a wakeup
/// 1 ps after the previous step; logs each result.
struct Pokes {
    steps: Vec<Vec<Poke>>,
    log: Vec<Result<u32, u32>>,
}

impl Poke {
    /// Makes the access through `t`: the value read (0 for a write) or the faulting address.
    fn make(&self, t: &mut dyn DebugAccess) -> Result<u32, u32> {
        let r = match self {
            Self::Read(a, n) => {
                let mut b = [0; 4];
                t.read(Addr::new(*a), &mut b[..*n])
                    .map(|()| u32::from_le_bytes(b))
            }
            Self::Write(a, bytes) => t.write(Addr::new(*a), bytes).map(|()| 0),
        };
        r.map_err(|f| f.addr.get())
    }
}

impl Probe for Pokes {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        if matches!(ev, DebugEvent::Attached | DebugEvent::Wake) && !self.steps.is_empty() {
            let step = self.steps.remove(0);
            self.log.extend(step.iter().map(|p| p.make(t)));
            if !self.steps.is_empty() {
                t.wake_at(t.now().checked_add(SimDuration::from_ps(1)).unwrap());
            }
        }
        ProbeAction::Pass
    }
}

/// The test machine with `steps` of pokes, the first made on attach, after `extra` declared its parts; the
/// probe's id.
fn stepped(
    steps: Vec<Vec<Poke>>,
    extra: impl FnOnce(&mut TestBoard, &TestbedParts),
) -> (Testbed, ProbeId) {
    let mut id = None;
    let t = testbed_with(BUSY, EngineConfig::default(), |d, parts| {
        extra(d, parts);
        id = Some(d.probe(Pokes {
            steps,
            log: Vec::new(),
        }));
    });
    (t, id.unwrap())
}

/// The test machine with `pokes` made on attach after `extra` declared its parts; the probe's id.
fn poked(
    pokes: Vec<Poke>,
    extra: impl FnOnce(&mut TestBoard, &TestbedParts),
) -> (Testbed, ProbeId) {
    stepped(vec![pokes], extra)
}

fn log_of(m: &Machine, id: ProbeId) -> &[Result<u32, u32>] {
    &m.probe::<Pokes>(id).unwrap().log
}

/// The [`Widening`] bridge's warning at `Instant::ZERO`, in its own slot.
fn widened(m: &Machine) -> Warned {
    Warned {
        time: Instant::ZERO,
        slot: m.find::<Widening>("widening").unwrap().slot(),
        warning: Warning::from(WideningWarning::Widened),
    }
}

#[test]
fn windows_behind_an_output_s_middleware_see_the_adapted_accesses() {
    let pokes = vec![
        Poke::Write(DEV_ALIAS + SCRATCH + 1, vec![0x12]),
        Poke::Read(DEV_ALIAS + SCRATCH + 2, 1),
        Poke::Read(DEV_ALIAS + SCRATCH, 4),
    ];
    let (mut t, id) = poked(pokes, widened_alias);
    assert_eq!(log_of(&t.m, id), [Ok(0), Ok(0x12), Ok(0x1212_1212)]);
    assert_eq!(
        t.device().scratch_word(),
        0x1212_1212,
        "one word write, data in every lane"
    );
    let widened = widened(&t.m);
    assert_eq!(
        t.m.take_warnings().kept,
        [widened; 3],
        "attributed to the bridge, a model in its own slot"
    );
}

#[test]
fn the_warning_limit_of_the_builder_keeps_the_first_and_counts_the_rest() {
    let pokes = vec![
        Poke::Write(DEV_ALIAS + SCRATCH + 1, vec![0x12]),
        Poke::Read(DEV_ALIAS + SCRATCH + 2, 1),
        Poke::Read(DEV_ALIAS + SCRATCH, 4),
    ];
    let (mut t, _) = poked(pokes, |d, parts| {
        widened_alias(d, parts);
        d.warning_limit(2);
    });
    let widened = widened(&t.m);
    let taken = t.m.take_warnings();
    assert_eq!((taken.kept, taken.dropped), (vec![widened; 2], 1));
    assert_eq!(t.m.take_warnings(), TakenWarnings::default(), "taken");
}

#[test]
fn windows_outside_every_range_see_the_accesses_unchanged() {
    let pokes = vec![Poke::Write(DEV + SCRATCH + 1, vec![0x12])];
    let (mut t, id) = poked(pokes, |d, _| {
        let widening = d.part("widening", Widening::default());
        let other = ("other", Device::default());
        let other = d.behind(other, 0x5000_0000, 0x400, widening.middleware());
        d.bus.input(other.port(()));
    });
    assert_eq!(log_of(&t.m, id), [Ok(0)]);
    assert_eq!(
        t.device().scratch_word(),
        0x0000_1200,
        "the byte on its own lane, not widened"
    );
    assert_eq!(t.m.take_warnings().kept, []);
}

/// Where the alias tests map a device, and its alias behind a [`Widening`] bridge.
const ALIASED: u32 = 0x4000_3000;
const ALIAS: u32 = 0x5000_3000;

#[test]
fn an_alias_reaches_the_same_window_through_the_middleware_of_its_own_range() {
    let pokes = vec![
        Poke::Write(ALIASED + SCRATCH, vec![7, 0, 0, 0]),
        Poke::Read(ALIAS + SCRATCH, 4),
        Poke::Write(ALIAS + SCRATCH + 1, vec![0x12]),
        Poke::Read(ALIASED + SCRATCH, 4),
        Poke::Write(ALIASED + SCRATCH + 1, vec![0x34]),
    ];
    let mut handle = None;
    let (mut t, id) = poked(pokes, |d, _| {
        let widening = d.part("widening", Widening::default());
        let aliased = d.mapped("aliased", Device::default(), ALIASED, 0x400);
        d.bus.input(aliased.port(()));
        (d.bus.output(ALIAS..ALIAS + 0x400))
            .with(widening.middleware())
            .to(&*aliased);
        handle = Some(aliased);
    });
    let aliased = handle.unwrap().handle(&t.m);
    assert_eq!(
        log_of(&t.m, id),
        [Ok(0), Ok(7), Ok(0), Ok(0x1212_1212), Ok(0)],
        "the same registers; only the alias is widened"
    );
    assert_eq!(
        t.m.model(aliased).scratch_word(),
        0x0000_3400,
        "the direct byte on its own lane, as the write method stores the addressed lanes"
    );
    let warned: Vec<_> = t.m.take_warnings().kept.iter().map(|w| w.slot).collect();
    let bridge = t.m.find::<Widening>("widening").unwrap();
    assert_eq!(warned, [bridge.slot(); 2], "the alias's two accesses");
}

// ---- the register-policy layer in front of every window (mmio.md "The generic path") ------------------------------

/// A window under the default register policy (an offset without a register reads as zero with a warning, a
/// sub-word access acts on its lanes) whose write method raises a warning of its own.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod chatty {
    use sim_periph::FieldWrite;
    use sim_periph::model::Effects;
    use sim_regs_macro::ModelWarning;

    /// The warning of a [`Chatty`] write.
    #[derive(Debug, ModelWarning)]
    pub enum ChattyWarning {
        /// Its register was written.
        Written,
    }

    /// The window's description.
    pub struct Chatty {}

    struct Model {}

    impl Model {
        #[write(REG.V)]
        fn written(&mut self, fx: &mut Effects, req: FieldWrite<ChattyReg, u32>) {
            fx.warn(ChattyWarning::Written);
            *self.reg.v = req.written();
        }
    }

    impl Model {
        /// The word of its register.
        pub(crate) fn word(&self) -> u32 {
            *self.reg.v
        }
    }
}

/// Where the layer tests map a [`Chatty`], and its alias behind a [`Widening`] bridge.
const CHATTY: u32 = 0x4000_4000;
const CHATTY_ALIAS: u32 = 0x5000_4000;

/// The test machine with a [`Chatty`] at `CHATTY` (alias `CHATTY_ALIAS` behind a [`Widening`] bridge) and `steps` of
/// pokes; its handle and the probe's id.
fn chatty(steps: Vec<Vec<Poke>>) -> (Testbed, Handle<Chatty>, ProbeId) {
    let mut handle = None;
    let (t, id) = stepped(steps, |d, _| {
        d.profiler(sim_machine::Recorder::counting());
        let widening = d.part("widening", Widening::default());
        let chatty = d.mapped("chatty", Chatty::default(), CHATTY, 0x400);
        (d.bus.output(CHATTY_ALIAS..CHATTY_ALIAS + 0x400))
            .with(widening.middleware())
            .to(&*chatty);
        handle = Some(chatty);
    });
    let chatty = handle.unwrap().handle(&t.m);
    (t, chatty, id)
}

#[test]
fn policy_warnings_are_logged_at_the_access_before_the_handlers_own() {
    // At 1 ps: a byte write to the register (on its lane, no warning of the layer; the write method's own at the end
    // of the instant) and a read of an offset without a register (the layer answers and warns at once).
    let steps = vec![
        vec![],
        vec![
            Poke::Write(CHATTY + 1, vec![0xAB]),
            Poke::Read(CHATTY + 0x10, 4),
        ],
    ];
    let (mut t, chatty, id) = chatty(steps);
    let before = t.m.profiler().counts()[sim_profile::Counter::Mmio];
    t.m.run_for(SimDuration::from_ps(10)).unwrap();
    assert_eq!(log_of(&t.m, id), [Ok(0), Ok(0)]);
    let after = t.m.profiler().counts()[sim_profile::Counter::Mmio];
    assert_eq!(after - before, 2, "both counted");
    assert_eq!(t.m.model(chatty).word(), 0xAB00, "lane 1");
    let warned = |warning| Warned {
        time: Instant::from_ps(1),
        slot: chatty.slot(),
        warning,
    };
    assert_eq!(
        t.m.take_warnings().kept,
        [
            warned(Warning::Unmapped { offset: 0x10 }),
            warned(Warning::from(ChattyWarning::Written))
        ]
    );
}

#[test]
fn the_bridges_warning_is_its_own_after_the_layers_of_the_same_access() {
    // A byte read of an offset without a register through the bridge: widened to the word at 0x10, then answered
    // by the layer (which logs at once); the bridge, a model in its own slot, warns at the end of the instant.
    let (mut t, chatty, id) = chatty(vec![vec![Poke::Read(CHATTY_ALIAS + 0x11, 1)]]);
    assert_eq!(log_of(&t.m, id), [Ok(0)]);
    let bridge = t.m.find::<Widening>("widening").unwrap();
    let warned = |slot, warning| Warned {
        time: Instant::ZERO,
        slot,
        warning,
    };
    assert_eq!(
        t.m.take_warnings().kept,
        [
            warned(chatty.slot(), Warning::Unmapped { offset: 0x10 }),
            warned(bridge.slot(), Warning::from(WideningWarning::Widened)),
        ]
    );
}

/// A bus master that warns, writes a word to an offset without a register of a [`Chatty`] (the window's
/// register-policy layer answers and warns) and warns again; a write of its `REG` starts it (its action takes
/// the bus until phase 5's transfer masters).
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod talker {
    use sim_periph::model::Effects;
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{AccessKind, Bus, MasterAccess, SimDuration, Size, access::NeutralAttrs};
    use sim_regs_macro::ModelWarning;
    use sim_types::Addr;

    use super::CHATTY;

    /// The two warnings of a [`Talker`] write.
    #[derive(Debug, ModelWarning)]
    pub enum TalkerWarning {
        /// Before its access.
        First,
        /// After its access.
        Second,
    }

    /// The master's description.
    pub struct Talker {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        go: Stamp,
    }

    impl Model {
        #[write(REG.V)]
        fn go_written(&mut self) {
            self.go.record_after(SimDuration::ZERO);
        }

        #[on(Step::events(&self.go))]
        #[expect(
            clippy::unused_self,
            reason = "the handler only masters the bus and warns; the model keeps no state of the talk"
        )]
        fn talk(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            fx.warn(TalkerWarning::First);
            let access = MasterAccess {
                addr: Addr::new(CHATTY + 0x10),
                size: Size::Word,
                now: fx.instant(),
                attrs: NeutralAttrs {
                    kind: AccessKind::Data,
                    ..NeutralAttrs::PRIVILEGED
                },
            };
            assert_eq!(bus.on(()).write(access, 0xAB), Ok(()));
            fx.warn(TalkerWarning::Second);
        }
    }
}

/// The order of the log (warnings.rs): a policy warning of a nested access is logged at once, the master's own
/// warnings of the same handler (`fx.warn`) when the instant ends, so the nested access's comes first although the
/// master raised "first" before making it. The order is deterministic, not causal: the master's handler cannot be
/// asked for its warnings while it runs. The write comes 1 ps after the start: nothing fires at `Instant::ZERO`.
#[test]
fn a_nested_access_policy_warning_precedes_the_masters_own_of_the_same_handler() {
    const TALKER: u32 = 0x4000_5000;
    let mut talker = None;
    let steps = vec![vec![], vec![Poke::Write(TALKER, vec![1, 0, 0, 0])]];
    let (mut t, id) = stepped(steps, |d, _| {
        d.mapped("chatty", Chatty::default(), CHATTY, 0x400);
        let placed = d.mapped("talker", Talker::default(), TALKER, 0x400);
        d.bus.input(placed.port(()));
        talker = Some(placed);
    });
    let talker = talker.unwrap().handle(&t.m);
    t.m.run_for(SimDuration::from_ps(10)).unwrap();
    assert_eq!(log_of(&t.m, id), [Ok(0)]);
    let chatty = t.m.find::<Chatty>("chatty").unwrap();
    let warned: Vec<_> =
        t.m.take_warnings()
            .kept
            .iter()
            .map(|w| (w.slot, w.warning))
            .collect();
    assert_eq!(
        warned,
        [
            (chatty.slot(), Warning::Unmapped { offset: 0x10 }),
            (talker.slot(), Warning::from(TalkerWarning::First)),
            (talker.slot(), Warning::from(TalkerWarning::Second)),
        ]
    );
}

/// A tap sees the access as the master issued it: the byte read, not the word the bridge widens it to.
#[test]
fn a_tap_sees_the_byte_the_master_issued_not_the_word_the_bridge_widened() {
    let steps = vec![vec![], vec![Poke::Read(CHATTY_ALIAS + 1, 1)]];
    let (mut t, _, id) = chatty(steps);
    let tap = t.m.add_tap(Tap {
        range: CHATTY_ALIAS..CHATTY_ALIAS + 4,
        interest: Interest::Accesses,
        master: None,
    });
    t.m.run_for(SimDuration::from_ps(10)).unwrap();
    assert_eq!(log_of(&t.m, id), [Ok(0)]);
    let seen: Vec<_> =
        t.m.take_tap_hits()
            .into_iter()
            .filter(|h| h.tap == tap)
            .map(|h| (h.request.addr(), h.request.size()))
            .collect();
    assert_eq!(
        seen,
        [(CHATTY_ALIAS + 1, Size::Byte)],
        "in the system bus's coordinates"
    );
}

/// Sees every access (acting middleware on the core's inputs): a warning per access.
#[sim_regs_macro::model]
pub mod seer {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;
    use sim_regs_macro::ModelWarning;

    /// The warning of a [`Seer`] when it sees an access.
    #[derive(Debug, ModelWarning)]
    pub enum SeerWarning {
        /// It saw an access.
        Seen,
    }

    /// The observer's description.
    pub struct Seer {}

    struct Model {}

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
        ) -> Route<Neutral> {
            fx.warn(SeerWarning::Seen);
            Route::pass()
        }
    }
}

/// A core clocked at 1 MHz whose two ports are inputs of a matrix, each behind the observer `seer`.
fn observed_core() -> (CortexM, FixedClock, BusMatrix, Seer) {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let clock = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    clock.clock().to(cpu.processor_clock());
    let (bus, seer) = (BusMatrix::new(), Seer::default());
    bus.input(cpu.port(CorePort::CAhb)).with(seer.middleware());
    bus.input(cpu.port(CorePort::SAhb)).with(seer.middleware());
    (cpu, clock, bus, seer)
}

/// A clocked core and a [`Chatty`] on a matrix whose inputs are behind a [`Seer`], and the [`Widening`] bridge of
/// its alias (no memory: the core does not run).
#[derive(Composite)]
struct Observed {
    cpu: CortexM,
    clock: FixedClock,
    bus: BusMatrix,
    seer: Seer,
    widening: Widening,
    chatty: Chatty,
}

/// The middleware of a master's input is on the path of every access the master makes (memory-access.md
/// "Interconnects"): the observer warns once per access, the one to a window's direct output and the one through
/// its alias behind a [`Widening`] bridge, beside the bridge's and the model's own warnings.
#[test]
fn the_observer_of_the_masters_inputs_sees_every_access_to_its_windows() {
    // A byte write to the register at its direct output, then a byte read of an offset without a register through
    // the alias behind a [`Widening`] bridge.
    let (cpu, clock, bus, seer) = observed_core();
    let (chatty, widening) = (Chatty::default(), Widening::default());
    bus.output(CHATTY..CHATTY + 0x400).to(&chatty);
    (bus.output(CHATTY_ALIAS..CHATTY_ALIAS + 0x400))
        .with(widening.middleware())
        .to(&chatty);
    let mut options = BuildOptions::new();
    let pokes = vec![
        Poke::Write(CHATTY + 1, vec![0xAB]),
        Poke::Read(CHATTY_ALIAS + 0x11, 1),
    ];
    let id = options.probe(Pokes {
        steps: vec![pokes],
        log: Vec::new(),
    });
    let desc = Observed {
        cpu,
        clock,
        bus,
        seer,
        widening,
        chatty,
    };
    let mut m = Machine::build_with(&desc, options).unwrap();
    let _ = m.run_for(SimDuration::from_ps(1));
    assert_eq!(log_of(&m, id), [Ok(0), Ok(0)]);
    let chatty = m.find::<Chatty>("chatty").unwrap().slot();
    let seer = m.find::<Seer>("seer").unwrap().slot();
    let widening = m.find::<Widening>("widening").unwrap().slot();
    let warned = |slot, warning| Warned {
        time: Instant::ZERO,
        slot,
        warning,
    };
    // The layer's policy warning is logged at once, during the access; a handler's own warnings (`Effects::warn`),
    // the middleware's included (each a model in its own slot), are stamped when the instant ends (warnings.rs, the
    // module's doc), in slot order (mmio.md "Details and edge cases"): the observer's two, one per access, then the
    // bridge's, then the model's.
    assert_eq!(
        m.take_warnings().kept,
        [
            warned(chatty, Warning::Unmapped { offset: 0x10 }),
            warned(seer, Warning::from(SeerWarning::Seen)),
            warned(seer, Warning::from(SeerWarning::Seen)),
            warned(widening, Warning::from(WideningWarning::Widened)),
            warned(chatty, Warning::from(ChattyWarning::Written)),
        ]
    );
}

/// A clocked core and a RAM on a matrix whose inputs are behind a [`Seer`].
#[derive(Composite)]
struct ObservedRam {
    cpu: CortexM,
    clock: FixedClock,
    bus: BusMatrix,
    seer: Seer,
    ram: MemoryBlock,
}

/// Guest memory is behind the observer of the masters' inputs, so it sees the accesses to memory too, and the
/// memory answers them.
#[test]
fn the_observer_of_the_masters_inputs_sees_the_accesses_to_its_memory() {
    const RAM: u32 = 0x2000_0000;
    let (cpu, clock, bus, seer) = observed_core();
    let ram = MemoryBlock::new(Memory::ram(0x1000));
    bus.output(RAM..RAM + 0x1000).to(&ram);
    let mut options = BuildOptions::new();
    let id = options.probe(Pokes {
        steps: vec![vec![
            Poke::Write(RAM + 4, vec![0xAB]),
            Poke::Read(RAM + 4, 1),
        ]],
        log: Vec::new(),
    });
    let desc = ObservedRam {
        cpu,
        clock,
        bus,
        seer,
        ram,
    };
    let mut m = Machine::build_with(&desc, options).unwrap();
    let _ = m.run_for(SimDuration::from_ps(1));
    assert_eq!(log_of(&m, id), [Ok(0), Ok(0xAB)]);
    let seer = m.find::<Seer>("seer").unwrap().slot();
    let warned = Warned {
        time: Instant::ZERO,
        slot: seer,
        warning: Warning::from(SeerWarning::Seen),
    };
    assert_eq!(m.take_warnings().kept, [warned, warned]);
}
