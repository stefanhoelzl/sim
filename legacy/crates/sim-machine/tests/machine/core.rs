//! The run loop with the Cortex-M33 core on the test firmware: reset, clocks, exits, exceptions and their
//! cycles, the block-end rule, translation configuration changes, sleep, faults, bus attributes, bus-clock
//! gating, power, DMA, counters, warnings.

use sim_cortex_m::{CoreWarning, CortexM};
use sim_machine::{EngineConfig, Exit, MachineError, Memory, Recorder};
use sim_periph::{Level, SimDuration, Warning};
use sim_profile::Counter;
use sim_types::{CoreModel, Instant, RunMode};

use crate::desc::{Held, TestBoard};
use crate::firmware::{AFTER_CPSIE, FAULT_LOOP, IDLE, IMAGE};
use crate::models::clock_gate::ClockGate;
use crate::models::device::Device;
use crate::models::loops::{Loops, Mode};
use crate::models::relay::Relay;
use crate::models::watch::Watch;
use crate::models::{
    ALARM, DMA_DONE, DMA_DST, DMA_FAULT, RESET_OFF, RESET_ON, RESET_REQUEST, SEV as SEV_EVENT,
    Script, Scripted,
};
use crate::support::*;

const IPSR_HARDFAULT: u32 = 3;
/// `HFSR.FORCED`; `CFSR`: `PRECISERR`, `BFARVALID`, `INVSTATE`, `DIVBYZERO` [DDI0553 rB.z §D1.2.7 p.1467]
/// [DDI0553 rB.z §D1.2.270 p.1897].
const FORCED: u32 = 1 << 30;
const PRECISERR: u32 = 1 << 9;
const BFARVALID: u32 = 1 << 15;
const INVSTATE: u32 = 1 << 17;
const DIVBYZERO: u32 = 1 << 25;
/// `CFSR`: `IBUSERR`, `STKERR` [DDI0553 rB.z §D1.2.7 p.1467-1469].
const IBUSERR: u32 = 1 << 8;
const STKERR: u32 = 1 << 12;
/// `NVIC_ISER0`.
const ISER0: u32 = 0xE000_E100;

fn pc(r: &Testbed) -> u32 {
    r.m.core::<CortexM>().unwrap().registers().r[15]
}

fn run(r: &mut Testbed, d: sim_periph::SimDuration) -> Exit {
    r.m.run_for(d).unwrap()
}

/// Events of the device's log as (ns, what).
fn log(r: &Testbed) -> Vec<(u64, u8)> {
    r.device()
        .log()
        .iter()
        .map(|&(ps, e)| (ps / 1000, e))
        .collect()
}

#[test]
fn the_reset_sequence_reads_the_vector_table_at_release() {
    let mut r = testbed(0);
    assert_eq!(run(&mut r, us(1)), Exit::TimeReached);
    assert_eq!(pc(&r), IDLE, "the reset handler ran the idle program");
    assert_eq!(
        r.m.core::<CortexM>().unwrap().registers().r[13],
        0x2001_0000
    );
    assert_eq!((r.word(BOOTS), r.m.now()), (1, Instant::from_ps(1_000_000)));

    // A system reset: while the core is held in reset, the reset vector changes; the release reads it.
    let mut r = testbed(SEV);
    while r.m.core::<CortexM>().unwrap().model().run_mode() != RunMode::Off {
        run(&mut r, ns(10));
    }
    assert!(r.m.write_memory(FLASH + 4, &(FAULT_LOOP | 1).to_le_bytes()));
    run(&mut r, us(1));
    assert_eq!(
        (pc(&r), r.word(BOOTS)),
        (FAULT_LOOP, 1),
        "booted from the new vector"
    );
}

#[test]
fn nothing_executes_and_no_interrupt_is_taken_while_the_processor_clock_is_off() {
    let mut d = TestBoard::new();
    let hclk = d.clock("hclk", 100_000_000);
    let gate = d.mapped("gate", ClockGate::default(), 0x4000_0800, 0x400);
    gate.out().to(d.cpu.processor_clock());
    d.memory("flash", FLASH, 0x4_0000, Memory::flash);
    d.memory("sram", SRAM, SRAM_SIZE, Memory::ram);
    let dev = d.mapped("dev", Device::default(), DEV, 0x400);
    d.bus.input(dev.port(()));
    hclk.clock().to(gate.input());
    dev.irq().to(d.cpu.irq(0));
    let script = Script {
        writes: vec![(ISER0, 1), (DEV + 4, 100)],
        wake: Some(Instant::from_ps(3_000_000)),
        wake_writes: vec![(0x4000_0800, 1)],
        ..Script::default()
    };
    d.probe(Scripted::new(script));
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, IMAGE));
    m.run_for(us(2)).unwrap();
    assert_eq!(
        m.model(dev.handle(&m)).log(),
        [(100_000, ALARM)],
        "the interrupt line is high"
    );
    assert_eq!(m.cpu_cycles().get(), 0, "no cycle executed");
    assert_eq!(
        m.core::<CortexM>().unwrap().registers().r[15],
        0,
        "the reset sequence and the interrupt wait for the clock"
    );
    m.run_for(us(2)).unwrap();
    assert!(m.cpu_cycles().get() > 0, "running since the gate opened");
    let mut boots = [0; 4];
    assert!(m.read_memory(SRAM + BOOTS, &mut boots));
    assert_eq!(u32::from_le_bytes(boots), 1);
}

#[test]
fn cpsie_with_an_interrupt_pending_takes_it_after_that_instruction() {
    let mut r = testbed(CPSIE);
    run(&mut r, us(2));
    assert_eq!(r.word(IRQS), 1);
    assert_eq!(
        r.word(STACKED_PC),
        AFTER_CPSIE,
        "the return address is the next instruction"
    );
}

#[test]
fn sev_and_sysresetreq_outputs_carry_their_access_time() {
    let mut r = testbed(SEV);
    run(&mut r, us(3));
    let (t1, t3, tc) = (
        u64::from(r.word(A)),
        u64::from(r.word(B)),
        u64::from(r.word(C)),
    );
    assert_eq!(t3 - t1, 3 * CYCLE_NS, "LDR and SEV between the stamps");
    let at = |what| log(&r).iter().find(|&&(_, e)| e == what).map(|&(t, _)| t);
    assert_eq!(
        at(SEV_EVENT),
        Some(t1 + 2 * CYCLE_NS),
        "SEV starts after the LDR"
    );
    let write = tc + 4 * CYCLE_NS;
    assert_eq!(
        at(RESET_REQUEST),
        Some(write),
        "the AIRCR write starts after LDR and STR"
    );
    assert_eq!(
        at(RESET_ON),
        Some(write),
        "the reset controller asserts at once"
    );
    assert_eq!(
        at(RESET_OFF),
        Some(write + 500),
        "and holds the line for 500 ns"
    );
    assert_eq!((r.word(BOOTS), pc(&r)), (2, IDLE), "rebooted into idle");
}

#[test]
fn exception_entry_and_return_cycles_advance_time() {
    let mut r = testbed(SVC);
    run(&mut r, us(2));
    let (a, b, c) = (
        u64::from(r.word(A)),
        u64::from(r.word(B)),
        u64::from(r.word(C)),
    );
    assert_eq!(b - a, 3 * CYCLE_NS, "LDR 2 + NOP 1");
    assert_eq!(
        c - b,
        (2 + 1 + 12 + 3 + 10) * CYCLE_NS,
        "LDR 2, SVC 1, entry 12, BX LR 3, return 10"
    );
}

#[test]
fn a_ccr_write_ends_the_run_and_the_next_run_flushes() {
    let mut r = counted_testbed(CCR, EngineConfig::default());
    run(&mut r, us(2));
    assert_eq!(
        r.m.profiler().counts()[Counter::Flushes],
        1,
        "DIV_0_TRP changed the translation configuration"
    );
    assert_eq!(r.word(IPSR_AT), IPSR_HARDFAULT);
    assert_eq!(
        r.word(CFSR_AT) & DIVBYZERO,
        DIVBYZERO,
        "the division trapped"
    );
    assert_eq!(r.word(HFSR_AT) & FORCED, FORCED);
}

#[test]
fn a_branch_to_arm_state_ends_the_run_and_the_next_run_flushes() {
    let mut r = counted_testbed(ARMSTATE, EngineConfig::default());
    run(&mut r, us(2));
    assert_eq!(
        r.m.profiler().counts()[Counter::Flushes],
        2,
        "EPSR.T is part of the translation configuration: into Arm state, back with the HardFault entry"
    );
    assert_eq!(r.word(CFSR_AT) & INVSTATE, INVSTATE);
    assert_eq!(r.word(IPSR_AT), IPSR_HARDFAULT);
}

#[test]
fn an_exception_return_into_an_it_block_continues_it_without_a_flush() {
    let mut r = counted_testbed(IT, EngineConfig::default());
    run(&mut r, us(2));
    assert_eq!(r.word(IRQS), 1, "taken inside the IT block");
    assert_eq!(
        r.word(STACKED_PC),
        crate::firmware::IT_LOOP - 0x12,
        "after the alarm write"
    );
    assert_eq!(
        (r.word(A), r.word(B)),
        (7, 8),
        "both IT blocks executed as written"
    );
    assert_eq!(
        r.m.profiler().counts()[Counter::Flushes],
        0,
        "ITSTATE is a block entry state, not a configuration"
    );
}

#[test]
fn wfi_sleeps_until_the_next_event() {
    // A counting recorder counts chained blocks too: a chaining busy loop would not go uncounted.
    let mut r = counted_testbed(WFI, EngineConfig::default());
    run(&mut r, us(19));
    assert!(
        r.m.profiler().counts()[Counter::Blocks] < 20,
        "no busy waiting: {:?}",
        r.m.profiler().counts()
    );
    assert_eq!(
        r.m.core::<CortexM>().unwrap().model().run_mode(),
        RunMode::Sleeping(sim_types::WaitFor::Interrupt)
    );
    run(&mut r, us(2));
    let woken = u64::from(r.word(A));
    assert!(
        (20_000..21_000).contains(&woken),
        "woken by the alarm at 20 us: {woken}"
    );
}

#[test]
fn unmapped_loads_and_flash_stores_are_bus_faults() {
    for (program, addr) in [(FAULT, 0x6000_0000), (FLASH_STORE, FLASH)] {
        let mut r = testbed(program);
        run(&mut r, us(2));
        assert_eq!(r.word(IPSR_AT), IPSR_HARDFAULT);
        let cfsr = r.word(CFSR_AT);
        assert_eq!(cfsr & (PRECISERR | BFARVALID), PRECISERR | BFARVALID);
        assert_eq!(r.word(BFAR_AT), addr);
    }
}

#[test]
fn cpu_accesses_carry_the_cores_privilege() {
    let mut r = testbed(PRIV);
    run(&mut r, us(2));
    assert_eq!(
        (r.word(A), r.word(C), r.word(B)),
        (1, 0, 0),
        "privileged, LDRT unprivileged, then unprivileged"
    );
}

#[test]
fn power_off_holds_the_core_off_and_power_on_boots_it_again() {
    let mut r = testbed(POWER);
    run(&mut r, us(2));
    assert_eq!(
        r.m.core::<CortexM>().unwrap().model().run_mode(),
        RunMode::Off
    );
    let loops = r.word(LOOPS);
    run(&mut r, us(2));
    assert_eq!(r.word(LOOPS), loops, "nothing executes while off");
    run(&mut r, us(4));
    assert_eq!((r.word(BOOTS), pc(&r)), (2, IDLE), "a cold boot into idle");
    assert!(!r.device().powered_off());
}

#[test]
fn a_dma_started_by_a_timer_copies_memory() {
    let mut r = testbed(BUSY);
    run(&mut r, us(3));
    let done: Vec<u64> = log(&r)
        .iter()
        .filter(|&&(_, e)| e == DMA_DONE)
        .map(|&(t, _)| t)
        .collect();
    assert_eq!(done.len(), 3, "every 700 ns: {done:?}");
    assert!(done.windows(2).all(|w| w[1] - w[0] == 700));
    let mut src = [0; 64];
    assert!(r.m.read_memory(crate::models::DST, &mut src));
    assert!(src.iter().any(|&b| b != 0), "copied the busy loop's data");
    assert_eq!(r.word(IRQS), 3, "an interrupt 500 ns after each handler");
}

#[test]
fn a_dma_to_flash_or_nowhere_fails() {
    for dst in [FLASH, 0x6000_0000, DEV] {
        let mut r = testbed_with(BUSY, EngineConfig::default(), |d, _| {
            let script = Script {
                writes: vec![(DEV + DMA_DST, dst)],
                ..Script::default()
            };
            d.probe(Scripted::new(script));
        });
        run(&mut r, us(1));
        assert_eq!(log(&r).iter().filter(|&&(_, e)| e == DMA_FAULT).count(), 1);
    }
}

/// An exit request (the alarm write) ends the block after its instruction with that instruction's register
/// writes done: the base writeback the next instruction overwrites unread is in the stacked r0.
#[test]
fn exit_requests_keep_the_writeback_the_next_instruction_overwrites() {
    let mut r = testbed(WB_STOP);
    run(&mut r, us(2));
    assert_eq!(r.word(IRQS), 1);
    assert_eq!(r.word(STACKED_PC), crate::firmware::WB_STOP_NEXT);
    assert_eq!(r.word(D), DEV + 8, "stacked r0: the written-back base");
}

/// An exit request by an STM's first store: the later stores and the writeback complete before the
/// interrupt.
#[test]
fn exit_requests_complete_the_rest_of_a_multi_access_instruction() {
    let mut r = testbed(STM_STOP);
    run(&mut r, us(2));
    assert_eq!(r.word(IRQS), 1);
    assert_eq!(r.word(STACKED_PC), crate::firmware::STM_STOP_NEXT);
    assert_eq!(r.word(D), DEV + 16, "stacked r0: the written-back base");
    assert_eq!(r.device().dma_period(), 1_000_000, "the third store");
}

/// An exit request by a load (a device read with an effect: it starts the alarm) ends the block after its
/// instruction with the loaded value in the register: the stacked r0 is the value read (tail-less Stop: the
/// interpreter completes the load with the result its slow path left).
#[test]
fn exit_requests_by_a_load_keep_the_loaded_value() {
    let mut r = testbed(LDR_STOP);
    run(&mut r, us(2));
    assert_eq!(r.word(IRQS), 1);
    assert_eq!(r.word(STACKED_PC), crate::firmware::LDR_STOP_NEXT);
    assert_eq!(
        r.word(D),
        crate::models::FIRED,
        "stacked r0: the loaded value"
    );
}

/// An exit request by an LDM's first load: r0 gets that load's value and the second load completes before the
/// interrupt.
#[test]
fn exit_requests_by_a_multi_load_complete_it_with_the_loaded_values() {
    let mut r = testbed(LDM_STOP);
    run(&mut r, us(2));
    assert_eq!(r.word(IRQS), 1);
    assert_eq!(r.word(STACKED_PC), crate::firmware::LDM_STOP_NEXT);
    assert_eq!(
        r.word(D),
        crate::models::FIRED,
        "stacked r0: the first load's value"
    );
    assert_eq!(r.word(A), crate::models::FIRE_NEXT, "r1: the second load");
}

/// An exit request by the last instruction of a block (CPSIE with the interrupt pending) returns to the
/// dispatcher instead of chaining into the linked successor (CPSID), so the interrupt is taken there.
#[test]
fn exit_requests_in_a_blocks_last_instruction_do_not_chain() {
    let mut r = testbed(CHAIN_STOP);
    run(&mut r, us(2));
    assert_eq!(r.word(IRQS), 1);
    assert_eq!(r.word(STACKED_PC), crate::firmware::CHAIN_STOP_TARGET);
    assert_eq!(r.word(A), 2, "both passes ran");
}

#[test]
fn the_machine_counts_its_dispatches() {
    let mut r = counted_testbed(BUSY, EngineConfig::default());
    run(&mut r, us(3));
    let c = r.m.profiler().counts();
    let positive = [
        Counter::Deliveries,
        Counter::Mmio,
        Counter::Timers,
        Counter::Blocks,
    ];
    assert!(positive.iter().all(|&k| c[k] > 0), "{c:?}");
    assert!(
        c[Counter::Translations] > 0 && c[Counter::HelperCalls] == 0,
        "{c:?}"
    );
}

#[test]
fn model_warnings_and_undriven_inputs_are_reported() {
    let mut r = testbed_with(BUSY, EngineConfig::default(), |d, p| {
        p.dev.irq().to(d.cpu.irq(300));
    });
    run(&mut r, us(1));
    let warned = r.m.take_warnings().kept;
    assert!(warned.iter().all(|w| w.slot.index() == 0));
    assert_eq!(
        warned.first().map(|w| w.warning),
        Some(Warning::from(CoreWarning::IrqLineBeyondLines))
    );
    assert_eq!(r.m.take_warnings().kept, []);
    let undriven: Vec<(&str, &str)> =
        r.m.unconnected()
            .iter()
            .map(|(m, p)| (m.as_str(), *p))
            .collect();
    assert_eq!(
        undriven,
        [
            ("cpu", "reference_clock"),
            ("cpu", "rxev"),
            ("dev2", "sev"),
            ("dev2", "reset_request"),
            ("dev2", "reset")
        ]
    );
}

/// `MPU_CTRL`: setting `ENABLE` makes the core warn that regions are not enforced.
const MPU_CTRL: u32 = 0xE000_ED94;

/// A warning of a core handler that changes nothing else (the debugger sets `MPU_CTRL.ENABLE`) is stamped with
/// its instant.
#[test]
fn a_core_handler_warning_is_stamped_with_its_instant_when_clean_instants_are_skipped() {
    let warned = || {
        let mut r = testbed_with(BUSY, EngineConfig::default(), |b, _| {
            let script = Script {
                writes: vec![(MPU_CTRL, 1)],
                ..Script::default()
            };
            b.probe(Scripted::new(script));
        });
        run(&mut r, us(1));
        (r.m.take_warnings(), r.fingerprint())
    };
    let (taken, _) = warned();
    let warnings = &taken.kept;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].slot.index(), 0, "the core's");
    assert_eq!(
        warnings[0].warning,
        Warning::from(CoreWarning::MpuNotEnforced)
    );
}

/// An inverter wired to its own input without delay flips its input once per instant (model.md "The order of
/// actions in one instant": a change reaches a sampled input at its next sampling, 1 ps later), with no round
/// bound: time advances.
#[test]
fn a_state_loop_without_delay_flips_once_per_instant() {
    let mut r = testbed_with(0, EngineConfig::default(), |d, _| {
        let loops = model_loops(d, Mode::Oscillate);
        loops.q().to(loops.d());
    });
    let loops = r.m.find::<Loops>("loops").unwrap();
    r.m.run_for(us(1)).unwrap();
    let mut seen = vec![r.m.model(loops).d_level()];
    for _ in 0..3 {
        r.m.run_for(SimDuration::from_ps(1)).unwrap();
        seen.push(r.m.model(loops).d_level());
    }
    assert_eq!(
        seen,
        [Level::Low, Level::High, Level::Low, Level::High],
        "on at 1 us, its input sampled 1 ps later, then one flip per picosecond"
    );
}

/// A loop of a model's start value through its own input builds (ports.md "The start"): its input joins `q`
/// evaluated with `d` at its default (low), so `d` is high after the build; the join's sampling 1 ps later takes low,
/// and `d` flips at each sampling (until the timer turns the loop off at 1 us); also with a counting recorder.
#[test]
fn a_reset_time_loop_builds_and_flips_at_each_sampling() {
    for counting in [false, true] {
        let mut d = minimal();
        if counting {
            d.profiler(sim_machine::Recorder::counting());
        }
        let loops = model_loops(&mut d, Mode::OnAtStart);
        loops.q().to(loops.d());
        let mut m = d.build().unwrap();
        let h = m.find::<Loops>("loops").unwrap();
        let mut seen = vec![m.model(h).d_level()];
        for _ in 0..3 {
            m.run_for(SimDuration::from_ps(1)).unwrap();
            seen.push(m.model(h).d_level());
        }
        assert_eq!(seen, [Level::High, Level::Low, Level::High, Level::Low]);
    }
}

/// What [`chain`] observed: the watcher's log, the relays' logs, the commit phases.
type Observed = (Vec<(u64, bool, bool)>, Vec<Vec<u64>>, u64);

/// A chain a → b → c of state reactions, watched at both ends, with its models registered in `order`:
/// the watcher's log, the relays' logs and the commit phases from the instant at 1 us on.
fn chain(order: [usize; 3]) -> Observed {
    let mut d = minimal();
    let mut parts = [None, None, None];
    for i in order {
        let relay = if i == 0 {
            Relay::source()
        } else {
            Relay::default()
        };
        parts[i] = Some(d.part(["a", "b", "c"][i], relay));
    }
    let [a, bb, c] = parts.map(Option::unwrap);
    let watch = d.part("watch", Watch::default());
    a.q().to(bb.d());
    bb.q().to(c.d());
    a.q().to(watch.a());
    c.q().to(watch.c());
    d.profiler(Recorder::counting());
    let mut m = d.build().unwrap();
    m.run_for(ns(500)).unwrap();
    let before = m.profiler().counts()[Counter::Commits];
    m.run_for(us(1)).unwrap();
    let relays = [&a, &bb, &c]
        .map(|r| m.model(r.handle(&m)).log().to_vec())
        .to_vec();
    (
        m.model(watch.handle(&m)).log().to_vec(),
        relays,
        m.profiler().counts()[Counter::Commits] - before,
    )
}

/// Each link reacts one instant after the commit of the link before it (model.md "The order of actions in one
/// instant"): a at 1 us, b one picosecond later, c two; the watcher reacts to a's change at 1 us + 1 ps and to c's at
/// 1 us + 3 ps.
#[test]
fn a_chain_of_state_reactions_takes_one_instant_per_link_in_any_registration_order() {
    let forward = chain([0, 1, 2]);
    let t = 1_000_000;
    assert_eq!(
        forward.0,
        [(t + 1, true, false), (t + 3, true, true)],
        "the watcher sees a's change before c's"
    );
    assert_eq!(forward.1, [vec![], vec![t + 1], vec![t + 2]]);
    assert_eq!(forward.2, 3, "a, b, c: one commit phase each");
    assert_eq!(chain([2, 1, 0]), forward, "the same in reverse order");
}

#[test]
fn an_event_loop_of_a_model_with_itself_ends() {
    let mut loops = None;
    let mut r = testbed_with(0, EngineConfig::default(), |d, _| {
        let l = model_loops(d, Mode::Events);
        l.tick().to(l.tock());
        loops = Some(l);
    });
    run(&mut r, us(2));
    let loops = loops.unwrap().handle(&r.m);
    assert_eq!(r.m.model(loops).ticks(), 4, "3, 2, 1, 0");
}

/// Where the loops model is mapped.
const LOOPS_AT: u32 = 0x4000_1000;

/// The loops model in `mode` as the part `loops`, mapped at [`LOOPS_AT`].
pub(crate) fn model_loops(d: &mut TestBoard, mode: Mode) -> Held<Loops> {
    d.mapped("loops", Loops::of(mode), LOOPS_AT, 0x400)
}

/// A machine with a core at 1 kHz and nothing else.
fn minimal() -> TestBoard {
    TestBoard::clocked(1_000).0
}

#[test]
fn the_cores_model_is_reached_through_its_handle() {
    let m = minimal().build().unwrap();
    let cpu = m.find::<CortexM>("cpu").unwrap();
    #[expect(clippy::clone_on_copy, reason = "the handle's Clone impl itself")]
    let same = cpu.clone();
    assert_eq!(same.slot().index(), 0);
    let core = m.core::<CortexM>().unwrap();
    assert!(
        std::ptr::eq(m.model(same), core.model()),
        "the core's model"
    );
    assert_eq!(core.registers().r[15], 0, "the reset sequence is pending");
}

#[test]
fn systick_counts_on_the_processor_clock() {
    let mut r = testbed(SYSTICK);
    run(&mut r, us(35));
    assert_eq!(r.word(TICKS), 3, "every 1000 cycles of 10 ns");
}

#[test]
fn wfi_with_primask_set_wakes_without_taking_the_interrupt() {
    let mut r = testbed(WFI_MASKED);
    run(&mut r, us(10));
    let woken = u64::from(r.word(A));
    assert!(
        (5_000..5_400).contains(&woken),
        "woken by the alarm 5 us after it was set: {woken}"
    );
    assert_eq!(r.word(IRQS), 0, "masked");
}

#[test]
fn a_run_ending_by_its_budget_goes_through_on_exit() {
    let mut r = testbed(SEVONPEND);
    run(&mut r, us(3));
    let alarm = log(&r)[0];
    assert_eq!(alarm.1, ALARM);
    let woken = u64::from(r.word(A));
    assert!(
        (alarm.0..alarm.0 + 200).contains(&woken),
        "the pend at the budget end latched the event before SEVONPEND was cleared: {woken} ns, alarm {alarm:?}"
    );
    assert_eq!(
        r.m.core::<CortexM>().unwrap().model().run_mode(),
        RunMode::Running,
        "WFE did not wait"
    );
}

#[test]
fn a_stacking_fault_is_taken_as_a_hardfault() {
    let mut r = testbed(STACK);
    run(&mut r, us(2));
    assert_eq!(r.word(IPSR_AT), IPSR_HARDFAULT);
    assert_eq!(r.word(CFSR_AT) & STKERR, STKERR);
}

#[test]
fn vector_fetch_faults_into_lockup_end_the_run_when_nothing_can_wake_the_core() {
    let mut r = testbed(VTOR);
    assert_eq!(run(&mut r, us(2)), Exit::Lockup);
    assert_eq!(
        r.m.core::<CortexM>().unwrap().model().run_mode(),
        RunMode::LockedUp
    );
    let at = r.m.now();
    assert!(
        at < Instant::from_ps(1_000_000),
        "where it locked up: {at:?}"
    );
    assert_eq!(run(&mut r, us(2)), Exit::Lockup);
}

#[test]
fn an_instruction_fetch_from_nowhere_is_a_bus_fault() {
    let mut r = testbed(FETCH);
    run(&mut r, us(2));
    assert_eq!(r.word(IPSR_AT), IPSR_HARDFAULT);
    assert_eq!(r.word(CFSR_AT) & IBUSERR, IBUSERR);
}

#[test]
fn a_bus_master_writing_code_in_the_stores_instant_invalidates_it() {
    let mut r = testbed(RAMCODE);
    run(&mut r, us(2));
    assert_eq!(
        (r.word(A), r.word(B)),
        (2, 1),
        "the second call ran the copied code"
    );
}

/// The JIT configurations of the page-edge tests: default and without translation-time specialization.
fn edge_configs() -> [EngineConfig; 2] {
    [
        EngineConfig::default(),
        EngineConfig::default().with_specialize(false),
    ]
}

/// An unaligned word load from the last two bytes of SRAM runs into unmapped memory: a precise bus fault
/// (the page before a region end carries a flag for multi-byte accesses that run into the next page,
/// jit-memory.md "Dynamic addresses"), the load never completes.
#[test]
fn a_load_across_the_end_of_sram_is_a_bus_fault() {
    for config in edge_configs() {
        let mut r = testbed_with(EDGE_LOAD, config, |_, _| {});
        run(&mut r, us(2));
        let cfsr = r.word(CFSR_AT);
        let got = (r.word(A), r.word(B), r.word(IPSR_AT), cfsr & PRECISERR);
        assert_eq!(got, (1, 0, IPSR_HARDFAULT, PRECISERR), "{config:?}");
        assert_eq!(r.word(BFAR_AT), 0x2000_FFFE, "{config:?}");
    }
}

/// An unaligned word store and loads across the boundary between SRAM and a second RAM region mapped
/// right after it (separate host memory): the bytes land in both regions and read back (the last page of
/// a region carries flags for accesses that run into another region, jit-memory.md "Dynamic addresses").
#[test]
fn accesses_across_two_adjacent_regions_use_both() {
    for config in edge_configs() {
        let mut r = testbed_with(ADJACENT, config, |d, _| {
            d.memory("sram2", SRAM + SRAM_SIZE, 0x1000, Memory::ram);
        });
        run(&mut r, us(2));
        let mut bytes = [0; 4];
        assert!(r.m.read_memory(SRAM + SRAM_SIZE - 2, &mut bytes));
        assert_eq!(bytes, [0x11, 0x22, 0x33, 0x44], "{config:?}");
        let got = (r.word(A), r.word(B), r.word(C));
        assert_eq!(got, (1, 0x4433_2211, 0x4433_2211), "{config:?}");
    }
}

/// A 32-bit Thumb instruction whose halfwords lie in two adjacent RAM regions (separate host memory), written
/// by the firmware and called: the fetch reads both halves and the instruction runs (`movw r0, #0x1234`).
#[test]
fn a_thumb_instruction_across_two_adjacent_regions_is_fetched_whole() {
    for config in edge_configs() {
        let mut r = testbed_with(ADJACENT_CODE, config, |d, _| {
            d.memory("sram2", SRAM + SRAM_SIZE, 0x1000, Memory::ram);
        });
        run(&mut r, us(2));
        assert_eq!(r.word(A), 0x1234, "{config:?}");
    }
}

/// An unaligned word store that runs from one SRAM page into the next one, which holds translated code, takes the
/// slow path because of the next page (the page before a code page carries a flag for crossing stores, jit-memory.md
/// "Dynamic addresses") and invalidates the code: the next call runs the new instruction. Once with a constant
/// address, once through the page table; also without translation-time specialization.
#[test]
fn a_store_crossing_into_a_code_page_invalidates_its_code() {
    for config in edge_configs() {
        let mut r = testbed_with(XPAGE, config, |_, _| {});
        run(&mut r, us(2));
        assert_eq!(
            (r.word(A), r.word(B), r.word(C)),
            (2, 3, 4),
            "{config:?}: each call after a crossing store ran the new code"
        );
    }
}

/// `(result, APSR)` of `QADD` / `QSUB` from cleared flags: the signed-saturated sum or difference, and Q
/// (bit 27) when it saturated [DDI0553 rB.z §E2.1.381 p.2074] [DDI0553 rB.z §C2.4.149 p.801].
fn qarith(x: u32, y: u32, sub: bool) -> (u32, u32) {
    let (x, y) = (i64::from(x.cast_signed()), i64::from(y.cast_signed()));
    let exact = if sub { x - y } else { x + y };
    let clamped = exact.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    let r = i32::try_from(clamped).unwrap().cast_unsigned();
    (r, u32::from(clamped != exact) << 27)
}

/// The flag-setting add and subtract forms (ADDS, SUBS, CMN, CMP, RSBS) and `QADD` / `QSUB` on operands the
/// firmware loads from SRAM (unknown at translation time), read back with `MRS`: results and NZCV / Q as
/// `AddWithCarry` and `SignedSatQ` give them, for pairs around the signed and unsigned limits and `a == b`.
/// Guards carry (C = NOT borrow for subtraction) and overflow of the JIT's flag lowering on the real ISA.
#[test]
fn flag_setting_add_and_subtract_give_the_architected_flags() {
    const PAIRS: [(u32, u32); 14] = [
        (0x7FFF_FFFF, 1),
        (0x8000_0000, 1),
        (0x1234_5678, 0x1234_5678),
        (0, 1),
        (0, 0),
        (1, 0),
        (0x8000_0000, 0xFFFF_FFFF),
        (0xFFFF_FFFF, 0xFFFF_FFFF),
        (0x8000_0000, 0x8000_0000),
        (0x7FFF_FFFF, 0x7FFF_FFFF),
        (0x7FFF_FFFF, 0x8000_0000),
        (0xFFFF_FFFF, 1),
        (0x8765_4321, 0x1234_5678),
        (0x1234_5678, 0x8765_4321),
    ];
    let table: Vec<u8> = PAIRS
        .iter()
        .flat_map(|&(a, b)| [a, b])
        .flat_map(u32::to_le_bytes)
        .collect();
    let count = u32::try_from(PAIRS.len()).unwrap();
    for config in edge_configs() {
        let mut r = testbed_with(FLAGS, config, |_, _| {});
        assert!(r.m.write_memory(SRAM + 0x100, &table));
        assert!(r.m.write_memory(SRAM + E, &count.to_le_bytes()));
        run(&mut r, us(20));
        assert_eq!(r.word(A), 1, "{config:?}: the program finished");
        for (i, &(a, b)) in (0u32..).zip(&PAIRS) {
            let at = 0x200 + 48 * i;
            let got: Vec<u32> = (0..12).map(|k| r.word(at + 4 * k)).collect();
            let (adds, subs) = (nzcv(a, b, false), nzcv(a, !b, true));
            let rsbs = nzcv(!a, 0, true);
            let (qadd, qsub) = (qarith(a, b, false), qarith(a, b, true));
            let want = vec![
                adds.0, adds.1, subs.0, subs.1, adds.1, subs.1, rsbs.0, rsbs.1, qadd.0, qadd.1,
                qsub.0, qsub.1,
            ];
            assert_eq!(got, want, "{config:?}: a = {a:#x}, b = {b:#x}");
        }
    }
}

// ---- the register-policy layer of the core's window (mmio.md "The generic path") ----------------------------------

/// A privileged and then an unprivileged load from the ITM (`0xE000_0000`, in the PPB's unmodeled `RazWi` part);
/// the `HardFault` handler stores `IPSR`, `CFSR` and `BFAR` at `0x2000_0000`, +4, +8. Assembled for `0x0800_0000`
/// (arm-none-eabi-as `-mcpu=cortex-m33`):
///
/// ```text
/// vectors: .word 0x20001000, reset+1, hard+1, hard+1
/// reset:   ldr r1, =0xE0000000 ; ldr r3, [r1]                    @ privileged: reads 0, warns
///          movs r0, #1 ; msr control, r0 ; isb ; ldr r2, [r1]   @ unprivileged: refused by the core's check
/// spin:    b spin
/// hard:    mrs r0, ipsr ; str r0, [0x20000000] ; ldr CFSR -> [+4] ; ldr BFAR -> [+8]
/// hang:    b hang
/// ```
const PPB_IMAGE: &[u8] = &[
    0x00, 0x10, 0x00, 0x20, 0x41, 0x00, 0x00, 0x08, 0x61, 0x00, 0x00, 0x08, 0x61, 0x00, 0x00, 0x08,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x4f, 0xf0, 0x60, 0x41, 0x0b, 0x68, 0x01, 0x20, 0x80, 0xf3, 0x14, 0x88, 0xbf, 0xf3, 0x6f, 0x8f,
    0x0a, 0x68, 0xfe, 0xe7, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xef, 0xf3, 0x05, 0x80, 0x4f, 0xf0, 0x00, 0x51, 0x08, 0x60, 0x03, 0x4a, 0x10, 0x68, 0x48, 0x60,
    0x02, 0x4a, 0x10, 0x68, 0x88, 0x60, 0xfe, 0xe7, 0x28, 0xed, 0x00, 0xe0, 0x38, 0xed, 0x00, 0xe0,
];

#[test]
fn an_unprivileged_access_to_an_unmapped_ppb_offset_is_refused_without_a_warning() {
    // The core's access check refuses unprivileged accesses also at offsets without a register, before its
    // window's register-policy layer answers or warns (DDI0553 rB.z §B8.2 p.267); a privileged one reads 0 with
    // the layer's warning.
    let (mut d, _) = TestBoard::clocked(100_000_000);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x1000, Memory::ram);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, PPB_IMAGE));
    m.run_for(us(2)).unwrap();
    let mut saved = [0; 12];
    assert!(m.read_memory(SRAM, &mut saved));
    let word = |i: usize| u32::from_le_bytes([0, 1, 2, 3].map(|b| saved[i * 4 + b]));
    assert_eq!(
        (word(0), word(1) & (PRECISERR | BFARVALID), word(2)),
        (IPSR_HARDFAULT, PRECISERR | BFARVALID, 0xE000_0000),
        "a precise bus fault at the ITM"
    );
    let warnings: Vec<_> = m.take_warnings().kept.iter().map(|w| w.warning).collect();
    assert_eq!(
        warnings,
        [Warning::Unmapped { offset: 0 }],
        "only the privileged load's"
    );
}

#[test]
fn exception_stacking_into_the_ppbs_unmodeled_part_is_refused_without_a_warning() {
    // The core is out of its slot while its own handler stacks, so its window refuses every stacking store at
    // the ITM with `Denied` before its register-policy layer answers or warns (mmio.md "The generic path"): a
    // stacking bus fault, as for the window's registers.
    let mut r = testbed(STACK_WINDOW);
    assert!(r.m.write_memory(SRAM + F, &0xE000_0020_u32.to_le_bytes()));
    run(&mut r, us(2));
    assert_eq!(
        (r.word(IPSR_AT), r.word(CFSR_AT) & STKERR, r.word(A)),
        (IPSR_HARDFAULT, STKERR, 0),
        "HardFault, STKERR, not returned"
    );
    assert_eq!(r.m.take_warnings().kept, [], "no `Unmapped` warning");
}

/// PROF1-25-profiler-twice: the last recorder given wins: counting after full counts without a profile of frames,
/// off after counting counts nothing.
#[test]
fn prof1_25_the_last_recorder_given_wins() {
    let ran = |first: Recorder, last: Recorder| {
        let mut r = testbed_with(BUSY, EngineConfig::default(), |d, _| {
            d.profiler(first);
            d.profiler(last);
        });
        run(&mut r, us(3));
        r
    };
    let mut counting = ran(Recorder::full(), Recorder::counting());
    assert!(counting.m.profiler().counts()[Counter::Blocks] > 0);
    let profile = counting.m.profiler().collect();
    assert!(
        profile
            .samples()
            .all(|(s, _)| matches!(s.frames[0].name.as_str(), "framework" | "memory")),
        "no frames, only the counters and the memory figures"
    );
    let mut off = ran(Recorder::counting(), Recorder::off());
    assert_eq!(off.m.profiler().counts(), sim_profile::RunCounts::default());
}

/// A core at 1 MHz with 64 KiB of flash holding `program` (vectors from 0), blocks of up to 20 000 instructions, and a
/// probe; the machine and the probe.
fn with_long_blocks(program: &[u16]) -> (sim_machine::Machine, sim_machine::ProbeId) {
    let mut d = minimal();
    d.memory("flash", FLASH, 0x1_0000, Memory::flash);
    d.jit(EngineConfig::default().with_max_block_instrs(20_000));
    let probe = d.probe(Scripted::new(Script::default()));
    let mut m = d.build().unwrap();
    let words = [0x2001_0000_u32, FLASH + 0x9].map(u32::to_le_bytes);
    let image: Vec<u8> = (words.concat().into_iter())
        .chain(program.iter().flat_map(|h| h.to_le_bytes()))
        .collect();
    assert!(m.write_memory(FLASH, &image));
    (m, probe)
}

/// 20 000 `adds r0, #1` in one block, then `b .`: more value indices than the JIT's 16-bit slots hold.
fn too_long_a_block() -> Vec<u16> {
    let mut program = vec![0x3001_u16; 20_000];
    program.push(0xE7FE);
    program
}

/// A host-side failure of a run (a block the JIT refuses) ends the run with its error (`MachineError::Jit`).
#[test]
fn a_block_the_jit_refuses_ends_the_run_with_its_error() {
    let (mut m, _) = with_long_blocks(&too_long_a_block());
    match m.run_for(us(1)) {
        Err(MachineError::Jit(error)) => assert!(error.to_string().contains("65535"), "{error}"),
        other => panic!("{other:?}"),
    }
}

/// A replay whose run fails reports the run's error (`ReplayError::Machine`): the log of a machine that spins,
/// replayed on the same description whose flash holds a block the JIT refuses.
#[test]
fn a_replay_reports_a_run_that_fails() {
    let (mut recorded, probe) = with_long_blocks(&[0xE7FE]);
    recorded.run_for(us(1)).unwrap();
    recorded.host_request(probe, b"go");
    recorded.run_for(us(1)).unwrap();
    let (mut replay, _) = with_long_blocks(&too_long_a_block());
    let error = replay.replay(recorded.input_log()).unwrap_err();
    assert!(
        matches!(
            error,
            sim_machine::ReplayError::Machine(MachineError::Jit(_))
        ),
        "{error}"
    );
}

// ------------------------------------------------------------------------------------------------ DHCSR polls, split

/// The `DHCSR` poller, hand-assembled (`arm-none-eabi-as -mcpu=cortex-m33`), at `FLASH + 0x80`: `SysTick` every 300
/// cycles (`SYST_RVR` = 299, `SYST_CSR` = ENABLE | TICKINT | CLKSOURCE); the main loop reads `DHCSR`, keeps the
/// last value in SRAM word 4 and the sum of all values in word 8; the handler counts in word 0.
const POLLER: [u16; 26] = [
    0x480A, // ldr r0, [pc, #40]: SYST_CSR
    0xF240, 0x112B, // movw r1, #299
    0x6041, // str r1, [r0, #4]: SYST_RVR
    0x2107, // movs r1, #7
    0x6001, // str r1, [r0]: SYST_CSR
    0x4C08, // ldr r4, [pc, #32]: DHCSR
    0xF04F, 0x5500, // mov.w r5, #0x2000_0000: SRAM
    // poll:
    0x6821, // ldr r1, [r4]: DHCSR
    0x6069, // str r1, [r5, #4]: the last value
    0x1876, // adds r6, r6, r1
    0x60AE, // str r6, [r5, #8]: the sum
    0xE7FA, // b poll
    // systick_handler: counts.
    0xF04F, 0x5000, // mov.w r0, #0x2000_0000: SRAM
    0x6803, // ldr r3, [r0]
    0x3301, // adds r3, #1
    0x6003, // str r3, [r0]
    0x4770, // bx lr
    // fault:
    0xE7FE, // b fault
    0xBF00, // nop: the literal pool is word-aligned
    0xE010, 0xE000, // SYST_CSR
    0xEDF0, 0xE000, // DHCSR
];

/// The poller's image: the initial SP at the end of SRAM, the reset handler at the poll program, `SysTick` at its
/// handler, every other exception on `fault`.
fn poller_image() -> Vec<u8> {
    const CODE: u32 = 0x80;
    let thumb = |offset: u32| FLASH + CODE + offset + 1;
    let mut vectors = [thumb(0x28); 16];
    vectors[0] = SRAM + SRAM_SIZE;
    vectors[1] = thumb(0);
    vectors[15] = thumb(0x1C);
    let mut image: Vec<u8> = vectors.iter().flat_map(|w| w.to_le_bytes()).collect();
    image.resize(CODE as usize, 0);
    image.extend(POLLER.iter().flat_map(|h| h.to_le_bytes()));
    image
}

/// The poller on the core at 100 MHz, run for 10 us in slices ending at `ends` (ps since the start) and then to the
/// end: its snapshot, its `SysTick` interrupts, and the last and summed `DHCSR` values it read.
fn polled(ends: impl IntoIterator<Item = u64>) -> (sim_machine::Snapshot, [u32; 3]) {
    const END_PS: u64 = 10_000_000;
    let (mut d, _) = TestBoard::clocked(100_000_000);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, SRAM_SIZE, Memory::ram);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &poller_image()));
    let mut at = 0;
    for end in ends.into_iter().chain([END_PS]) {
        m.run_for(SimDuration::from_ps(end - at)).unwrap();
        at = end;
    }
    let word = |off: u32| {
        let mut b = [0; 4];
        assert!(m.read_memory(SRAM + off, &mut b));
        u32::from_le_bytes(b)
    };
    let seen = [word(0), word(4), word(8)];
    (m.snapshot().unwrap(), seen)
}

/// A firmware that polls `DHCSR` and takes `SysTick` interrupts runs as one `run_for` and as slices: slices ending
/// at every cycle (so at every instant the core stops: each interrupt's entry and return and each `DHCSR` read, which
/// ends its block) and slices ending at two instants inside a run (between two cycles) give equal snapshots and
/// equal `DHCSR` values (the sticky `S_RETIRE_ST` does not depend on where a run ends).
#[test]
fn a_dhcsr_poller_with_systick_interrupts_runs_the_same_however_it_is_split() {
    const CYCLE_PS: u64 = CYCLE_NS * 1000;
    let whole = polled([]);
    assert_eq!(whole.1[0], 3, "SysTick every 3 us for 10 us");
    assert_ne!(whole.1[2], 0, "DHCSR read");
    let every_cycle = polled((1..1000).map(|n| n * CYCLE_PS));
    assert!(every_cycle == whole, "split at every cycle");
    let inside = polled([3_456_789, 7_000_003]);
    assert!(inside == whole, "split inside two runs");
}
