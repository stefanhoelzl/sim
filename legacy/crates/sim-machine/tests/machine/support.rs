//! The test machine: a Cortex-M33 at 100 MHz (a fixed clock), 256 KiB flash at `0x0800_0000` with the test
//! firmware, 64 KiB SRAM at `0x2000_0000`, the test device at `0x4000_0000` (its interrupt on IRQ 0), a second
//! device at `0x4000_0400`, a reset controller on the core's SYSRESETREQ and a supply switched by the device; the
//! program to run in SRAM word 0.

use std::hash::{DefaultHasher, Hash, Hasher};

use sim_cortex_m::CortexM;
use sim_machine::{EngineConfig, Handle, Machine, Memory, ProbeId, Recorder};
use sim_periph::model::Description;
use sim_periph::{Power, SimDuration, Timeline};
use sim_periph_generic::{FixedClock, ResetController, Supply};

use crate::desc::{Held, TestBoard};
use crate::firmware::IMAGE;
use crate::models::{Script, Scripted, copier, device};

pub(crate) const FLASH: u32 = 0x0800_0000;
pub(crate) const SRAM: u32 = 0x2000_0000;
pub(crate) const SRAM_SIZE: u32 = 0x1_0000;
pub(crate) const DEV: u32 = 0x4000_0000;
pub(crate) const DEV2: u32 = 0x4000_0400;
/// Where the bus-master tests place their DMA controllers and the mailbox (IRQ 1); see `masters.rs`.
pub(crate) const DMAC: u32 = 0x4000_1000;
pub(crate) const DMAC2: u32 = 0x4000_1800;
pub(crate) const MBOX: u32 = 0x4000_1400;
/// Nanoseconds per cycle at 100 MHz.
pub(crate) const CYCLE_NS: u64 = 10;

/// SRAM words of the firmware.
pub(crate) const MODE: u32 = 0;
pub(crate) const IRQS: u32 = 4;
pub(crate) const IPSR_AT: u32 = 8;
pub(crate) const HFSR_AT: u32 = 12;
pub(crate) const CFSR_AT: u32 = 16;
pub(crate) const A: u32 = 20;
pub(crate) const B: u32 = 24;
pub(crate) const C: u32 = 28;
pub(crate) const LOOPS: u32 = 36;
pub(crate) const STACKED_PC: u32 = 44;
pub(crate) const BOOTS: u32 = 48;
pub(crate) const BFAR_AT: u32 = 52;
pub(crate) const TICKS: u32 = 60;
pub(crate) const D: u32 = 32;
pub(crate) const E: u32 = 64;
pub(crate) const F: u32 = 68;
pub(crate) const G: u32 = 72;

/// Programs of the firmware.
pub(crate) const BUSY: u32 = 1;
pub(crate) const CPSIE: u32 = 2;
pub(crate) const SEV: u32 = 3;
pub(crate) const SEMIHOST: u32 = 4;
pub(crate) const CCR: u32 = 5;
pub(crate) const IT: u32 = 6;
pub(crate) const WFI: u32 = 7;
pub(crate) const SVC: u32 = 8;
pub(crate) const FAULT: u32 = 9;
pub(crate) const PRIV: u32 = 10;
pub(crate) const ARMSTATE: u32 = 11;
pub(crate) const FLASH_STORE: u32 = 12;
pub(crate) const POWER: u32 = 13;
pub(crate) const SYSTICK: u32 = 14;
pub(crate) const WFI_MASKED: u32 = 15;
pub(crate) const STACK: u32 = 16;
pub(crate) const VTOR: u32 = 17;
pub(crate) const FETCH: u32 = 18;
pub(crate) const RAMCODE: u32 = 19;
pub(crate) const SEVONPEND: u32 = 20;
pub(crate) const DMA_WINDOW: u32 = 21;
pub(crate) const STACK_WINDOW: u32 = 22;
pub(crate) const WB_STOP: u32 = 23;
pub(crate) const STM_STOP: u32 = 24;
pub(crate) const CHAIN_STOP: u32 = 25;
pub(crate) const XPAGE: u32 = 26;
pub(crate) const EDGE_LOAD: u32 = 27;
pub(crate) const ADJACENT: u32 = 28;
pub(crate) const FLAGS: u32 = 29;
pub(crate) const TAP: u32 = 30;
pub(crate) const COPIER_TEST: u32 = 31;
pub(crate) const COPIER_CODE: u32 = 32;
pub(crate) const COPIER_POLL: u32 = 33;
pub(crate) const COPIER_SPIN: u32 = 34;
pub(crate) const COPIER_LOCKUP: u32 = 35;
pub(crate) const STM_REARM: u32 = 38;
pub(crate) const COPIER_ROUTED: u32 = 39;
pub(crate) const STKOF: u32 = 40;
pub(crate) const STKOF_ZERO: u32 = 41;
pub(crate) const FP_EXC: u32 = 42;
pub(crate) const FP_NOCP_USER: u32 = 43;
pub(crate) const FPSCR_PROGRAM: u32 = 44;
pub(crate) const BP: u32 = 45;
pub(crate) const LDR_STOP: u32 = 46;
pub(crate) const LDM_STOP: u32 = 47;
pub(crate) const ADJACENT_CODE: u32 = 48;
pub(crate) const BLOCK_COPY: u32 = 49;
pub(crate) const BP_GUEST: u32 = 50;

/// `AddWithCarry(x, y, carry_in)`: the result, carry out and signed overflow [DDI0553 rB.z §E2.1.20 p.1933].
pub(crate) fn add_with_carry(x: u32, y: u32, carry_in: bool) -> (u32, bool, bool) {
    let unsigned = u64::from(x) + u64::from(y) + u64::from(carry_in);
    let signed = i64::from(x.cast_signed()) + i64::from(y.cast_signed()) + i64::from(carry_in);
    let result = x.wrapping_add(y).wrapping_add(u32::from(carry_in));
    (
        result,
        unsigned > u64::from(u32::MAX),
        i32::try_from(signed).is_err(),
    )
}

/// `(result, APSR)` of a flag-setting `AddWithCarry` form: N, Z, C, V in bits 31..28.
pub(crate) fn nzcv(x: u32, y: u32, carry_in: bool) -> (u32, u32) {
    let (res, carry, overflow) = add_with_carry(x, y, carry_in);
    let flags = (res >> 31) << 31
        | u32::from(res == 0) << 30
        | u32::from(carry) << 29
        | u32::from(overflow) << 28;
    (res, flags)
}

/// Loads into `m`'s flash at [`FLASH`] a core program that spins and makes no access: the vector table (the stack
/// at the top of SRAM, the reset handler right after the table) and `b .` there.
pub(crate) fn load_spin(m: &mut Machine) {
    let image: Vec<u8> = [SRAM + SRAM_SIZE, FLASH + 9]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .chain([0xFE, 0xE7]) // b .
        .collect();
    assert!(m.write_memory(FLASH, &image));
}

pub(crate) fn us(n: u64) -> SimDuration {
    SimDuration::from_ns(n * 1000).unwrap()
}

pub(crate) fn ns(n: u64) -> SimDuration {
    SimDuration::from_ns(n).unwrap()
}

/// The test machine of `#[model]` descriptions: two [`device::Device`]s and the generic [`FixedClock`],
/// [`ResetController`], and [`Supply`].
pub(crate) struct Testbed {
    pub(crate) m: Machine,
    pub(crate) dev: Handle<device::Device>,
    pub(crate) dev2: Handle<device::Device>,
    pub(crate) hclk: Handle<FixedClock>,
    pub(crate) rc: Handle<ResetController>,
    pub(crate) vdd: Handle<Supply>,
}

/// The parts of the [`Testbed`] while it is described.
pub(crate) struct TestbedParts {
    pub(crate) dev: Held<device::Device>,
    /// The processor clock.
    pub(crate) hclk: Held<FixedClock>,
}

/// The [`Testbed`] running `program`, with `jit` options; `extra` adds probes or wiring.
pub(crate) fn testbed_with(
    program: u32,
    jit: EngineConfig,
    extra: impl FnOnce(&mut TestBoard, &TestbedParts),
) -> Testbed {
    let (mut d, hclk) = TestBoard::clocked(100_000_000);
    d.jit(jit);
    d.memory("flash", FLASH, 0x4_0000, Memory::flash);
    d.memory("sram", SRAM, SRAM_SIZE, Memory::ram);
    let dev = d.mapped("dev", device::Device::default(), DEV, 0x400);
    let dev2 = d.mapped("dev2", device::Device::default(), DEV2, 0x400);
    d.bus.input(dev.port(()));
    d.bus.input(dev2.port(()));
    let rc = d.part("rc", ResetController::builder().hold(ns(500)).build());
    let vdd = d.part("vdd", Supply::builder().initial(Power::On).build());
    dev.irq().to(d.cpu.irq(0));
    d.cpu.txev().to(dev.sev());
    d.cpu.sysresetreq().to(rc.request());
    d.cpu.sysresetreq().to(dev.reset_request());
    rc.sys_rst().to(d.cpu.reset());
    rc.sys_rst().to(dev.reset());
    dev.power_enable().to(vdd.enable());
    vdd.power().to(d.cpu.power());
    let parts = TestbedParts { dev, hclk };
    extra(&mut d, &parts);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, IMAGE));
    assert!(m.write_memory(SRAM + MODE, &program.to_le_bytes()));
    Testbed {
        dev: parts.dev.handle(&m),
        dev2: dev2.handle(&m),
        hclk: parts.hclk.handle(&m),
        rc: rc.handle(&m),
        vdd: vdd.handle(&m),
        m,
    }
}

/// The [`Testbed`] running `program` with `jit` options, built with a counting recorder (its counts are read).
pub(crate) fn counted_testbed(program: u32, jit: EngineConfig) -> Testbed {
    testbed_with(program, jit, |d, _| d.profiler(Recorder::counting()))
}

/// The [`Testbed`] running `program`.
pub(crate) fn testbed(program: u32) -> Testbed {
    testbed_with(program, EngineConfig::default(), |_, _| {})
}

impl Testbed {
    /// SRAM word at offset `off`.
    pub(crate) fn word(&self, off: u32) -> u32 {
        let mut b = [0; 4];
        assert!(self.m.read_memory(SRAM + off, &mut b));
        u32::from_le_bytes(b)
    }

    /// The model of `dev`.
    pub(crate) fn device(&self) -> &<device::Device as Description>::Model {
        self.m.model(self.dev)
    }

    /// What makes up the machine's state: the core (serde), the devices' cells, the outputs of the clock, the reset
    /// controller, and the supply (a `#[model]` model has no serde form), all of SRAM, the time, the CPU position.
    pub(crate) fn fingerprint(&self) -> String {
        let mut sram = vec![0; SRAM_SIZE as usize];
        assert!(self.m.read_memory(SRAM, &mut sram));
        let (rst, now) = (self.m.model(self.rc).sys_rst(), self.m.now());
        let models = [
            serde_json::to_string(self.m.core::<CortexM>().unwrap()).unwrap(),
            self.m.model(self.dev).cells(),
            self.m.model(self.dev2).cells(),
            format!("{:?}", self.m.model(self.hclk).clock()),
            format!("{:?}", (rst.value_at(now), rst.next_change(now))),
            format!("{:?}", self.m.model(self.vdd).power()),
        ];
        let mut hash = DefaultHasher::new();
        sram.hash(&mut hash);
        format!(
            "{} | sram {:x} | now {:?} | cpu {:?}",
            models.join(" | "),
            hash.finish(),
            self.m.now(),
            self.m.cpu_cycles()
        )
    }
}

/// Where the copier testbed places its [`copier::Copier`]s: the first, and a second that stays idle unless a probe
/// starts it.
pub(crate) const COPIER: u32 = 0x4000_2000;
pub(crate) const COPIER2: u32 = 0x4000_2400;
/// The copier's source in SRAM (`copier_test`, `copier_code`).
const COPIER_SOURCE: u32 = 0x8000;

/// The [`Testbed`] with two [`copier::Copier`]s and a [`Scripted`] probe: the copier testbed of `deferred.rs`.
pub(crate) struct CopierTestbed {
    pub(crate) t: Testbed,
    pub(crate) copier: Handle<copier::Copier>,
    pub(crate) probe: ProbeId,
}

/// The [`CopierTestbed`] running `program`, its probe following `script`; `fill` words written to SRAM before the
/// run, built with a counting recorder.
pub(crate) fn copier_testbed(program: u32, script: Script, fill: &[(u32, u32)]) -> CopierTestbed {
    copier_testbed_with(program, script, fill, Recorder::counting())
}

/// [`copier_testbed`] built with `recorder`.
pub(crate) fn copier_testbed_with(
    program: u32,
    script: Script,
    fill: &[(u32, u32)],
    recorder: Recorder,
) -> CopierTestbed {
    let mut parts = None;
    let mut t = testbed_with(program, EngineConfig::default(), |d, _| {
        d.profiler(recorder);
        let first = d.mapped("copier", copier::Copier::default(), COPIER, 0x400);
        let second = d.mapped("copier2", copier::Copier::default(), COPIER2, 0x400);
        d.bus.input(first.port(()));
        d.bus.input(second.port(()));
        parts = Some((first, d.probe(Scripted::new(script))));
    });
    for &(off, word) in fill {
        assert!(t.m.write_memory(SRAM + off, &word.to_le_bytes()));
    }
    let (copier, probe) = parts.unwrap();
    let copier = copier.handle(&t.m);
    CopierTestbed { t, copier, probe }
}

/// The source words of `copier_test`: word `k` = `0x5000_0000 + k`.
pub(crate) fn copier_source() -> Vec<(u32, u32)> {
    (0..64)
        .map(|k| (COPIER_SOURCE + 4 * k, 0x5000_0000 + k))
        .collect()
}

/// The [`Testbed`] running `program` with a [`Scripted`] probe following `script`; the probe's id.
pub(crate) fn scripted_testbed(program: u32, script: Script) -> (Testbed, ProbeId) {
    let mut id = None;
    let t = testbed_with(program, EngineConfig::default(), |d, _| {
        id = Some(d.probe(Scripted::new(script)));
    });
    (t, id.unwrap())
}

impl Testbed {
    /// What the probe `id` saw: its events without their times.
    pub(crate) fn seen(&self, id: ProbeId) -> Vec<String> {
        let probe = self.m.probe::<Scripted>(id).unwrap();
        probe.events().into_iter().map(str::to_owned).collect()
    }
}

/// The rules of the `#[model]` helpers: the testbed, the probe script, and each shared model.
mod model_tests {
    use sim_machine::{EngineConfig, Exit};
    use sim_periph::{Instant, Level};
    use sim_profile::Counter;

    use super::{
        A, BOOTS, COPIER_TEST, DEV, SEV, Testbed, copier_source, copier_testbed, counted_testbed,
        ns, scripted_testbed, testbed, us,
    };
    use crate::models::{
        ACK, ALARM, ALARM_AFTER, ATTRS, COPY, COUNT, DMA_DONE, DMA_DST, DMA_PERIOD, FIRE,
        FIRE_NEXT, FIRED, POWEROFF, RESET_OFF, RESET_ON, RESET_REQUEST, SCRATCH, SEV as SEV_CODE,
        STAMP, Script,
    };

    /// The codes of `t`'s device log, in order.
    fn codes(t: &Testbed) -> Vec<u8> {
        t.device().log().iter().map(|&(_, c)| c).collect()
    }

    #[test]
    fn the_testbed_runs_to_a_time_and_wires_the_cores_events_and_reset_to_the_device() {
        let mut t = testbed(SEV);
        assert_eq!(t.m.run_for(us(3)).unwrap(), Exit::TimeReached);
        assert_eq!(t.m.now(), Instant::from_ps(3_000_000));
        let codes = codes(&t);
        for code in [SEV_CODE, RESET_REQUEST, RESET_ON, RESET_OFF] {
            assert!(codes.contains(&code), "{code} in {codes:?}");
        }
        assert_eq!(t.word(BOOTS), 2, "the reset controller rebooted the core");
    }

    #[test]
    fn the_counted_testbed_counts_the_blocks_it_ran() {
        let mut t = counted_testbed(SEV, EngineConfig::default());
        t.m.run_for(us(1)).unwrap();
        assert!(t.m.profiler().counts()[Counter::Blocks] > 0);
    }

    #[test]
    fn equal_runs_have_equal_fingerprints_and_a_further_run_another() {
        let run = |n| {
            let mut t = testbed(SEV);
            t.m.run_for(us(n)).unwrap();
            t
        };
        let (a, b) = (run(2), run(2));
        assert_eq!(a.fingerprint(), b.fingerprint());
        assert_ne!(a.fingerprint(), run(3).fingerprint());
        assert_ne!(a.word(A), 0, "the program stamped its time");
    }

    #[test]
    fn a_script_reads_writes_and_wakes_in_its_order() {
        let script = Script {
            reads: vec![DEV + SCRATCH],
            writes: vec![(DEV + SCRATCH, 7)],
            wake: Some(Instant::from_ps(1_000_000)),
            wake_reads: vec![DEV + SCRATCH],
            wake_writes: vec![(DEV + SCRATCH, 9)],
            exit_on_wake: Some(3),
            ..Script::default()
        };
        let (mut t, id) = scripted_testbed(0, script);
        assert_eq!(t.m.run_for(us(5)).unwrap(), Exit::ProbeExit(3));
        assert_eq!(
            t.m.now(),
            Instant::from_ps(1_000_000),
            "the wake ended the run"
        );
        assert_eq!(
            t.seen(id),
            ["Attached", "read Ok(0)", "Wake", "read Ok(7)"],
            "the attach's read before its write, the wake's read after"
        );
        assert_eq!(t.device().scratch_word(), 9);
    }

    #[test]
    fn the_device_raises_its_alarm_line_and_an_ack_lowers_it() {
        let script = Script {
            writes: vec![(DEV + ALARM_AFTER, 1000)],
            wake: Some(Instant::from_ps(2_000_000)),
            wake_reads: vec![DEV + COUNT],
            wake_writes: vec![(DEV + ACK, 1)],
            ..Script::default()
        };
        let (mut t, id) = scripted_testbed(0, script);
        t.m.run_for(ns(1500)).unwrap();
        assert_eq!((t.device().irq(), t.device().alarms()), (Level::High, 1));
        assert_eq!(
            t.device().log()[0],
            (1_000_000, ALARM),
            "at the alarm's instant"
        );
        t.m.run_for(us(1)).unwrap();
        assert_eq!(t.device().irq(), Level::Low, "the ack lowered it");
        assert_eq!(t.seen(id)[2], "read Ok(1)", "COUNT reads the alarms");
    }

    #[test]
    fn the_device_copies_at_a_write_and_periodically() {
        let script = Script {
            writes: vec![(DEV + DMA_DST, 0x2000_3000)],
            wake: Some(Instant::from_ps(1_000_000)),
            wake_writes: vec![(DEV + COPY, 1), (DEV + DMA_PERIOD, 1000)],
            ..Script::default()
        };
        let (mut t, _) = scripted_testbed(0, script);
        t.m.run_for(ns(3500)).unwrap();
        let done: Vec<u64> = t
            .device()
            .log()
            .iter()
            .filter(|&&(_, c)| c == DMA_DONE)
            .map(|&(at, _)| at)
            .collect();
        assert_eq!(
            done,
            [1_000_000, 2_000_000, 3_000_000],
            "at the write, then every period"
        );
        assert_eq!(
            (t.device().dma_dst(), t.device().dma_period()),
            (Some(0x2000_3000), 1000)
        );
    }

    #[test]
    fn the_device_switches_its_power_off_for_the_written_time() {
        let script = Script {
            writes: vec![(DEV + POWEROFF, 500)],
            ..Script::default()
        };
        let (mut t, _) = scripted_testbed(0, script);
        assert!(t.device().powered_off());
        t.m.run_for(us(1)).unwrap();
        assert!(!t.device().powered_off(), "back on after 500 ns");
    }

    #[test]
    fn the_device_reads_its_attributes_its_time_and_a_read_with_an_effect() {
        let script = Script {
            reads: vec![DEV + ATTRS, DEV + FIRE + 4],
            wake: Some(Instant::from_ps(2_000_000)),
            wake_reads: vec![DEV + STAMP, DEV + FIRE],
            ..Script::default()
        };
        let (mut t, id) = scripted_testbed(0, script);
        t.m.run_for(us(3)).unwrap();
        assert_eq!(
            t.seen(id)[1..],
            [
                "read Ok(3)".to_owned(),
                format!("read Ok({FIRE_NEXT:x})"),
                "Wake".to_owned(),
                "read Ok(7d0)".to_owned(),
                format!("read Ok({FIRED:x})"),
            ],
            "a privileged debugger's read, the register after FIRE, 2000 ns, FIRE"
        );
        assert_eq!(t.device().alarms(), 1, "the read of FIRE started the alarm");
    }

    #[test]
    fn the_copier_defers_its_beats_in_granted_ranges_and_its_catch_ups_batch() {
        let mut c = copier_testbed(COPIER_TEST, Script::default(), &copier_source());
        c.t.m.run_for(ns(3 * 617)).unwrap();
        let copier = c.t.m.model(c.copier);
        assert!(
            (1..64).contains(&copier.copied()) && copier.deferral().any_granted(),
            "copying, its ranges granted"
        );
        for _ in 0..50 {
            c.t.m.run_for(ns(617)).unwrap();
        }
        let copier = c.t.m.model(c.copier);
        assert_eq!(copier.copied(), 64, "the copy is done");
        assert_eq!(
            (copier.events(), copier.exacts()),
            (2, 0),
            "the first beat (before the grant was known) and the last; no fetch made it exact"
        );
        assert!(
            copier.batched() > 0,
            "the machine asks the catch-ups to batch"
        );
        assert_eq!(c.t.seen(c.probe), ["Attached"]);
    }
}
