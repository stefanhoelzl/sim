//! Results do not depend on how a run is split into `run_for` calls (ends are absolute) nor on how code is cut
//! into blocks or specialized: the whole state (core, every model, SRAM, time, CPU position, the device's
//! event log with a DMA started by a timer) is the same bit for bit.

use sim_cortex_m::CortexM;
use sim_machine::EngineConfig;
use sim_periph::{Instant, SimDuration};

use crate::support::*;

/// The busy program with interrupts every 500 ns (re-armed by the handler) and DMA every 700 ns, for 3 us.
const TOTAL_PS: u64 = 3_000_000;

fn reference() -> String {
    let mut r = testbed(BUSY);
    r.m.run_for(SimDuration::from_ps(TOTAL_PS)).unwrap();
    let (irqs, events) = (r.word(IRQS), r.device().log().len());
    assert!(
        irqs >= 3 && events >= 5,
        "busy enough: {irqs} interrupts, {events} events"
    );
    r.fingerprint()
}

/// Runs in slices of `ps` (the last one shorter).
fn sliced(ps: u64) -> String {
    let mut r = testbed(BUSY);
    let mut done = 0;
    while done < TOTAL_PS {
        let step = ps.min(TOTAL_PS - done);
        r.m.run_for(SimDuration::from_ps(step)).unwrap();
        done += step;
    }
    r.fingerprint()
}

#[test]
fn splitting_a_run_changes_nothing() {
    let whole = reference();
    for ps in [1, 9_999, 10_000, 10_001, 7_000, 13_000, 997_000] {
        assert!(sliced(ps) == whole, "slices of {ps} ps differ");
    }
}

#[test]
fn block_layout_specialization_and_chaining_change_nothing() {
    let whole = reference();
    for max_block_instrs in [1, 7, 32] {
        for (specialize, chain) in [(false, true), (true, true), (true, false)] {
            let jit = EngineConfig::default()
                .with_max_block_instrs(max_block_instrs)
                .with_specialize(specialize)
                .with_chain(chain);
            let mut r = testbed_with(BUSY, jit, |_, _| {});
            r.m.run_for(SimDuration::from_ps(TOTAL_PS)).unwrap();
            assert!(
                r.fingerprint() == whole,
                "{max_block_instrs} instructions per block, specialization {specialize}, chaining {chain}"
            );
        }
    }
}

/// The execution mode changes nothing (specs/architecture/execution.md "Concepts"): the interpreter and the
/// hybrid mode (code compiled in the background, installed whenever it is ready) end in the JIT's state, with
/// blocks of one instruction and of the default cap, and with the run split into slices.
#[test]
fn execution_modes_change_nothing() {
    let whole = reference();
    for mode in [EngineConfig::interpret_only(), EngineConfig::production()] {
        let config = |max_block_instrs| mode.with_max_block_instrs(max_block_instrs);
        for max_block_instrs in [1, 32] {
            let mut r = testbed_with(BUSY, config(max_block_instrs), |_, _| {});
            r.m.run_for(SimDuration::from_ps(TOTAL_PS)).unwrap();
            assert!(
                r.fingerprint() == whole,
                "{mode:?}, {max_block_instrs} instructions per block"
            );
        }
        let mut r = testbed_with(BUSY, config(32), |_, _| {});
        let mut done = 0;
        while done < TOTAL_PS {
            let step = 9_999.min(TOTAL_PS - done);
            r.m.run_for(SimDuration::from_ps(step)).unwrap();
            done += step;
        }
        assert!(r.fingerprint() == whole, "{mode:?}, slices of 9999 ps");
    }
}

/// Where the IT test code goes in flash (after the firmware image).
const IT_CODE: u32 = FLASH + 0x3_0000;

/// Thumb code at `IT_CODE` that first branches into the middle of an IT block at `entry` (the instruction
/// there runs at the default entry state, unconditionally), then loops over the whole IT block, whose
/// condition fails: `movs r0, #0; b entry; L: cmp r0, #1; itttt eq; adds r1..r4 (+1, +2, +3, +4); adds r5,
/// #1; b L`.
fn it_program(entry: u32) -> Vec<u8> {
    let b_entry = 0xE000 | u16::try_from((entry - (IT_CODE + 2 + 4)) / 2).unwrap();
    let halfwords: [u16; 10] = [
        0x2000, b_entry, // movs r0, #0; b entry
        0x2801, 0xBF01, // L: cmp r0, #1; itttt eq
        0x3101, 0x3202, 0x3303, 0x3404, // adds r1..r4 (conditional inside the IT block)
        0x3501, 0xE7F7, // adds r5, #1; b L
    ];
    halfwords.iter().flat_map(|h| h.to_le_bytes()).collect()
}

/// An IT block cut by the block cap (caps 1 to 4: the IT instruction starts its block, the cap cuts it):
/// the cut block's fall-through is inside the IT block, so it must never enter the block linked there at the
/// default entry state (translated by the first pass, which branched there directly). Chaining on and off and
/// the interpreter agree, and the IT block's instructions run only in the first pass.
#[test]
fn cap_cut_it_blocks_are_not_entered_at_the_default_entry_state() {
    for cap in 1..=4 {
        // The fall-through of the cut block `itttt` + (cap - 1) instructions.
        let entry = IT_CODE + 6 + 2 * u32::from(cap);
        let mut prints = Vec::new();
        let modes = [
            (true, EngineConfig::compile_first()),
            (false, EngineConfig::compile_first()),
            (true, EngineConfig::interpret_only()),
            (true, EngineConfig::production()),
        ];
        for (chain, mode) in modes {
            let jit = mode.with_max_block_instrs(cap).with_chain(chain);
            let mut r = testbed_with(BUSY, jit, |_, _| {});
            assert!(r.m.write_memory(IT_CODE, &it_program(entry)));
            assert!(r.m.write_memory(FLASH + 4, &(IT_CODE | 1).to_le_bytes()));
            r.m.run_for(SimDuration::from_ps(TOTAL_PS)).unwrap();
            let regs = r.m.core::<CortexM>().unwrap().registers().r;
            // The first pass ran the IT block's instructions from `entry` on, once.
            let first: Vec<u32> = (1..=4u32)
                .map(|i| if i >= u32::from(cap) { i } else { 0 })
                .collect();
            assert_eq!(regs[1..5], first[..], "cap {cap}, chain {chain}, {mode:?}");
            assert!(regs[5] > 10, "the loop ran: {}", regs[5]);
            prints.push(r.fingerprint());
        }
        assert!(prints[1..].iter().all(|p| *p == prints[0]), "cap {cap}");
    }
}

/// The core clears a latch at the instant its hardware sets it (model.md "The order of actions in one instant": the
/// core's access first, so the flag stays set): a run split at every cycle around that instant, and 1 ps on each side
/// of it, ends as one run, the flag set.
#[test]
fn splitting_a_run_around_an_instant_of_the_core_and_the_hardware_changes_nothing() {
    use crate::models::latch::Latch;
    use crate::order::{STORE, access_at, image, machine};
    const END_PS: u64 = 30_000_000;
    let t = access_at(STORE).as_ps();
    let run = |split: Option<u64>| {
        let mut latch = None;
        let mut m = machine(&image(1, STORE), |d, _| {
            latch = Some(d.mapped("latch", Latch::set_at(Instant::from_ps(t)), DEV, 4));
        });
        let latch = latch.unwrap().handle(&m);
        if let Some(at) = split {
            m.run_for(SimDuration::from_ps(at)).unwrap();
            m.run_for(SimDuration::from_ps(END_PS - at)).unwrap();
        } else {
            m.run_for(SimDuration::from_ps(END_PS)).unwrap();
        }
        let core = serde_json::to_string(m.core::<CortexM>().unwrap()).unwrap();
        (m.model(latch).flag(), core, m.cpu_cycles())
    };
    let whole = run(None);
    assert!(whole.0, "the flag stays set");
    let cycles = (t - 3_000_000..=t + 3_000_000).step_by(1_000_000);
    for at in cycles.chain([t - 1, t + 1]) {
        assert!(
            run(Some(at)) == whole,
            "split at {at} ps (the instant at {t} ps)"
        );
    }
}
