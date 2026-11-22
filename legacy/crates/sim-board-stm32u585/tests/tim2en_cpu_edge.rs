//! A core load of TIM2 at exactly the instant its gated line turns on or off
//! (crates/sim-periph-stm32/spec/rcc RCC-051-clock-enable-latency, RCC-052-clock-disable-latency,
//! RCC-119-gated-access-answer; decisions.md "The answer at the instant a line changes, per master"; instants.md "The
//! order of actions in one instant"): the core's access at an instant runs before the hardware's changes then, so a load at
//! the on instant still gets the gate's answer (0), and a load at the off instant still passes. The machine is the
//! RCC, the core, TIM2 and an SRAM on the 4 MHz reset clock tree (k = 250 ns, the core's cycle and the bus cycle).
//! The core loads one TIM2 register once and stores the value to the SRAM; a probe sets and clears `TIM2EN` and
//! configures TIM2 at exact instants (debugger accesses take the bus path of the core's). A calibration run finds
//! the load's instant from the reset-free storage of `ARR` (the probe writes a new value each cycle). Expected values
//! follow from RCC-051-clock-enable-latency, RCC-052-clock-disable-latency (line on 2 bus cycles after the set, off
//! 1 cycle after the clear), RCC-119-gated-access-answer (a gated read returns 0), the SVD reset value of `ARR`
//! (`0xFFFF_FFFF`) and crates/sim-periph-stm32/spec/tim TIM-022-cen-start-instant, TIM-023-prescaler-ticks,
//! TIM-028-cnt-read-instant, TIM-032-kernel-clock-off, never from running the model. A control 1 k earlier shows
//! each answer flips at the edge.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

mod u585_core;

use sim_board::CortexM33;
use sim_board_stm32u585::APB;
use sim_machine::{BuildOptions, Composite, Machine, Memory, MemoryBlock, ProbeId};
use sim_periph::{Instant, SimDuration};
use sim_periph_stm32::rcc::Rcc;
use sim_periph_stm32::tim::Tim;
use sim_periph_stm32::u585;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};
use u585_core::{Fabric, core, range};

const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;
const SRAM_SIZE: u32 = 0x1000;
const RCC: u32 = u585::RCC.base.get();
const TIM2: u32 = u585::TIM2.base.get();
const APB1ENR1: u32 = RCC + 0x09C;
const CR1: u32 = TIM2;
const EGR: u32 = TIM2 + 0x14;
const CNT: u32 = TIM2 + 0x24;
const PSC: u32 = TIM2 + 0x28;
const ARR: u32 = TIM2 + 0x2C;

/// The reset value of `TIM2_ARR` (SVD, RM0456 r7 §56.6.12).
const ARR_RESET: u32 = 0xFFFF_FFFF;

/// One core (= bus = kernel) cycle at the reset clock tree, in ps.
const K: u64 = 250_000;
/// The prescaler ratio P, one prescaler period, and the instant `TIM2EN` is first set.
const P: u32 = 3;
const PK: u64 = 3 * K;
const T_SET: u64 = 4 * K;

/// A probe access.
#[derive(Clone, Copy, Debug)]
enum Op {
    Write(u32, u32),
}

/// Makes its writes at their instants (ps, ascending).
#[derive(Debug, Default)]
struct Script {
    ops: Vec<(u64, Op)>,
}

impl Script {
    fn wake_after(&self, t: &mut dyn DebugAccess) {
        let now = t.now().as_ps();
        if let Some(&(at, _)) = self.ops.iter().find(|(at, _)| *at > now) {
            t.wake_at(Instant::from_ps(at));
        }
    }
}

impl Probe for Script {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => self.wake_after(t),
            DebugEvent::Wake => {
                let now = t.now().as_ps();
                for (_, Op::Write(a, v)) in self.ops.iter().filter(|(at, _)| *at == now) {
                    t.write(Addr::new(*a), &v.to_le_bytes()).unwrap();
                }
                self.wake_after(t);
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

/// The core clocked by the RCC (with its supply and the system reset controller), the RCC and TIM2 on their buses,
/// an SRAM for the loaded value.
#[derive(Composite)]
struct Bench {
    rcc: Rcc,
    core: CortexM33,
    tim2: Tim,
    flash: MemoryBlock,
    sram: MemoryBlock,
    fabric: Fabric,
}

/// The core's program: `r0` = TIM2, `r2` = SRAM, 60 NOPs (the probe configures TIM2 meanwhile), the load
/// `ldr r1, [r0, #offset]` of the TIM2 register at `addr`, `str r1, [r2]`, then `b .`. The load's encoding has the
/// same timing for every offset.
fn program(addr: u32) -> Vec<u8> {
    let entry = FLASH + 0x11;
    let ldr = 0x6801 | (u16::try_from((addr - TIM2) / 4).unwrap() << 6);
    let mut code: Vec<u16> = vec![0x2040, 0x0600, 0x2220, 0x0612]; // r0 = 0x4000_0000, r2 = 0x2000_0000
    code.extend([0xBF00; 60]);
    code.extend([ldr, 0x6011, 0xE7FE]); // ldr r1, [r0, #off]; str r1, [r2]; b .
    let vectors = [0x2001_0000, entry, entry, entry];
    let words = vectors.iter().flat_map(|w: &u32| w.to_le_bytes());
    words
        .chain(code.iter().flat_map(|h| h.to_le_bytes()))
        .collect()
}

/// Runs the program loading `addr` with the probe making `ops`, until `end` ps; the word the core stored.
fn run(addr: u32, mut ops: Vec<(u64, Op)>, end: u64) -> u32 {
    let rcc = Rcc::default();
    let core = core();
    let tim2 = Tim::default();
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let sram = MemoryBlock::new(Memory::ram(SRAM_SIZE));
    let fabric = Fabric::new(&core, (&flash, 0x1000), APB[0].clone(), |matrix, s_ahb| {
        matrix.output(range(u585::RCC)).to(&rcc).from([s_ahb]);
        matrix
            .output(SRAM..SRAM + SRAM_SIZE)
            .to(&sram)
            .from([s_ahb]);
    });
    (fabric.apb.output(range(u585::TIM2)))
        .with(rcc.tim2_bus())
        .to(&tim2);
    rcc.tim2_ker_ck().to(tim2.kernel_clock());
    rcc.hclk().to(core.cpu.processor_clock());
    rcc.systick_ref_ck().to(core.cpu.reference_clock());
    core.reset.sys_rst().to(rcc.reset());
    core.reset.sys_rst().to(tim2.reset());
    ops.sort_by_key(|(at, _)| *at);
    let mut options = BuildOptions::new();
    let _: ProbeId = options.probe(Script { ops });
    let bench = Bench {
        rcc,
        core,
        tim2,
        flash,
        sram,
        fabric,
    };
    let mut m = Machine::build_with(&bench, options).unwrap();
    assert!(m.write_memory(FLASH, &program(addr)));
    assert!(m.write_memory(SRAM, &0x5A5A_5A5A_u32.to_le_bytes()));
    m.run_for(SimDuration::from_ps(end)).unwrap();
    let mut b = [0; 4];
    assert!(m.read_memory(SRAM, &mut b));
    u32::from_le_bytes(b)
}

/// The instant of the core's load, on the cycle grid: with `TIM2EN` set at [`T_SET`], the probe writes `ARR` = n at
/// n k + 1 ps in one run and at n k - 1 ps in another. A load at j k reads j - 1 in the first and j in the second
/// (the probe's write at j k + 1 comes after it, the one at j k - 1 before); a load between two grid instants
/// would read the same value in both.
fn load_instant() -> u64 {
    let cycles: u64 = 200;
    let scan = |offset: i64| {
        let mut ops = vec![(T_SET, Op::Write(APB1ENR1, 1))];
        ops.extend((8..=cycles).map(|n| {
            let at = (n * K).checked_add_signed(offset).unwrap();
            (at, Op::Write(ARR, u32::try_from(n).unwrap()))
        }));
        run(ARR, ops, (cycles + 1) * K)
    };
    let (after, before) = (scan(1), scan(-1));
    assert_eq!(
        before,
        after + 1,
        "the calibration: the load lies on a cycle's instant"
    );
    u64::from(before) * K
}

/// The probe's configuration of a counting TIM2: `TIM2EN` at [`T_SET`], PSC = P - 1, ARR, UG at `cfg`, CEN at
/// `cfg` + 2 k; the counter is enabled at `cfg` + 3 k (TIM-022-cen-start-instant) and ticks every P k after that
/// (TIM-023-prescaler-ticks).
fn counting(cfg: u64) -> Vec<(u64, Op)> {
    vec![
        (T_SET, Op::Write(APB1ENR1, 1)),
        (cfg, Op::Write(PSC, P - 1)),
        (cfg, Op::Write(ARR, ARR_RESET)),
        (cfg, Op::Write(EGR, 1)),
        (cfg + 2 * K, Op::Write(CR1, 1)),
    ]
}

/// The instant the counter is enabled for the configuration [`counting`] at `cfg`.
const fn enabled(cfg: u64) -> u64 {
    cfg + 3 * K
}

/// A configuration instant from 8 k on whose counter, enabled at `e0`, is `K` into a prescaler period at `t`: no tick
/// falls on `t`, so the read at `t` has one value whatever the order at that instant (TIM-028-cnt-read-instant).
fn cfg_off_tick(t: u64) -> u64 {
    let base = 8 * K;
    let into = (t - enabled(base)) % PK;
    base + (into + PK - K) % PK
}

#[test]
fn rcc_051_a_core_load_at_the_on_instant_gets_the_gate_s_answer() {
    let l = load_instant();
    let end = l + 4 * K;
    let on_at = |t_on: u64| vec![(t_on - 2 * K, Op::Write(APB1ENR1, 1))];
    for (t_on, want, why) in [
        (
            l,
            0,
            "on at the load's instant: the load comes before the change",
        ),
        (l - K, ARR_RESET, "control: on 1 k before the load"),
    ] {
        let got = run(ARR, on_at(t_on), end);
        assert_eq!(
            got, want,
            "RCC-051-clock-enable-latency: ARR loaded at {l} ps, line on at {t_on} ps: {why}; expected {want:#x}, got {got:#x}"
        );
    }
    // A counted value held while the line is off: 2 ticks, then off K into a period; on again at `t_on`. The next tick
    // after the control's on instant falls at l + k (TIM-032-kernel-clock-off: the prescaler holds its phase).
    let e0 = enabled(8 * K);
    let t_off0 = e0 + 2 * PK + K;
    for (t_on, want, why) in [
        (
            l,
            0,
            "on at the load's instant: the load comes before the change",
        ),
        (l - K, 2, "control: on 1 k before the load, the count held"),
    ] {
        let mut ops = counting(8 * K);
        ops.extend([
            (t_off0 - K, Op::Write(APB1ENR1, 0)),
            (t_on - 2 * K, Op::Write(APB1ENR1, 1)),
        ]);
        let got = run(CNT, ops, end);
        assert_eq!(
            got, want,
            "RCC-051-clock-enable-latency: CNT loaded at {l} ps, line on at {t_on} ps: {why}; expected {want}, got {got}"
        );
    }
}

#[test]
fn rcc_052_a_core_load_at_the_off_instant_still_passes_the_gate() {
    let l = load_instant();
    let end = l + 4 * K;
    let off_at = |t_off: u64| {
        vec![
            (T_SET, Op::Write(APB1ENR1, 1)),
            (t_off - K, Op::Write(APB1ENR1, 0)),
        ]
    };
    for (t_off, want, why) in [
        (
            l,
            ARR_RESET,
            "off at the load's instant: the load comes before the change",
        ),
        (
            l - K,
            0,
            "control: off 1 k before the load (RCC-119-gated-access-answer)",
        ),
    ] {
        let got = run(ARR, off_at(t_off), end);
        assert_eq!(
            got, want,
            "RCC-052-clock-disable-latency: ARR loaded at {l} ps, line off at {t_off} ps: {why}; expected {want:#x}, got {got:#x}"
        );
    }
    let cfg = cfg_off_tick(l);
    let ticks = u32::try_from((l - enabled(cfg)) / PK).unwrap();
    for (t_off, want, why) in [
        (
            l,
            ticks,
            "off at the load's instant: the load comes before the change",
        ),
        (
            l - K,
            0,
            "control: off 1 k before the load (RCC-119-gated-access-answer)",
        ),
    ] {
        let mut ops = counting(cfg);
        ops.push((t_off - K, Op::Write(APB1ENR1, 0)));
        let got = run(CNT, ops, end);
        assert_eq!(
            got, want,
            "RCC-052-clock-disable-latency: CNT loaded at {l} ps, line off at {t_off} ps: {why}; expected {want}, got {got}"
        );
    }
}
