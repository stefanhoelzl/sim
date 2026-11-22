//! Test models and probes of the machine tests.

use sim_periph::time::{self, Anchored, Step, Timeline, TimelineExt};
use sim_periph::{Instant, SimDuration};
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

/// Where the device's DMA copies from and to (by default).
pub(crate) const SRC: u32 = 0x2000_1000;
pub(crate) const DST: u32 = 0x2000_2000;
/// Words per DMA copy.
const DMA_WORDS: u32 = 16;

/// Device log entries: (time in ps, what).
pub(crate) const ALARM: u8 = 1;
pub(crate) const DMA_DONE: u8 = 2;
pub(crate) const DMA_FAULT: u8 = 3;
pub(crate) const SEV: u8 = 4;
pub(crate) const RESET_REQUEST: u8 = 5;
pub(crate) const RESET_ON: u8 = 6;
pub(crate) const RESET_OFF: u8 = 7;

/// Device registers.
pub(crate) const SCRATCH: u32 = 0x00;
/// A write starts the alarm the written number of ns later.
pub(crate) const ALARM_AFTER: u32 = 0x04;
/// A write lowers the alarm's interrupt.
pub(crate) const ACK: u32 = 0x08;
/// A write starts the periodic DMA copy, its period the written number of ns.
pub(crate) const DMA_PERIOD: u32 = 0x0C;
/// Reads the alarms so far.
pub(crate) const COUNT: u32 = 0x10;
pub(crate) const ATTRS: u32 = 0x14;
pub(crate) const STAMP: u32 = 0x18;
/// A write switches the power off for the written number of ns.
pub(crate) const POWEROFF: u32 = 0x1C;
pub(crate) const DMA_DST: u32 = 0x20;
/// A write starts a single DMA copy at its instant.
pub(crate) const COPY: u32 = 0x24;
/// A read starts the alarm at once and reads [`FIRED`].
pub(crate) const FIRE: u32 = 0x28;
/// What `FIRE` (0x28) and the register after it read.
pub(crate) const FIRED: u32 = 0x5EED_1234;
pub(crate) const FIRE_NEXT: u32 = 0x0BAD_C0DE;

fn ns(n: u64) -> SimDuration {
    SimDuration::from_ns(n).unwrap()
}

/// Picoseconds per second: one second of the root clock.
const PS_PER_S: u64 = 1_000_000_000_000;

/// A clock of `hz` edges per second of the root clock, `Clock::root().ratio(hz, 10^12)`: a change of `hz` is a
/// ratio change on the root, its origin at the change.
pub(crate) fn hz(hz: u64) -> time::Clock {
    time::Clock::root().ratio(hz, PS_PER_S)
}

/// True from the instant `clock` reaches edge `count` on; never with no count.
pub(crate) fn due(clock: Anchored<time::Clock>, count: Option<u64>) -> impl Timeline<Value = bool> {
    match count {
        Some(count) => Step::now(false).then_at_count(clock, count, true).left(),
        None => Step::now(false).right(),
    }
}

/// `DHCSR` and its write key, `C_DEBUGEN`, `C_HALT`, `C_STEP` [DDI0553 rB.z §D1.2.39 p.1531-1535].
pub(crate) const DHCSR: u32 = 0xE000_EDF0;
pub(crate) const DEBUG: u32 = 0xA05F_0001;
pub(crate) const HALT: u32 = 1 << 1;
pub(crate) const STEP: u32 = 1 << 2;
/// `FP_CTRL` (KEY | ENABLE) and `FP_COMP0` [DDI0553 rB.z §D1.2.109 p.1654].
pub(crate) const FP_CTRL: u32 = 0xE000_2000;
pub(crate) const FP_COMP0: u32 = 0xE000_2008;
/// `DCRSR` (`REGWnR` in bit 16, `REGSEL` 0x10 = XPSR) and `DCRDR` [DDI0553 rB.z §D1.2.34 p.1514-1517].
pub(crate) const DCRSR: u32 = 0xE000_EDF4;
pub(crate) const DCRDR: u32 = 0xE000_EDF8;
pub(crate) const REGWNR: u32 = 1 << 16;
pub(crate) const REGSEL_XPSR: u32 = 0x10;

/// A debugger access of a [`Script`]: a word read (logged as `read Ok(value)`) or written.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Access {
    Read(u32),
    Write(u32, u32),
}

/// What a [`Scripted`] probe does.
#[derive(Clone, Debug, Default)]
pub(crate) struct Script {
    /// Words read (logged) and written on `Attached` (address, value), before passing it on.
    pub(crate) reads: Vec<u32>,
    pub(crate) writes: Vec<(u32, u32)>,
    /// Accesses made in order on every `Halted`, then halting steps to take on the next halts (then it
    /// resumes if `resume`).
    pub(crate) halted: Vec<Access>,
    pub(crate) steps: u32,
    pub(crate) resume: bool,
    /// The host request that resumes the core.
    pub(crate) go: Option<Vec<u8>>,
    /// A wakeup scheduled on `Attached`, the words it reads (logged) and writes, and the exit code it ends the
    /// run with.
    pub(crate) wake: Option<Instant>,
    pub(crate) wake_reads: Vec<u32>,
    pub(crate) wake_writes: Vec<(u32, u32)>,
    pub(crate) exit_on_wake: Option<i32>,
}

/// A probe following a [`Script`] and logging what it saw: `(time in ps, event)`.
#[derive(Debug, Default)]
pub(crate) struct Scripted {
    pub(crate) script: Script,
    pub(crate) log: Vec<(u64, String)>,
}

impl Scripted {
    pub(crate) fn new(script: Script) -> Self {
        Self {
            script,
            log: Vec::new(),
        }
    }

    /// The logged events without their times.
    pub(crate) fn events(&self) -> Vec<&str> {
        self.log.iter().map(|(_, e)| e.as_str()).collect()
    }

    fn write(&mut self, t: &mut dyn DebugAccess, a: u32, v: u32) {
        if let Err(fault) = t.write(Addr::new(a), &v.to_le_bytes()) {
            self.log.push((t.now().as_ps(), fault.to_string()));
        }
    }

    fn writes(&mut self, t: &mut dyn DebugAccess, writes: &[(u32, u32)]) {
        for &(a, v) in writes {
            self.write(t, a, v);
        }
    }

    fn attached(&mut self, t: &mut dyn DebugAccess) -> ProbeAction {
        for a in self.script.reads.clone() {
            self.read(t, a);
        }
        let writes = self.script.writes.clone();
        self.writes(t, &writes);
        if let Some(at) = self.script.wake {
            t.wake_at(at);
        }
        ProbeAction::Pass
    }

    fn read(&mut self, t: &mut dyn DebugAccess, a: u32) {
        let mut b = [0; 4];
        let read = t.read(Addr::new(a), &mut b).map(|()| u32::from_le_bytes(b));
        self.log.push((t.now().as_ps(), format!("read {read:x?}")));
    }

    fn halted(&mut self, t: &mut dyn DebugAccess) -> ProbeAction {
        for access in self.script.halted.clone() {
            match access {
                Access::Read(a) => self.read(t, a),
                Access::Write(a, v) => self.write(t, a, v),
            }
        }
        if self.script.steps > 0 {
            self.script.steps -= 1;
            self.write(t, DHCSR, DEBUG | STEP);
        } else if self.script.resume {
            self.write(t, DHCSR, DEBUG);
        }
        ProbeAction::Continue
    }

    fn woken(&mut self, t: &mut dyn DebugAccess) -> ProbeAction {
        for a in self.script.wake_reads.clone() {
            self.read(t, a);
        }
        let writes = self.script.wake_writes.clone();
        self.writes(t, &writes);
        self.script
            .exit_on_wake
            .map_or(ProbeAction::Continue, ProbeAction::Exit)
    }
}

impl Probe for Scripted {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        let name = match ev {
            DebugEvent::HostRequest(bytes) => format!("host {}", String::from_utf8_lossy(bytes)),
            other => format!("{other:?}"),
        };
        self.log.push((t.now().as_ps(), name));
        match ev {
            DebugEvent::Attached => self.attached(t),
            DebugEvent::Halted => self.halted(t),
            DebugEvent::Wake => self.woken(t),
            DebugEvent::HostRequest(bytes) => {
                if self.script.go.as_deref() == Some(bytes) {
                    self.write(t, DHCSR, DEBUG);
                }
                ProbeAction::Continue
            }
        }
    }
}

/// [`dma::Dma`] registers: source and destination address, number of units, unit width in bytes (0: a word), a
/// write to `GO` copies at the write's time, a write to `DELAY` the given number of ns later. Both record the
/// copy's stamp (a register write never masters the bus itself, machine-description.md "Access path"): the copy
/// runs in its own trigger after the writer's access, in the same instant for `GO`. `UNPRIV` set: the copy's
/// accesses are unprivileged.
pub(crate) const DMAC_SRC: u32 = 0x00;
pub(crate) const DMAC_DST: u32 = 0x04;
pub(crate) const DMAC_LEN: u32 = 0x08;
pub(crate) const DMAC_WIDTH: u32 = 0x0C;
pub(crate) const DMAC_GO: u32 = 0x10;
pub(crate) const DMAC_DELAY: u32 = 0x14;
pub(crate) const DMAC_UNPRIV: u32 = 0x18;

/// One access the mailbox saw: time in ps, offset, the value written (`None`: a read), the master port, privileged.
pub(crate) type Seen = (u64, u32, Option<u32>, sim_periph::access::MasterPort, bool);

/// The time from a block's start to its end.
const BLOCK_PS: u64 = 2_000_000;

/// One read-write word at 0x0, `REG`, for the `#[model]` test models with one register (`one_reg_regs!`).
macro_rules! one_reg_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// For a `#[model]` test model of another file: `#[model(regs = crate::models::one_reg_regs)]`.
pub(crate) use one_reg_regs;

/// The registers of [`device::Device`]: each a word whose value lives in the
/// model's cells; the write-only ones read as zero.
macro_rules! device_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SCRATCH @ 0x00 reset 0x0 { V @ 0:32 rw; }
            ALARM @ 0x04 reset 0x0 { V @ 0:32 rw; }
            ACK @ 0x08 reset 0x0 { V @ 0:32 rw; }
            PERIOD @ 0x0C reset 0x0 { V @ 0:32 rw; }
            COUNT @ 0x10 reset 0x0 { V @ 0:32 rw; }
            ATTRS @ 0x14 reset 0x0 { V @ 0:32 rw; }
            STAMP @ 0x18 reset 0x0 { V @ 0:32 rw; }
            POWEROFF @ 0x1C reset 0x0 { V @ 0:32 rw; }
            DMADST @ 0x20 reset 0x0 { V @ 0:32 rw; }
            COPY @ 0x24 reset 0x0 { V @ 0:32 rw; }
            FIRE @ 0x28 reset 0x0 { V @ 0:32 rw; }
            FIRENEXT @ 0x2C reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A test device: an alarm raising `irq` (acknowledged by a write), a periodic DMA copy started by a write (a
/// trigger that masters the bus, until phase 5's transfer masters), a single copy started by a write (a trigger
/// at the write's instant: a register write never masters the bus itself, machine-description.md "Access path"),
/// a time stamp register, the bus attributes of the access, a power switch that turns itself back on after a time,
/// and a log of what it saw (instants in ps and the [`ALARM`] .. [`RESET_OFF`] codes).
#[sim_regs_macro::model(regs = device_regs, unmapped = Fault)]
pub mod device {
    use sim_periph::model::Effects;
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{
        Anchored, Bus, BusError, Clock, Counter, FieldWrite, Instant, Level, MasterAccess, Reset,
        Sampled, SimDuration, Size, State, Stream, access::NeutralAttrs,
    };
    use sim_types::Addr;

    use super::{
        ALARM, DMA_DONE, DMA_FAULT, DMA_WORDS, DST, FIRE_NEXT, FIRED, RESET_OFF, RESET_ON,
        RESET_REQUEST, SEV, SRC, ns,
    };

    /// The test device's description.
    pub struct Device {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        /// What `SCRATCH` holds.
        word: State<u32>,
        /// The alarm's interrupt is raised.
        raised: State<bool>,
        /// The alarms so far.
        alarms: State<u32>,
        /// The period of the DMA copy in ns.
        period: State<u64>,
        /// Where the DMA copies to, if not [`DST`].
        dst: State<Option<u32>>,
        powered_off: State<bool>,
        log: State<Vec<(u64, u8)>>,
        alarm_at: Stamp,
        dma_at: Stamp,
        copy_at: Stamp,
        power_at: Stamp,
        /// The instant of the last logged reaction.
        at: Stamp,
        /// The core's events (`TXEV`).
        pub sev: Sampled<Stream<()>>,
        /// The core's system reset requests (`SYSRESETREQ`).
        pub reset_request: Sampled<Stream<()>>,
        pub reset: Sampled<Reset>,
    }

    impl Model {
        /// The alarm's interrupt.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.raised)
        }

        /// High unless switched off.
        #[must_use]
        pub fn power_enable(&self) -> Level {
            Level::from(!*self.powered_off)
        }

        #[on(Step::events(&self.alarm_at))]
        fn alarm(&mut self) {
            *self.raised = true;
            *self.alarms += 1;
            self.at.record();
            self.log.push((self.at.expect("recorded").as_ps(), ALARM));
        }

        #[on(Step::events(&self.dma_at))]
        fn dma(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            self.transfer(fx.instant(), bus);
            self.dma_at.record_after(ns(*self.period));
        }

        /// The copy a write to `COPY` started, in the write's instant.
        #[on(Step::events(&self.copy_at))]
        fn copy(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            self.transfer(fx.instant(), bus);
        }

        #[on(Step::events(&self.power_at))]
        fn power(&mut self) {
            *self.powered_off = false;
        }

        #[on(sev)]
        fn sev(&mut self, items: &[()]) {
            self.at.record();
            let now = self.at.expect("recorded").as_ps();
            for () in items {
                self.log.push((now, SEV));
            }
        }

        #[on(reset_request)]
        fn reset_requested(&mut self, items: &[()]) {
            self.at.record();
            let now = self.at.expect("recorded").as_ps();
            for () in items {
                self.log.push((now, RESET_REQUEST));
            }
        }

        #[on(reset)]
        fn reset_changed(&mut self) {
            let code = if self.reset.is_asserted() {
                RESET_ON
            } else {
                RESET_OFF
            };
            self.at.record();
            self.log.push((self.at.expect("recorded").as_ps(), code));
        }

        /// Nanoseconds since the start of the machine: what `STAMP` reads.
        #[continuous]
        fn ns_count(&self) -> Counter {
            Counter::on(Clock::root().divide(1_000))
        }

        #[read(SCRATCH.V)]
        fn scratch_read(&self) -> u32 {
            *self.word
        }

        #[write(SCRATCH.V)]
        fn scratch_written(&mut self, req: FieldWrite<DeviceScratch, u32>) {
            *self.word = req.written();
        }

        #[write(ALARM.V)]
        fn alarm_written(&mut self, req: FieldWrite<DeviceAlarm, u32>) {
            self.alarm_at.record_after(ns(u64::from(req.written())));
        }

        #[write(ACK.V)]
        fn ack_written(&mut self) {
            *self.raised = false;
        }

        #[write(PERIOD.V)]
        fn period_written(&mut self, req: FieldWrite<DevicePeriod, u32>) {
            *self.period = u64::from(req.written());
            self.dma_at.record_after(ns(*self.period));
        }

        #[read(COUNT.V)]
        fn count_read(&self) -> u32 {
            *self.alarms
        }

        /// The bus attributes of the read: privileged in bit 0, a debugger's in bit 1.
        #[read(ATTRS)]
        fn attrs_read(&self, req: DeviceAttrsRequest) -> u32 {
            let attrs = req.attrs();
            u32::from(attrs.is_privileged()) | u32::from(attrs.debug) << 1
        }

        /// The time of the read in ns.
        #[read(STAMP.V)]
        fn stamp_read(&self) -> Anchored<Counter> {
            self.ns_count()
        }

        #[write(POWEROFF.V)]
        fn poweroff_written(&mut self, req: FieldWrite<DevicePoweroff, u32>) {
            *self.powered_off = true;
            self.power_at.record_after(ns(u64::from(req.written())));
        }

        #[write(DMADST.V)]
        fn dma_dst_written(&mut self, req: FieldWrite<DeviceDmadst, u32>) {
            *self.dst = Some(req.written());
        }

        #[write(COPY.V)]
        fn copy_written(&mut self) {
            self.copy_at.record_after(SimDuration::ZERO);
        }

        /// A read with an effect: starts the alarm now (so a CPU load of it ends its block) and reads [`FIRED`].
        #[read(FIRE.V)]
        fn fire_read(&mut self) -> u32 {
            self.alarm_at.record_after(SimDuration::ZERO);
            FIRED
        }

        #[read(FIRENEXT.V)]
        fn fire_next_read(&self) -> u32 {
            FIRE_NEXT
        }
    }

    impl Model {
        /// What `SCRATCH` holds.
        pub(crate) fn scratch_word(&self) -> u32 {
            *self.word
        }

        /// The alarms so far (what `COUNT` reads).
        pub(crate) fn alarms(&self) -> u32 {
            *self.alarms
        }

        /// The period of the DMA copy in ns.
        pub(crate) fn dma_period(&self) -> u64 {
            *self.period
        }

        /// Where the DMA copies to, if written.
        pub(crate) fn dma_dst(&self) -> Option<u32> {
            *self.dst
        }

        /// Switched off by `POWEROFF`, not back on yet.
        pub(crate) fn powered_off(&self) -> bool {
            *self.powered_off
        }

        /// What it saw: (instant in ps, code).
        pub(crate) fn log(&self) -> &[(u64, u8)] {
            &self.log
        }

        /// The capacity of its log's buffer: an allocation test checks that the log did not grow.
        pub(crate) fn log_capacity(&self) -> usize {
            self.log.capacity()
        }

        /// Its cells and the reset level it sampled, for a fingerprint of the machine's state.
        pub(crate) fn cells(&self) -> String {
            let stamps = [&self.alarm_at, &self.dma_at, &self.copy_at, &self.power_at].map(|s| **s);
            let flags = (*self.raised, *self.powered_off, *self.reset);
            let words = (*self.word, *self.alarms, *self.period, *self.dst);
            format!("{words:?} {flags:?} {stamps:?} {:?}", *self.log)
        }

        /// Copies and logs whether it succeeded.
        fn transfer(&mut self, now: Instant, bus: &mut dyn Bus) {
            let done = self.copy_words(now, bus);
            let code = if done.is_ok() { DMA_DONE } else { DMA_FAULT };
            self.log.push((now.as_ps(), code));
        }

        fn copy_words(&self, now: Instant, bus: &mut dyn Bus) -> Result<(), BusError> {
            let dst = self.dst.unwrap_or(DST);
            for i in 0..DMA_WORDS {
                let at = |base: u32| MasterAccess {
                    addr: Addr::new(base + 4 * i),
                    size: Size::Word,
                    now,
                    attrs: NeutralAttrs::PRIVILEGED,
                };
                let v = bus.on(()).read(at(SRC))?;
                bus.on(()).write(at(dst), v)?;
            }
            Ok(())
        }
    }
}

/// A clock gate: `out` is `input` while its `REG` (the enable) is set.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod clock_gate {
    use sim_periph::{Clock, ClockEnable, FieldWrite, Polled, State};

    /// The clock gate's description.
    pub struct ClockGate {}

    struct Model {
        en: State<bool>,
        pub input: Polled<Clock>,
    }

    impl Model {
        /// The input clock while enabled.
        #[continuous]
        pub fn out(&self) -> Clock {
            Clock::from(*self.input).gate(ClockEnable::from(*self.en))
        }

        #[read(REG.V)]
        fn en_read(&self) -> u32 {
            u32::from(*self.en)
        }

        #[write(REG.V)]
        fn en_written(&mut self, req: FieldWrite<ClockGateReg, u32>) {
            *self.en = req.written() & 1 != 0;
        }
    }
}

/// The timer of the test models that start at 1 us: true from 1 us on.
pub(crate) fn from_one_us() -> impl Timeline<Value = bool> {
    Step::now(false).then_at(Instant::from_ps(1_000_000), true)
}

/// A model that loops without delay. At 1 us it pushes 3 into `tick`, and each item on `tock`
/// is counted and pushed back decremented while positive: wired to itself, a stream loop that ends, one sampling
/// (1 ps) per hop. Once on, its value output `q` is the inverse of its input `d`: wired to itself, it flips its
/// input at each sampling. The [`Mode`](loops::Mode) decides when it is on; a write to `REG` turns it on.
#[sim_regs_macro::model(regs = one_reg_regs)]
pub mod loops {
    use sim_periph::{Level, Sampled, State, Stream};

    /// When a [`Loops`] is on.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mode {
        /// Off until a write to `REG`; the timer starts only the stream loop.
        Events,
        /// The timer also turns it on.
        Oscillate,
        /// On from the start (a loop of the build's first evaluation) until the timer turns it off.
        OnAtStart,
    }

    impl Mode {
        /// Whether it starts on.
        const fn starts_on(self) -> bool {
            matches!(self, Self::OnAtStart)
        }
    }

    /// The loops' description.
    pub struct Loops {
        #[default(Mode::Events)]
        mode: Mode,
    }

    struct Model {
        #[default(self.mode.starts_on())]
        on: State<bool>,
        ticks: State<u32>,
        pub d: Sampled<Level>,
        pub tock: Sampled<Stream<u16>>,
        pub tick: Stream<u16>,
    }

    impl Model {
        /// The inverse of `d` while on.
        #[must_use]
        pub fn q(&self) -> Level {
            Level::from(*self.on && !self.d.is_high())
        }

        #[on(super::from_one_us())]
        fn arm(&mut self) {
            *self.on = *self.mode == Mode::Oscillate;
            self.tick.push(3);
        }

        #[on(tock)]
        fn tock(&mut self, items: &[u16]) {
            for &v in items {
                *self.ticks += 1;
                if v > 0 {
                    self.tick.push(v - 1);
                }
            }
        }

        #[read(REG.V)]
        fn on_read(&self) -> u32 {
            u32::from(*self.on)
        }

        #[write(REG.V)]
        fn on_written(&mut self) {
            *self.on = true;
        }
    }

    impl Model {
        /// The items `tock` took so far.
        pub(crate) fn ticks(&self) -> u32 {
            *self.ticks
        }

        /// The last sampled value of `d`.
        pub(crate) fn d_level(&self) -> Level {
            *self.d
        }
    }

    impl Loops {
        /// With the [`Mode`] `mode`.
        pub(crate) fn of(mode: Mode) -> Self {
            Self::builder().mode(mode).build()
        }
    }
}

/// A link of a chain of reactions, its output `q` follows its input `d`, or is high
/// from 1 us on for the [`Role::Source`](relay::Role) at the head of a chain. Logs the instants its input changed
/// (ps).
#[sim_regs_macro::model]
pub mod relay {
    use sim_periph::time::{Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{Instant, Level, Sampled, State};

    /// Where a [`Relay`] is in its chain.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Role {
        /// It follows its input.
        Link,
        /// The head of a chain: high from 1 us on.
        Source,
    }

    /// The relay's description.
    pub struct Relay {
        #[default(Role::Link)]
        role: Role,
    }

    struct Model {
        log: State<Vec<u64>>,
        pub d: Sampled<Level>,
        /// The instant of the last change of `d`.
        at: Stamp,
    }

    impl Model {
        /// `d`, or high from 1 us on at the head.
        #[must_use]
        pub fn q(&self) -> impl Timeline<Value = Level> {
            let d = *self.d;
            match *self.role {
                Role::Source => Step::now(d)
                    .then_at(Instant::from_ps(1_000_000), Level::High)
                    .left(),
                Role::Link => Step::now(d).right(),
            }
        }

        #[on(d)]
        fn d(&mut self) {
            self.at.record();
            self.log.push(self.at.expect("recorded").as_ps());
        }
    }

    impl Model {
        /// The instants `d` changed (ps).
        pub(crate) fn log(&self) -> &[u64] {
            &self.log
        }
    }

    impl Relay {
        /// The head of a chain.
        pub(crate) fn source() -> Self {
            Self::builder().role(Role::Source).build()
        }
    }
}

/// Logs (instant in ps, a, c) whenever one of its inputs changes.
#[sim_regs_macro::model]
pub mod watch {
    use sim_periph::time::Stamp;
    use sim_periph::{Level, Sampled, State};

    /// The watch's description.
    pub struct Watch {}

    struct Model {
        log: State<Vec<(u64, bool, bool)>>,
        pub a: Sampled<Level>,
        pub c: Sampled<Level>,
        /// The instant of the last change.
        at: Stamp,
    }

    impl Model {
        #[on(a)]
        fn a(&mut self) {
            self.saw();
        }

        #[on(c)]
        fn c(&mut self) {
            self.saw();
        }
    }

    impl Model {
        fn saw(&mut self) {
            self.at.record();
            let seen = (
                self.at.expect("recorded").as_ps(),
                self.a.is_high(),
                self.c.is_high(),
            );
            self.log.push(seen);
        }

        /// What it saw: (instant in ps, a, c).
        pub(crate) fn log(&self) -> &[(u64, bool, bool)] {
            &self.log
        }

        /// The last sampled value of `a`.
        pub(crate) fn a_level(&self) -> Level {
            *self.a
        }
    }
}

/// The registers of [`dma::Dma`], at the offsets of [`DMAC_SRC`] .. [`DMAC_UNPRIV`]: `PARAM[4]` (source,
/// destination, units, unit width), then the write-only `GO`, `DELAY`, and `UNPRIV`.
macro_rules! dma_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            PARAM[4] @ 0x00 stride 0x4 reset 0x0 { V @ 0:32 rw; }
            GO @ 0x10 reset 0x0 { V @ 0:32 rw; }
            DELAY @ 0x14 reset 0x0 { V @ 0:32 rw; }
            UNPRIV @ 0x18 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A DMA controller: copies `len` units of `width` bytes (0: a word) from `src` to `dst` through the bus
/// (until phase 5's transfer masters; privileged accesses unless `UNPRIV`), unit by unit, a read then a write,
/// at the instant of a write to `GO` or the written number of ns after a write to `DELAY`, and logs each copy:
/// (instant in ps, the first refused address or `None`). Its accesses claim to be a debugger's:
/// the machine makes them accesses of the DMA's own master, not a debugger's.
#[sim_regs_macro::model(regs = dma_regs, unmapped = Fault)]
pub mod dma {
    use sim_periph::model::Effects;
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{
        AccessKind, Bus, FieldWrite, Instant, MasterAccess, SimDuration, Size, State,
        access::NeutralAttrs,
    };
    use sim_types::Addr;

    use super::ns;

    /// The DMA controller's description.
    pub struct Dma {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        /// `src`, `dst`, `len`, `width`.
        params: State<[u32; 4]>,
        unprivileged: State<bool>,
        log: State<Vec<(u64, Option<u32>)>>,
        start: Stamp,
    }

    impl Model {
        /// The copy `GO` or `DELAY` started; logs the first refused address.
        #[on(Step::events(&self.start))]
        fn copy(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            let at = fx.instant();
            let refused = self.transfer(at, bus).err();
            self.log.push((at.as_ps(), refused));
        }

        #[read(PARAM[n].V)]
        fn param_read(&self, n: usize) -> u32 {
            self.params[n]
        }

        #[write(PARAM[n].V)]
        fn param_written(&mut self, req: FieldWrite<DmaParam, u32>, n: usize) {
            self.params[n] = req.written();
        }

        #[write(GO.V)]
        fn go_written(&mut self) {
            self.start.record_after(SimDuration::ZERO);
        }

        #[write(DELAY.V)]
        fn delay_written(&mut self, req: FieldWrite<DmaDelay, u32>) {
            self.start.record_after(ns(u64::from(req.written())));
        }

        #[write(UNPRIV.V)]
        fn unpriv_written(&mut self, req: FieldWrite<DmaUnpriv, u32>) {
            *self.unprivileged = req.written() & 1 != 0;
        }
    }

    impl Model {
        /// The units of the copy.
        pub(crate) fn len(&self) -> u32 {
            self.params[2]
        }

        /// Its copies: (instant in ps, the first refused address).
        pub(crate) fn log(&self) -> &[(u64, Option<u32>)] {
            &self.log
        }

        /// Its cells, for a fingerprint of the machine's state.
        pub(crate) fn cells(&self) -> String {
            let (params, unprivileged, start) = (*self.params, *self.unprivileged, *self.start);
            format!("{params:?} {unprivileged:?} {start:?} {:?}", *self.log)
        }

        /// The copy; the first refused address.
        #[expect(
            clippy::map_err_ignore,
            reason = "the test reports the refused address; the bus error's cause is not asserted"
        )]
        fn transfer(&self, now: Instant, bus: &mut dyn Bus) -> Result<(), u32> {
            let [src, dst, len, width] = *self.params;
            let (size, step) = match width {
                1 => (Size::Byte, 1),
                2 => (Size::Half, 2),
                _ => (Size::Word, 4),
            };
            let software = if *self.unprivileged {
                NeutralAttrs::UNPRIVILEGED
            } else {
                NeutralAttrs::PRIVILEGED
            };
            let attrs = NeutralAttrs {
                debug: true,
                kind: AccessKind::Data,
                ..software
            };
            let at = |a: u32| MasterAccess {
                addr: Addr::new(a),
                size,
                now,
                attrs,
            };
            for i in 0..len {
                let (src, dst) = (src + step * i, dst + step * i);
                let v = bus.on(()).read(at(src)).map_err(|_| src)?;
                bus.on(()).write(at(dst), v).map_err(|_| dst)?;
            }
            Ok(())
        }
    }
}

/// The registers of [`mailbox::Mailbox`]: 16 words, then the write-only `ACK`.
macro_rules! mailbox_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            WORD[16] @ 0x00 stride 0x4 reset 0x0 { V @ 0:32 rw; }
            ACK @ 0x40 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A mailbox of 16 words that log every access
/// ([`Seen`]); a write to a word raises `irq` until a write to `ACK`.
#[sim_regs_macro::model(regs = mailbox_regs, unmapped = Fault)]
pub mod mailbox {
    use sim_periph::access::{MasterPort, NeutralAttrs};
    use sim_periph::time::Stamp;
    use sim_periph::{Level, State};

    use super::Seen;

    /// The mailbox's description.
    pub struct Mailbox {}

    struct Model {
        words: State<[u32; 16]>,
        pending: State<bool>,
        log: State<Vec<Seen>>,
        /// The instant of the last access.
        at: Stamp,
    }

    impl Model {
        /// Raised by a write to a word, until a write to `ACK`.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.pending)
        }

        #[read(WORD[n])]
        fn word_read(&mut self, req: MailboxWordRequest, n: usize) -> u32 {
            self.saw((req.master(), req.attrs()), n, None);
            self.words[n]
        }

        #[write(WORD[n])]
        fn word_written(&mut self, req: MailboxWordWrite, n: usize) {
            let v = req.written().bits();
            self.saw((req.master(), req.attrs()), n, Some(v));
            self.words[n] = v;
            *self.pending = true;
        }

        #[write(ACK.V)]
        fn acked(&mut self) {
            *self.pending = false;
        }
    }

    impl Model {
        /// Logs the access of `master` to word `n` with `attrs`, writing `data`.
        fn saw(
            &mut self,
            (master, attrs): (MasterPort, &NeutralAttrs),
            n: usize,
            data: Option<u32>,
        ) {
            let offset = 4 * u32::try_from(n).unwrap_or(u32::MAX);
            self.at.record();
            let at = self.at.expect("recorded").as_ps();
            self.log
                .push((at, offset, data, master, attrs.is_privileged()));
        }

        /// The words.
        pub(crate) fn words(&self) -> [u32; 16] {
            *self.words
        }

        /// The accesses it saw.
        pub(crate) fn log(&self) -> &[Seen] {
            &self.log
        }

        /// Its cells, for a fingerprint of the machine's state.
        pub(crate) fn cells(&self) -> String {
            let (words, pending) = (*self.words, *self.pending);
            format!("{words:?} {pending:?} {:?}", *self.log)
        }
    }
}

/// The registers of [`block_copier::BlockCopier`].
macro_rules! block_copier_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SRC @ 0x0 reset 0x0 { V @ 0:32 rw; }
            DST @ 0x4 reset 0x0 { V @ 0:32 rw; }
            LEN @ 0x8 reset 0x0 { V @ 0:32 rw; }
            COUNT @ 0xC reset 0x0 { V @ 0:32 rw; }
            ACK @ 0x10 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A deferred writer that copies a block of bytes in one step
/// (`Bus::copy`; word by word if the bus refuses). A write of `LEN` (bytes) covers the block's source and destination
/// and records its end [`BLOCK_PS`] later; the catch-up due by then makes the copy. At the end it clears its grants
/// (a grant change: the machine flips the readers of its grant cell), counts the block, and raises `irq` until a
/// write of `ACK`.
#[sim_regs_macro::model(regs = block_copier_regs, unmapped = Fault)]
pub mod block_copier {
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{
        Bus, CatchUpRequest, Covered, Deferral, FieldWrite, Instant, Level, MasterAccess,
        SimDuration, Size, State, access::NeutralAttrs,
    };
    use sim_types::Addr;

    use super::BLOCK_PS;

    /// The block copier's description.
    pub struct BlockCopier {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        /// The current block is not copied yet.
        pending: State<bool>,
        /// The blocks ended so far, and those the bus copied in one step.
        blocks: State<u32>,
        made: State<u32>,
        raised: State<bool>,
        deferral: Deferral,
        /// The end of the current block.
        end: Stamp,
    }

    impl Model {
        /// Raised at a block's end, until a write of `ACK`.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.raised)
        }

        /// The block's end: its copy (if no catch-up made it), its grants cleared, the interrupt raised.
        #[on(Step::events(&self.end))]
        fn ended(&mut self, bus: &mut dyn Bus) {
            self.copy(bus);
            self.deferral.clear();
            *self.blocks += 1;
            *self.raised = true;
        }

        #[catch_up]
        fn catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {
            if self.due() <= req.now().instant() {
                self.copy(bus);
            }
        }

        /// Starts a block of the written number of bytes.
        #[write(LEN.V)]
        fn len_written(&mut self, req: FieldWrite<BlockCopierLen, u32>) {
            let v = req.written();
            *self.len.v = v;
            *self.pending = true;
            self.end.record_after(SimDuration::from_ps(BLOCK_PS));
            let (src, dst) = (*self.src.v, *self.dst.v);
            self.deferral.cover([
                Covered::source(src..src + v),
                Covered::destination(dst..dst + v),
            ]);
        }

        #[read(COUNT.V)]
        fn count_read(&self) -> u32 {
            *self.blocks
        }

        #[write(ACK.V)]
        fn acked(&mut self) {
            *self.raised = false;
        }
    }

    impl Model {
        /// The blocks ended so far.
        pub(crate) fn blocks(&self) -> u32 {
            *self.blocks
        }

        /// The blocks the bus copied in one step.
        pub(crate) fn made(&self) -> u32 {
            *self.made
        }

        /// The end of the current block.
        fn due(&self) -> Instant {
            self.end.unwrap_or(Instant::ZERO)
        }

        /// The current block's copy at its end, unless made.
        fn copy(&mut self, bus: &mut dyn Bus) {
            if !*self.pending {
                return;
            }
            *self.pending = false;
            let at = self.due();
            let (src, dst, len) = (*self.src.v, *self.dst.v, *self.len.v);
            if bus.on(()).copy(Addr::new(src), Addr::new(dst), len, at) {
                *self.made += 1;
                return;
            }
            for k in (0..len).step_by(4) {
                let word = |addr: u32| MasterAccess {
                    addr: Addr::new(addr + k),
                    size: Size::Word,
                    now: at,
                    attrs: NeutralAttrs::PRIVILEGED,
                };
                let value = bus.on(()).read(word(src)).unwrap_or(0xDEAD);
                bus.on(()).write(word(dst), value).unwrap_or(());
            }
        }
    }
}

/// The registers of [`copier::Copier`]: `SRC`, `DST`, `LEN` (a write starts the copy), and `COUNT` (the words
/// copied so far); a test model with the copier's window takes them too.
macro_rules! copier_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SRC @ 0x0 reset 0x0 { V @ 0:32 rw; }
            DST @ 0x4 reset 0x0 { V @ 0:32 rw; }
            LEN @ 0x8 reset 0x0 { V @ 0:32 rw; }
            COUNT @ 0xC reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// For a test model with the copier's window: `#[model(regs = crate::models::copier_regs)]`.
pub(crate) use copier_regs;

/// One word per 290 ns (29 cycles at 100 MHz, prime to the firmware loops): the beat of a [`copier::Copier`].
const COPIER_PERIOD_PS: u64 = 290_000;

/// The deferred test writer of `deferred.rs` (machine-description.md "Deferred writers"): once started at `t`,
/// copies word `i` of `len` from `src` to `dst` at `t + (i + 1) * COPIER_PERIOD_PS` (a read and a write, through
/// the bus until phase 5's transfer masters). A beat may be deferred if both its words lie in granted ranges
/// and it is not the last; `beat` runs at the first beat that may not (every beat without grants). It counts the
/// beats its trigger made (`events`), the catch-ups that made it exact (`exacts`: an instruction fetch, a tap),
/// and those that might make a run of beats in one step (`batched`).
#[sim_regs_macro::model(regs = crate::models::copier_regs, unmapped = Fault)]
pub mod copier {
    use sim_periph::model::Effects;
    use sim_periph::time::{Step, Timeline, TimelineExt};
    use sim_periph::{
        Bus, CatchUpRequest, Covered, Deferral, FieldWrite, Instant, MasterAccess, SimDuration,
        Size, State, access::NeutralAttrs,
    };
    use sim_types::Addr;

    use super::COPIER_PERIOD_PS;

    /// The copier's description.
    pub struct Copier {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        /// The instant the copy started.
        #[default(Instant::ZERO)]
        start: State<Instant>,
        /// The beat `beat` runs at, if any.
        planned: State<Option<u32>>,
        copied: State<u32>,
        events: State<u32>,
        exacts: State<u32>,
        batched: State<u32>,
        deferral: Deferral,
    }

    impl Model {
        #[on(self.beat_due())]
        fn beat(&mut self, bus: &mut dyn Bus) {
            *self.events += 1;
            if let Some(i) = *self.planned {
                self.copy(self.due(i), true, bus);
            }
            self.plan(*self.len.v);
        }

        #[catch_up]
        fn catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {
            *self.batched += u32::from(req.batch);
            let now = req.now().instant();
            self.copy(now, false, bus);
            if req.exact {
                *self.exacts += 1;
                self.deferral.clear();
                self.plan(*self.len.v);
            }
        }

        /// Starts the copy of the written number of words. The field takes `len` at the end of the register write
        /// (register-dsl.md), so the method plans with the written value.
        #[write(LEN.V)]
        fn len_written(&mut self, fx: &mut Effects, req: FieldWrite<CopierLen, u32>) {
            let len = req.written();
            *self.len.v = len;
            *self.copied = 0;
            *self.start = fx.instant();
            let (src, dst, bytes) = (*self.src.v, *self.dst.v, 4 * len);
            self.deferral.cover([
                Covered::source(src..src + bytes),
                Covered::destination(dst..dst + bytes),
            ]);
            self.plan(len);
        }

        #[read(COUNT.V)]
        fn count_read(&self) -> u32 {
            *self.copied
        }
    }

    impl Model {
        /// The words copied so far.
        pub(crate) fn copied(&self) -> u32 {
            *self.copied
        }

        /// The beats its trigger made.
        pub(crate) fn events(&self) -> u32 {
            *self.events
        }

        /// The catch-ups that made it exact.
        pub(crate) fn exacts(&self) -> u32 {
            *self.exacts
        }

        /// The catch-ups that might make a run of beats in one step.
        pub(crate) fn batched(&self) -> u32 {
            *self.batched
        }

        /// The ranges it covers.
        pub(crate) fn deferral(&self) -> &Deferral {
            &self.deferral
        }

        fn due(&self, i: u32) -> Instant {
            *self.start + SimDuration::from_ps(u64::from(i + 1) * COPIER_PERIOD_PS)
        }

        /// True from the planned beat on; never with none planned.
        fn beat_due(&self) -> impl Timeline<Value = bool> {
            match *self.planned {
                Some(i) => Step::now(false).then_at(self.due(i), true).left(),
                None => Step::now(false).right(),
            }
        }

        /// Whether beat `i` of a copy of `len` words may be deferred: both its words granted, and not the last.
        fn deferrable(&self, i: u32, len: u32) -> bool {
            let granted = |addr: u32, write| self.deferral.granted(addr + 4 * i, 4, write);
            i + 1 < len && granted(*self.src.v, false) && granted(*self.dst.v, true)
        }

        /// The beats due by `now`: every one, or (`!exact`) up to the first that may not be deferred.
        fn copy(&mut self, now: Instant, exact: bool, bus: &mut dyn Bus) {
            let len = *self.len.v;
            while *self.copied < len && self.due(*self.copied) <= now {
                let i = *self.copied;
                if !exact && !self.deferrable(i, len) {
                    return;
                }
                let at = |addr: u32| MasterAccess {
                    addr: Addr::new(addr + 4 * i),
                    size: Size::Word,
                    now: self.due(i),
                    attrs: NeutralAttrs::PRIVILEGED,
                };
                let word = bus.on(()).read(at(*self.src.v)).unwrap_or(0xDEAD);
                bus.on(()).write(at(*self.dst.v), word).unwrap_or(());
                *self.copied += 1;
            }
        }

        /// Plans `beat` for the first beat of a copy of `len` words that may not be deferred; an unchanged plan writes
        /// nothing.
        fn plan(&mut self, len: u32) {
            let next = (*self.copied..len).find(|&i| !self.deferrable(i, len));
            if *self.planned != next {
                *self.planned = next;
            }
        }
    }
}

/// The latch of `order.rs`: a flag that hardware sets at the instant `set` (if any) and a
/// write of 1 to `REG` clears (write 1 to clear); `REG` reads it. Each write records its instant in `cleared_at`.
#[sim_regs_macro::model(regs = one_reg_regs)]
pub mod latch {
    use sim_periph::time::{Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{FieldWrite, Instant, State};

    /// The latch's description.
    pub struct Latch {
        /// When hardware sets the flag, after `Instant::ZERO`.
        #[default(None)]
        set: Option<Instant>,
    }

    struct Model {
        flag: State<bool>,
        cleared_at: Stamp,
    }

    impl Model {
        /// True from the instant hardware sets the flag on.
        fn set_due(&self) -> impl Timeline<Value = bool> {
            match *self.set {
                Some(at) => Step::now(false).then_at(at, true).left(),
                None => Step::now(false).right(),
            }
        }

        #[on(self.set_due())]
        fn set(&mut self) {
            *self.flag = true;
        }

        #[read(REG.V)]
        fn flag_read(&self) -> u32 {
            u32::from(*self.flag)
        }

        #[write(REG.V)]
        fn clear(&mut self, req: FieldWrite<LatchReg, u32>) {
            if req.written() & 1 == 1 {
                *self.flag = false;
            }
            self.cleared_at.record();
        }
    }

    impl Model {
        /// The flag.
        pub(crate) fn flag(&self) -> bool {
            *self.flag
        }

        /// The instant of the last write.
        pub(crate) fn cleared_at(&self) -> Option<Instant> {
            *self.cleared_at
        }
    }

    impl Latch {
        /// Hardware sets the flag at `at`.
        pub(crate) fn set_at(at: Instant) -> Self {
            Self::builder().set(Some(at)).build()
        }
    }
}

/// The offset in a [`Toggle`](toggle::Toggle)'s 1 KiB of the store that toggles its cell: the last word, past the
/// registers of every model behind one.
pub(crate) const TOGGLE_AT: u32 = 0x3FC;

/// Acting middleware that passes every access but a store to offset [`TOGGLE_AT`] of its 0x400-byte window, which it
/// answers itself (the store goes no further) and which toggles its cell. Every pass reads that cell, so its answer
/// holds until the next toggle, and each toggle flips the places learned behind it, and only those.
#[sim_regs_macro::model]
pub mod toggle {
    use sim_periph::State;
    use sim_periph::access::{Kind, Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};

    /// The middleware's description.
    pub struct Toggle {}

    struct Model {
        on: State<bool>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            if req.addr() & 0x3FF == super::TOGGLE_AT && req.kind() == Kind::Write {
                *self.on = !*self.on;
                return Route::answer(Reply::ok(0));
            }
            // Every other answer reads the cell, so it holds until the next toggle.
            let _ = *self.on;
            Route::pass()
        }
    }
}

/// The widening bridge of `policies.rs` as acting middleware: it widens sub-word accesses to the aligned word with
/// the data in every lane (a read returns the addressed lanes), with a warning per access.
#[sim_regs_macro::model]
pub mod widening {
    use sim_periph::Size;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;
    use sim_regs_macro::ModelWarning;

    /// The warning of a [`Widening`] when it sees an access.
    #[derive(Debug, ModelWarning)]
    pub enum WideningWarning {
        /// It widened an access.
        Widened,
    }

    /// The bridge's description.
    pub struct Widening {}

    struct Model {}

    /// The data of `req` in every lane of the word.
    const fn replicated(req: &Request<Neutral>) -> u32 {
        match req.size() {
            Size::Byte => (req.data() & 0xFF) * 0x0101_0101,
            Size::Half => (req.data() & 0xFFFF) * 0x0001_0001,
            Size::Word => req.data(),
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            fx.warn(WideningWarning::Widened);
            let word = req
                .with_addr(req.addr() & !3)
                .with_size(Size::Word, u32::MAX)
                .with_data(replicated(req));
            Route::forward(word)
        }
    }
}

/// The front of `image_views.rs` that refuses every unprivileged access, as pure middleware: its request step reads the
/// attributes.
#[sim_regs_macro::model]
pub mod privileged {
    use sim_periph::BusError;
    use sim_periph::access::{Neutral, NeutralAttrs, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;

    /// The front's description.
    pub struct Privileged {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            if req.attrs().privilege == NeutralAttrs::PRIVILEGE {
                Route::pass()
            } else {
                Route::answer(Reply::err(BusError::Denied))
            }
        }
    }
}

/// The front of `image_views.rs` that passes every access after reading its security domain, as pure middleware.
#[sim_regs_macro::model]
pub mod secure {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The front's description.
    pub struct Secure {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            let _ = req.attrs().security;
            Route::pass()
        }
    }
}

/// The rules of the `#[model]` test models, each on a [`TestBoard`](crate::desc::TestBoard).
mod model_tests {
    use sim_machine::{Composite, EngineConfig, ImageKind, Machine, Memory, Recorder, Warned};
    use sim_periph::{Instant, Level, SimDuration, Warning};
    use sim_profile::Counter;

    use super::block_copier::BlockCopier;
    use super::clock_gate::ClockGate;
    use super::dma::Dma;
    use super::latch::Latch;
    use super::loops::{Loops, Mode};
    use super::mailbox::Mailbox;
    use super::privileged::Privileged;
    use super::relay::Relay;
    use super::secure::Secure;
    use super::watch::Watch;
    use super::widening::{Widening, WideningWarning};
    use super::{
        DMAC_DELAY, DMAC_DST, DMAC_GO, DMAC_LEN, DMAC_SRC, DMAC_UNPRIV, DMAC_WIDTH, SCRATCH,
        Script, Scripted,
    };
    use crate::desc::TestBoard;
    use crate::image_kinds::{Asm, modes, run};
    use crate::support::{DEV, DMAC, FLASH, MBOX, SRAM, SRAM_SIZE, testbed_with, us};

    /// The window of the [`ClockGate`] of [`view_loads`].
    const CLOCK_GATE: u32 = 0x4000_0800;

    /// A board with a core at 100 MHz, SRAM, and a probe following `script`; `parts` adds the models.
    fn board(script: Script, parts: impl FnOnce(&mut TestBoard)) -> (Machine, Vec<String>) {
        let (mut d, _) = TestBoard::clocked(100_000_000);
        d.memory("sram", SRAM, SRAM_SIZE, Memory::ram);
        let id = d.probe(Scripted::new(script));
        parts(&mut d);
        let mut m = d.build().unwrap();
        m.run_for(us(5)).unwrap();
        let seen = m.probe::<Scripted>(id).unwrap().events().into_iter();
        let seen = seen.map(str::to_owned).collect();
        (m, seen)
    }

    #[test]
    fn loops_loop_their_stream_and_oscillate_their_value() {
        let (mut d, _) = TestBoard::clocked(1_000_000);
        let events = d.mapped("events", Loops::default(), 0x4000_1000, 0x400);
        events.tick().to(events.tock());
        let flips = d.part("flips", Loops::of(Mode::Oscillate));
        flips.q().to(flips.d());
        let at_start = d.part("at_start", Loops::of(Mode::OnAtStart));
        let mut m = d.build().unwrap();
        let [events, flips, at_start] = [events, flips, at_start].map(|l| l.handle(&m));
        assert_eq!(m.model(at_start).q(), Level::High, "on from the start");
        m.run_for(us(1)).unwrap();
        let mut seen = vec![m.model(flips).d_level()];
        for _ in 0..3 {
            m.run_for(SimDuration::from_ps(1)).unwrap();
            seen.push(m.model(flips).d_level());
        }
        assert_eq!(seen, [Level::Low, Level::High, Level::Low, Level::High]);
        m.run_for(SimDuration::from_ps(2)).unwrap();
        assert_eq!(m.model(events).ticks(), 4, "3, 2, 1, 0");
        assert_eq!(m.model(at_start).q(), Level::Low, "the timer turned it off");
    }

    /// A source, a link, and a watch on both ends of the chain.
    #[derive(Composite)]
    struct Chain {
        a: Relay,
        b: Relay,
        watch: Watch,
    }

    #[test]
    fn a_relay_chain_takes_one_sampling_per_hop_and_the_watch_sees_both_ends() {
        let chain = Chain {
            a: Relay::source(),
            b: Relay::default(),
            watch: Watch::default(),
        };
        chain.a.q().to(chain.b.d());
        chain.a.q().to(chain.watch.a());
        chain.b.q().to(chain.watch.c());
        let (mut d, _) = TestBoard::clocked(1_000_000);
        d.add("chain", chain);
        let mut m = d.build().unwrap();
        m.run_for(us(2)).unwrap();
        let b = m.find::<Relay>("chain.b").unwrap();
        let watch = m.find::<Watch>("chain.watch").unwrap();
        assert_eq!(m.model(b).log(), [1_000_001]);
        assert_eq!(
            m.model(watch).log(),
            [(1_000_001, true, false), (1_000_002, true, true)]
        );
    }

    #[test]
    fn a_dma_copies_into_the_mailbox_which_raises_its_line_until_acked() {
        let script = Script {
            writes: vec![
                (SRAM, 0xABCD),
                (DMAC + DMAC_SRC, SRAM),
                (DMAC + DMAC_DST, MBOX + 4),
                (DMAC + DMAC_LEN, 1),
                (DMAC + DMAC_WIDTH, 0),
                (DMAC + DMAC_DELAY, 1000),
            ],
            wake: Some(Instant::from_ps(2_000_000)),
            wake_reads: vec![MBOX + 4],
            wake_writes: vec![(MBOX + 0x40, 1)],
            ..Script::default()
        };
        let mut handles = None;
        let (m, seen) = board(script, |d| {
            let dma = d.mapped("dma", Dma::default(), DMAC, 0x400);
            d.bus.input(dma.port(()));
            let mbox = d.mapped("mbox", Mailbox::default(), MBOX, 0x400);
            handles = Some((dma, mbox));
        });
        let (dma, mbox) = handles.unwrap();
        let (dma, mbox) = (m.model(dma.handle(&m)), m.model(mbox.handle(&m)));
        assert_eq!((dma.len(), dma.log()), (1, &[(1_000_000, None)][..]));
        assert_eq!(mbox.words()[1], 0xABCD);
        let master = mbox.log()[0].3;
        assert_eq!(mbox.log()[0], (1_000_000, 4, Some(0xABCD), master, true));
        assert_eq!(seen[2], "read Ok(abcd)");
        assert_eq!(mbox.irq(), Level::Low, "acked");
    }

    #[test]
    fn a_privileged_front_refuses_an_unprivileged_copy_and_a_secure_one_passes_it() {
        let script = Script {
            writes: vec![
                (DMAC + DMAC_UNPRIV, 1),
                (DMAC + DMAC_SRC, SRAM),
                (DMAC + DMAC_DST, 0x5000_0000),
                (DMAC + DMAC_LEN, 1),
                (DMAC + DMAC_DELAY, 1000),
            ],
            wake: Some(Instant::from_ps(2_000_000)),
            wake_writes: vec![(DMAC + DMAC_DST, 0x5001_0000), (DMAC + DMAC_GO, 1)],
            ..Script::default()
        };
        let mut handle = None;
        let (m, _) = board(script, |d| {
            let (privileged, secure) = (0x5000_0000, 0x5001_0000);
            let front = d.part("privileged_front", Privileged::default());
            let mailbox = ("privileged", Mailbox::default());
            d.behind(mailbox, privileged, 0x400, front.middleware());
            let front = d.part("secure_front", Secure::default());
            d.behind(
                ("secure", Mailbox::default()),
                secure,
                0x400,
                front.middleware(),
            );
            let dma = d.mapped("dma", Dma::default(), DMAC, 0x400);
            d.bus.input(dma.port(()));
            handle = Some(dma);
        });
        let dma = m.model(handle.unwrap().handle(&m));
        assert_eq!(
            dma.log(),
            [(1_000_000, Some(0x5000_0000)), (2_000_000, None)]
        );
    }

    #[test]
    fn a_block_copier_copies_its_block_in_one_step_at_its_end() {
        let script = Script {
            writes: vec![
                (SRAM, 0x1111),
                (SRAM + 4, 0x2222),
                (0x4000_3000, SRAM),
                (0x4000_3004, SRAM + 0x100),
                (0x4000_3008, 8),
            ],
            ..Script::default()
        };
        let mut handle = None;
        let (m, _) = board(script, |d| {
            let copier = d.mapped("blocks", BlockCopier::default(), 0x4000_3000, 0x400);
            d.bus.input(copier.port(()));
            handle = Some(copier);
        });
        let copier = m.model(handle.unwrap().handle(&m));
        assert_eq!(
            (copier.blocks(), copier.made(), copier.irq()),
            (1, 1, Level::High)
        );
        let mut dst_bytes = [0; 8];
        assert!(m.read_memory(SRAM + 0x100, &mut dst_bytes));
        assert_eq!(dst_bytes, [0x11, 0x11, 0, 0, 0x22, 0x22, 0, 0]);
    }

    #[test]
    fn a_latch_is_set_at_its_instant_and_a_write_of_one_clears_it() {
        let script = Script {
            wake: Some(Instant::from_ps(2_000_000)),
            wake_reads: vec![DEV],
            wake_writes: vec![(DEV, 1)],
            ..Script::default()
        };
        let mut handle = None;
        let (m, seen) = board(script, |d| {
            let latch = Latch::set_at(Instant::from_ps(1_000_000));
            handle = Some(d.mapped("latch", latch, DEV, 0x400));
        });
        let latch = m.model(handle.unwrap().handle(&m));
        assert_eq!(seen[2], "read Ok(1)", "set at 1 us");
        assert_eq!(
            (latch.flag(), latch.cleared_at()),
            (false, Some(Instant::from_ps(2_000_000)))
        );
    }

    #[test]
    fn a_widening_middleware_warns_per_access_up_to_the_warning_limit() {
        const ALIAS: u32 = 0x5000_0000;
        let script = Script {
            writes: vec![(ALIAS + SCRATCH, 0x12), (ALIAS + SCRATCH, 0x34)],
            ..Script::default()
        };
        let mut t = testbed_with(0, EngineConfig::default(), |d, parts| {
            let widening = d.part("widening", Widening::default());
            (d.bus.output(ALIAS..ALIAS + 0x400))
                .with(widening.middleware())
                .to(&*parts.dev);
            d.warning_limit(1);
            d.probe(Scripted::new(script));
        });
        let taken = t.m.take_warnings();
        let widened = Warned {
            time: Instant::ZERO,
            slot: t.m.find::<Widening>("widening").unwrap().slot(),
            warning: Warning::from(WideningWarning::Widened),
        };
        assert_eq!((taken.kept, taken.dropped), (vec![widened], 1));
        assert_eq!(
            t.device().scratch_word(),
            0x34,
            "both writes reached the device"
        );
    }

    /// The model calls of 200 loads of the clock gate's `REG` (a read view), with views of the register image off or
    /// on.
    fn view_loads(off: bool, mode: EngineConfig) -> u64 {
        let mut code = Asm::default();
        code.mov32(0, CLOCK_GATE).mov32(7, 200);
        let pass = code.here();
        code.ldr(1, 0, 0).dec(7).bne(pass);
        let (mut d, hclk) = TestBoard::clocked(100_000_000);
        d.jit(mode);
        d.profiler(Recorder::counting());
        if off {
            d.image_off(ImageKind::View);
        }
        d.memory("flash", FLASH, 0x2000, Memory::flash);
        let gate = d.mapped("gate", ClockGate::default(), CLOCK_GATE, 0x400);
        hclk.clock().to(gate.input());
        let mut m = d.build().unwrap();
        assert!(m.write_memory(FLASH, &code.image()));
        run(&mut m, 20_000);
        m.profiler().counts()[Counter::Mmio]
    }

    #[test]
    fn with_views_off_every_load_of_a_view_reaches_the_model() {
        for mode in modes() {
            assert_eq!(view_loads(true, mode), 200, "{mode:?}");
            assert!(
                view_loads(false, mode) < 100,
                "{mode:?}: a view served most"
            );
        }
    }
}
