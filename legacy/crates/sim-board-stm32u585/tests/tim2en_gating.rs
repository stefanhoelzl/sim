//! Clearing and setting `RCC_APB1ENR1.TIM2EN` while TIM2 counts (A-clock-machine-tests, G3): the counter holds
//! while the gated clock is off, bus reads of TIM2 return 0 meanwhile (RCC-119-gated-access-answer), and the next update event after
//! the re-enable falls at an exactly computable instant. The machine is the bench's RCC and TIM2 on the 4 MHz
//! reset clock tree (k = 250 ns) with an idle core; a probe makes the accesses at exact instants (debugger accesses
//! take the same bus path with the same policies) and reads back. Expected instants follow from crates/sim-periph-stm32/spec/rcc
//! RCC-051-clock-enable-latency, RCC-052-clock-disable-latency (line on 2 bus cycles after the set, off 1 cycle after the clear) and crates/sim-periph-stm32/spec/tim TIM-022-cen-start-instant, TIM-023-prescaler-ticks, TIM-024-count-up-overflow/
//! TIM-028-cnt-read-instant, TIM-032-kernel-clock-off (counter enabled 1 k after CEN, one tick per P k, overflow after ARR + 1 ticks, hold while the clock
//! is off), never from running the model.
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
const RCC: u32 = u585::RCC.base.get();
const TIM2: u32 = u585::TIM2.base.get();
const APB1ENR1: u32 = RCC + 0x09C;
const CR1: u32 = TIM2;
const SR: u32 = TIM2 + 0x10;
const EGR: u32 = TIM2 + 0x14;
const CNT: u32 = TIM2 + 0x24;
const PSC: u32 = TIM2 + 0x28;
const ARR: u32 = TIM2 + 0x2C;

/// One kernel (= bus) cycle at the reset clock tree, in ps.
const K: u64 = 250_000;
/// The prescaler ratio P and the auto-reload value of the counter.
const P: u32 = 3;
const ARR_VALUE: u32 = 9;
/// One prescaler period.
const PK: u64 = 3 * K;

#[derive(Clone, Copy, Debug)]
enum Op {
    Write(u32, u32),
    Read(u32),
}

/// Makes its accesses at their instants (ps, ascending) and logs the reads: `(ps, address, value)`.
#[derive(Debug, Default)]
struct Timeline {
    ops: Vec<(u64, Op)>,
    reads: Vec<(u64, u32, u32)>,
}

impl Timeline {
    fn run(&mut self, op: Op, t: &mut dyn DebugAccess) {
        match op {
            Op::Write(a, v) => t.write(Addr::new(a), &v.to_le_bytes()).unwrap(),
            Op::Read(a) => {
                let mut b = [0; 4];
                t.read(Addr::new(a), &mut b).unwrap();
                self.reads.push((t.now().as_ps(), a, u32::from_le_bytes(b)));
            }
        }
    }

    fn wake_after(&self, t: &mut dyn DebugAccess) {
        let now = t.now().as_ps();
        if let Some(&(at, _)) = self.ops.iter().find(|(at, _)| *at > now) {
            t.wake_at(Instant::from_ps(at));
        }
    }
}

impl Probe for Timeline {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => self.wake_after(t),
            DebugEvent::Wake => {
                let now = t.now().as_ps();
                for (_, op) in self.ops.clone().into_iter().filter(|(at, _)| *at == now) {
                    self.run(op, t);
                }
                self.wake_after(t);
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

/// An idle core clocked by the RCC (with its supply and the system reset controller), the RCC and TIM2 on their
/// buses.
#[derive(Composite)]
struct Bench {
    rcc: Rcc,
    core: CortexM33,
    tim2: Tim,
    flash: MemoryBlock,
    fabric: Fabric,
}

/// An idle core (`b .`) clocked by the RCC, the RCC and TIM2 on their buses, the probe running `ops`.
fn machine(ops: Vec<(u64, Op)>) -> (Machine, ProbeId) {
    let rcc = Rcc::default();
    let core = core();
    let tim2 = Tim::default();
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let fabric = Fabric::new(&core, (&flash, 0x1000), APB[0].clone(), |matrix, s_ahb| {
        matrix.output(range(u585::RCC)).to(&rcc).from([s_ahb]);
    });
    (fabric.apb.output(range(u585::TIM2)))
        .with(rcc.tim2_bus())
        .to(&tim2);
    rcc.hclk().to(core.cpu.processor_clock());
    rcc.systick_ref_ck().to(core.cpu.reference_clock());
    rcc.tim2_ker_ck().to(tim2.kernel_clock());
    core.reset.sys_rst().to(rcc.reset());
    core.reset.sys_rst().to(tim2.reset());
    let mut options = BuildOptions::new();
    let probe = options.probe(Timeline {
        ops,
        reads: Vec::new(),
    });
    let bench = Bench {
        rcc,
        core,
        tim2,
        flash,
        fabric,
    };
    let mut m = Machine::build_with(&bench, options).unwrap();
    let entry = FLASH + 0x11;
    let mut image: Vec<u8> = [0x2001_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    image.extend(0xE7FE_u16.to_le_bytes()); // b .
    assert!(m.write_memory(FLASH, &image));
    (m, probe)
}

/// The scenario: TIM2EN set at `T_SET`, TIM2 configured at `T_CFG` (PSC = P - 1, ARR, UG, SR cleared) and
/// enabled by a CEN write at `T_CEN`, TIM2EN cleared at `t_clear` and set again at `T_RESET`.
const T_SET: u64 = 4 * K;
const T_CFG: u64 = 8 * K;
const T_CEN: u64 = 10 * K;
const T_RESET: u64 = 28 * K;

/// The instant the counter is enabled after the CEN write (TIM-022-cen-start-instant).
const E0: u64 = T_CEN + K;

/// The line off 1 cycle after the clear (RCC-052-clock-disable-latency), on again 2 cycles after the set (RCC-051-clock-enable-latency).
const OFF_AFTER: u64 = K;
const ON_AFTER: u64 = 2 * K;

/// Runs the scenario with the clear at `t_clear` and `reads` (instant, address); the values read.
fn scenario(t_clear: u64, reads: &[(u64, u32)]) -> Vec<(u64, u32, u32)> {
    let mut ops: Vec<(u64, Op)> = vec![
        (T_SET, Op::Write(APB1ENR1, 1)),
        (T_CFG, Op::Write(PSC, P - 1)),
        (T_CFG, Op::Write(ARR, ARR_VALUE)),
        (T_CFG, Op::Write(EGR, 1)),
        (T_CFG, Op::Write(SR, 0)),
        (T_CEN, Op::Write(CR1, 1)),
        (t_clear, Op::Write(APB1ENR1, 0)),
        (T_RESET, Op::Write(APB1ENR1, 1)),
    ];
    ops.extend(reads.iter().map(|&(at, a)| (at, Op::Read(a))));
    ops.sort_by_key(|(at, _)| *at);
    let end = ops.last().unwrap().0 + K;
    let (mut m, probe) = machine(ops);
    m.run_for(SimDuration::from_ps(end)).unwrap();
    m.probe::<Timeline>(probe).unwrap().reads.clone()
}

/// Message of the CNT reads while the line is off.
const OFF_READ: &str = "bus read while the line is off (RCC-119-gated-access-answer)";

/// What a read must return: `(instant ps, address, value, why)`.
type Expect = (u64, u32, u32, &'static str);

/// The reads and their values for a clear at `t_clear`. The RCC's gate in front of TIM2 follows the line: its change
/// is an action of the RCC at the change instant, and the probe's wakeup at that instant comes after the slots'
/// actions (instants.md "Concepts": the entries due at an instant fire one after the other; the machine's agenda
/// lists the probes after the slots), so a bus read at exactly the change instant sees the new state of the gate. The
/// kernel clock's change takes effect at the end of the instant (timelines.md "Details and edge cases": a clock
/// change takes effect at the commit of clocks), so a tick due at the instant the clock goes off still happens (the
/// clock before the change counts up to the end of that instant), and a read 1 ps after the line goes on sees it;
/// the prescaler holds its phase while the clock is off (timelines.md "One source per clock": a clock turned off
/// holds its count).
fn expectations(t_clear: u64) -> Vec<Expect> {
    let (t_off, t_on) = (t_clear + OFF_AFTER, T_RESET + ON_AFTER);
    let held_before = u32::try_from((t_off - 1 - E0) / PK).unwrap();
    let ticks = u32::try_from((t_off - E0) / PK).unwrap();
    let into = (t_off - E0) % PK;
    let next_tick = t_on + PK - into;
    let uev = next_tick + u64::from(ARR_VALUE - ticks) * PK;
    let mut all = first_enable_expectations();
    all.extend([
        (
            E0 + PK - 1,
            CNT,
            0,
            "no tick before E0 + P k (TIM-022-cen-start-instant)",
        ),
        (
            t_off - 1,
            CNT,
            held_before,
            "CNT just before the line is off",
        ),
        (
            t_off,
            CNT,
            0,
            "CNT at the instant the line goes off: the gate answers (RCC-052-clock-disable-latency)",
        ),
        (t_off + 1, CNT, 0, OFF_READ),
        (t_on - 1, CNT, 0, OFF_READ),
        (
            t_on,
            CNT,
            ticks,
            "CNT at the instant the line goes on: the gate passes it, the count held",
        ),
        (
            t_on + 1,
            CNT,
            ticks,
            "CNT held while the clock was off (TIM-032-kernel-clock-off)",
        ),
        (
            next_tick - 1,
            CNT,
            ticks,
            "no tick before the remaining cycles",
        ),
        (next_tick, CNT, ticks + 1, "the next tick"),
        (uev - 1, CNT, ARR_VALUE, "CNT before the overflow"),
        (uev - 1, SR, 0, "no UIF before the update event"),
        (
            uev,
            CNT,
            0,
            "CNT from the overflow tick (TIM-024-count-up-overflow)",
        ),
        (uev, SR, 1, "UIF from the update event"),
    ]);
    all
}

/// The reads around the first TIM2EN set: the line comes on 2 cycles after the write (RCC-051-clock-enable-latency).
fn first_enable_expectations() -> Vec<Expect> {
    vec![
        (
            T_SET + ON_AFTER - 1,
            ARR,
            0,
            "ARR before the line is on (RCC-119-gated-access-answer)",
        ),
        (
            T_SET + ON_AFTER,
            ARR,
            0xFFFF_FFFF,
            "ARR at the instant the line goes on: the gate passes it (RCC-051-clock-enable-latency)",
        ),
        (
            T_SET + ON_AFTER + 1,
            ARR,
            0xFFFF_FFFF,
            "ARR from the line on",
        ),
    ]
}

#[track_caller]
fn check(t_clear: u64) {
    let expected = expectations(t_clear);
    let reads: Vec<(u64, u32)> = expected.iter().map(|&(at, a, ..)| (at, a)).collect();
    let got = scenario(t_clear, &reads);
    for (&(at, addr, want, why), &(got_at, got_addr, value)) in expected.iter().zip(&got) {
        assert_eq!((at, addr), (got_at, got_addr), "the read order");
        assert_eq!(
            value, want,
            "{why}: read of {addr:#x} at {at} ps, the clear at {t_clear} ps"
        );
    }
    assert_eq!(expected.len(), got.len());
}

#[test]
fn tim2_holds_while_its_clock_is_off_and_the_next_update_event_is_exact() {
    // The line goes off 2 kernel cycles into a prescaler period of P = 3 (no tick at the change instant).
    check(E0 + 2 * PK + K);
}

#[test]
fn a_tick_due_at_the_instant_the_clock_goes_off_still_happens() {
    check(E0 + 2 * PK - OFF_AFTER);
}
