//! The engine's access on `Wide` (specs/planned/memory-access/chip-type.md, "Coverage"): guest code reaches each of the
//! ten targets with a load and a store of any alignment, `LDR` and `STR`, of one transfer and split; a bus fault, a
//! store that changes translated code, of one transfer and split, and a split that faults; the core's write over a mark
//! in each target and one its target refuses; and two chips of different layouts run in turns on translators of their
//! own. Each instant is worked out from the test's costs (main.rs, `cost`): the `LDR` at cycle 0, the `STR` at cycle 3,
//! 6 250 ps a cycle at 160 MHz.

use sim::Transfers;
use sim::memory::{Access, Bus, Chip, MemoryMapped, Peek, Target, Width};
use sim::time::{CycleAt, Instant};
use sim::{AccessKind, Fault, FaultKind};
use sim::{CycleBudget, RunEnd};
use sim_engine::__private::{marked, stats, write};
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::Ram;
use sim_test_support::wide::{WINDOWS, byte};

use crate::{clock, isa, run};

sim_test_support::wide_chip!();

/// `LDR r1, [r0]` (T1, §C2.4.78), Load 3; `STR r1, [r2]` (T1, §C2.4.183) at cycle 3, Store 4; `BKPT #0` (§C2.4.25)
/// at 4, in target 0 at address 0.
const PROGRAM: [u16; 3] = [0x6801, 0x6011, 0xBE00];

/// The instant of the load, at cycle 0.
const LOAD_AT: Instant = Instant::from_ps(0);

/// The instant of the store, at cycle 3.
const STORE_AT: Instant = Instant::from_ps(3 * 6_250);

/// The value of `width` at `offset` of target `index`'s RAM as `Wide::new` fills it.
fn value(index: usize, offset: u32, width: Width) -> u32 {
    (0..width.bytes()).fold(0, |value, k| {
        value | u32::from(byte(index, offset + k)) << (8 * k)
    })
}

/// A core at 0 of the chip `Wide` whose target 0 holds [`PROGRAM`], r0 and r2 at `load` and `store`.
fn core(load: u32, store: u32) -> Core<Armv8m, Bus<Wide>> {
    let mut wide = Wide::new();
    let code = PROGRAM.iter().flat_map(|h| h.to_le_bytes());
    for (at, byte) in wide.rams[0].bytes_mut().iter_mut().zip(code) {
        *at = byte;
    }
    let mut state = Armv8mState {
        t: 1,
        ..Armv8mState::default()
    };
    (state.r[0], state.r[2]) = (load, store);
    Core::new(
        isa(48),
        state,
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::new(wide),
    )
}

/// The state of `core`'s chip.
fn wide(core: &Core<Armv8m, Bus<Wide>>) -> &Wide {
    core.bus().state()
}

/// The word at `offset` of target `index`'s RAM.
fn word(core: &Core<Armv8m, Bus<Wide>>, index: usize, offset: usize) -> u32 {
    let bytes = wide(core).rams[index].bytes();
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

/// Each target, from guest code: the `LDR` reads its word at its offset, the `STR` writes it 0x20 bytes on, each one
/// transfer at its instant.
#[test]
fn a_load_and_a_store_of_one_transfer_reach_each_target() {
    let mut translator = Translator::new().unwrap();
    for (index, (base, _)) in WINDOWS.into_iter().enumerate() {
        let mut core = core(base + 0x20, base + 0x40);
        let end = run(&mut translator, &mut core, 1000);
        assert_eq!(end, RunEnd::Breakpoint { pc: 4 }, "{index}");
        let loaded = value(index, 0x20, Width::W32);
        assert_eq!(
            (core.state.r[1], word(&core, index, 0x40)),
            (loaded, loaded)
        );
        let seen = [
            (index, Access::new(0x20, Width::W32, LOAD_AT), None),
            (index, Access::new(0x40, Width::W32, STORE_AT), Some(loaded)),
        ];
        assert_eq!(wide(&core).seen, seen, "{index}");
    }
}

/// An unaligned word, loaded and stored in each target: a byte, a halfword, and a byte, each transfer at the
/// instruction's instant.
#[test]
fn an_unaligned_load_and_store_take_their_transfers_in_each_target() {
    let mut translator = Translator::new().unwrap();
    for (index, (base, _)) in WINDOWS.into_iter().enumerate() {
        let mut core = core(base + 0x21, base + 0x43);
        let end = run(&mut translator, &mut core, 1000);
        assert_eq!(end, RunEnd::Breakpoint { pc: 4 }, "{index}");
        let loaded = value(index, 0x21, Width::W32);
        let stored = (word(&core, index, 0x40) >> 24) | (word(&core, index, 0x44) << 8);
        assert_eq!((core.state.r[1], stored), (loaded, loaded));
        let transfer = |offset, width, at, value| (index, Access::new(offset, width, at), value);
        let seen = [
            transfer(0x21, Width::W8, LOAD_AT, None),
            transfer(0x22, Width::W16, LOAD_AT, None),
            transfer(0x24, Width::W8, LOAD_AT, None),
            transfer(0x43, Width::W8, STORE_AT, Some(loaded & 0xFF)),
            transfer(0x44, Width::W16, STORE_AT, Some(loaded >> 8 & 0xFFFF)),
            transfer(0x46, Width::W8, STORE_AT, Some(loaded >> 24)),
        ];
        assert_eq!(wide(&core).seen, seen, "{index}");
    }
}

/// A load and a store no window holds fault on the bus at their address; nothing is written.
#[test]
fn a_load_and_a_store_past_the_windows_fault_on_the_bus() {
    let mut translator = Translator::new().unwrap();
    let mut load = core(0x1000_0000, 0x40);
    let read = Fault {
        kind: FaultKind::Bus,
        addr: 0x1000_0000,
        access: AccessKind::Read,
    };
    let fault = RunEnd::Fault { pc: 0, fault: read };
    assert_eq!(run(&mut translator, &mut load, 1000), fault);
    let mut store = core(0x20, 0x0900_0100);
    let write = Fault {
        kind: FaultKind::Bus,
        addr: 0x0900_0100,
        access: AccessKind::Write,
    };
    let fault = RunEnd::Fault {
        pc: 2,
        fault: write,
    };
    assert_eq!(run(&mut translator, &mut store, 1000), fault);
    assert_eq!(wide(&store).seen.len(), 1);
}

/// An unaligned load whose second transfer lies past target 9's window faults at its address after its first transfer;
/// a store there writes its first transfer and faults.
#[test]
fn a_split_access_past_a_window_faults_after_its_first_transfer() {
    let (base, size) = WINDOWS[9];
    let last = base + size - 2;
    let mut translator = Translator::new().unwrap();
    let mut load = core(last, 0x40);
    let read = Fault {
        kind: FaultKind::Bus,
        addr: last,
        access: AccessKind::Read,
    };
    let fault = RunEnd::Fault { pc: 0, fault: read };
    assert_eq!(run(&mut translator, &mut load, 1000), fault);
    let half = Access::new(size - 2, Width::W16, LOAD_AT);
    assert_eq!(wide(&load).seen, [(9, half, None)]);
    let mut store = core(0x20, last);
    let write = Fault {
        kind: FaultKind::Bus,
        addr: last,
        access: AccessKind::Write,
    };
    let fault = RunEnd::Fault {
        pc: 2,
        fault: write,
    };
    assert_eq!(run(&mut translator, &mut store, 1000), fault);
    let loaded = value(0, 0x20, Width::W32);
    let half = Access::new(size - 2, Width::W16, STORE_AT);
    assert_eq!(wide(&store).seen[1..], [(9, half, Some(loaded & 0xFFFF))]);
    let bytes = &wide(&store).rams[9].bytes()[(size - 2) as usize..];
    assert_eq!(bytes, &loaded.to_le_bytes()[..2]);
}

/// The core of [`core`] whose `LDR` loads `code` from target 0 at 0x20.
fn changing(store: u32, code: u32) -> Core<Armv8m, Bus<Wide>> {
    let mut changing = core(0x20, store);
    let ram = &mut changing.bus_mut().state_mut().rams[0];
    ram.bytes_mut()[0x20..0x24].copy_from_slice(&code.to_le_bytes());
    changing
}

/// A store of one transfer over the `BKPT`, which the translator fetched, writes `MOVS r3, #1` (T1, §C2.4.119) and a
/// `BKPT` in its place: the run goes on with the new code at the next instruction, after a flush.
#[test]
fn a_store_of_one_transfer_over_the_code_changes_it_at_the_next_instruction() {
    let mut translator = Translator::new().unwrap();
    let mut core = changing(4, 0xBE00_2301);
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!((end, core.state.r[3]), (RunEnd::Breakpoint { pc: 6 }, 1));
    assert_eq!(stats(&translator).flushes, 1);
}

/// An unaligned store over the `BKPT` at 4, a byte at 5, a halfword at 6, and a byte at 8, makes the halfwords
/// `MOVS r3, #0` (T1, §C2.4.119) and `BKPT`: the run goes on with them at the next instruction, after a flush.
#[test]
fn a_split_store_over_the_code_changes_it_at_the_next_instruction() {
    let mut translator = Translator::new().unwrap();
    let mut core = changing(5, 0x00BE_0023);
    core.state.r[3] = 5;
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!((end, core.state.r[3]), (RunEnd::Breakpoint { pc: 6 }, 0));
    assert_eq!(stats(&translator).flushes, 1);
}

/// A second chip, of another layout: one RAM at `0x2000_0000` that holds the code.
struct Narrow;

impl Chip for Narrow {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = &[Target {
        base: 0x2000_0000,
        size: 0x100,
        peek: Some(Ram::peek),
        read: Ram::read,
        write: Ram::write,
    }];
}

/// A translator shows its engine, whatever its chip type.
#[test]
fn a_translator_s_debug_shows_its_engine() {
    let translator = Translator::<Armv8m, Narrow>::new().unwrap();
    let shown = format!("{translator:?}");
    assert!(
        shown.starts_with("Translator { engine: Engine {"),
        "{shown}"
    );
}

/// `LDR r1, [r0]` (T1, §C2.4.78), Load 3; `ADDS r1, #1` (T2, §C2.4.5), Alu 1; `STR r1, [r0]` (T1, §C2.4.183),
/// Store 4; `B` back to the `LDR` (T2, §C2.4.19: -10 from the pc of 4 past it), Branch 20 and its refill 100: 128
/// cycles a loop, which adds 1 to the word at r0.
const COUNT: [u16; 4] = [0x6801, 0x3101, 0x6001, 0xE7FB];

/// A core of `bus` at `pc` running [`COUNT`] on the word at `counter`.
fn counting<C: Chip>(bus: Bus<C>, pc: u32, counter: u32) -> Core<Armv8m, Bus<C>> {
    let mut state = Armv8mState {
        t: 1,
        pc,
        ..Armv8mState::default()
    };
    state.r[0] = counter;
    Core::new(
        isa(48),
        state,
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    )
}

/// `Wide` with [`COUNT`] at 0 and its counter in target 3, and the second chip with it at its base and its counter
/// 0x80 bytes on, each on a translator of its own, run in turns of 128 cycles: each counter holds its start plus the
/// count of its chip's loops, and each core's r1 the same.
#[test]
fn two_chips_of_other_layouts_run_in_turns_on_translators_of_their_own() {
    let code: Vec<u8> = COUNT.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut state = Wide::new();
    state.rams[0].bytes_mut()[..8].copy_from_slice(&code);
    let counter = WINDOWS[3].0 + 0x80;
    let mut big = counting(Bus::<Wide>::new(state), 0, counter);
    let mut bytes = vec![0; 0x100];
    bytes[..8].copy_from_slice(&code);
    let mut small = counting(
        Bus::<Narrow>::new(Ram::new(bytes)),
        0x2000_0000,
        0x2000_0080,
    );
    let (mut on_big, mut on_small) = (Translator::new().unwrap(), Translator::new().unwrap());
    for turn in 1..=10 {
        assert_eq!(run(&mut on_big, &mut big, 128 * turn), RunEnd::BudgetSpent);
        assert_eq!(
            run(&mut on_small, &mut small, 128 * turn),
            RunEnd::BudgetSpent
        );
    }
    let start = value(3, 0x80, Width::W32);
    assert_eq!(
        (word(&big, 3, 0x80), big.state.r[1]),
        (start + 10, start + 10)
    );
    let ram = small.bus().state();
    let count = u32::from_le_bytes(ram.bytes()[0x80..0x84].try_into().unwrap());
    assert_eq!((count, small.state.r[1]), (10, 10));
    assert_eq!(wide(&big).seen.len(), 20);
}

/// `BKPT #0` (§C2.4.25), little-endian.
const BKPT: [u8; 2] = [0x00, 0xBE];

/// The probe: a BKPT in target 0 at 0xF0, never written, which a test runs to read the key.
const PROBE: u32 = 0xF0;

/// A core on `wide` with the probe's BKPT, and the BKPT at each offset of `marks` in target `index`.
fn marking(mut wide: Wide, index: usize, marks: &[u32]) -> Core<Armv8m, Bus<Wide>> {
    wide.rams[0].bytes_mut()[PROBE as usize..][..2].copy_from_slice(&BKPT);
    for &offset in marks {
        wide.rams[index].bytes_mut()[offset as usize..][..2].copy_from_slice(&BKPT);
    }
    let state = Armv8mState {
        t: 1,
        ..Armv8mState::default()
    };
    Core::new(
        isa(48),
        state,
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::new(wide),
    )
}

/// Runs the BKPT at `pc`, which marks its halfword.
fn translate(
    translator: &mut Translator<Armv8m, Wide>,
    core: &mut Core<Armv8m, Bus<Wide>>,
    pc: u32,
) {
    core.state.pc = pc;
    let deadline = core.budget.now().get() + 100;
    assert_eq!(run(translator, core, deadline), RunEnd::Breakpoint { pc });
}

/// Writes `value` of `width` at `addr` through the core's write, each transfer, and gives whether the code changed:
/// whether the probe's run flushes `translator`. The write's fault, if any.
fn written(
    translator: &mut Translator<Armv8m, Wide>,
    core: &mut Core<Armv8m, Bus<Wide>>,
    (addr, width, value): (u32, Width, u32),
) -> (Result<(), Fault>, bool) {
    let done = Transfers::split(addr, width).write(value, |t, v| write(core, t, v));
    let flushes = stats(translator).flushes;
    translate(translator, core, PROBE);
    (done, stats(translator).flushes != flushes)
}

/// Over a halfword a block fetched, in each target, by each way the route takes there: a write into it changes the
/// code and clears the mark whether or not it changes its bytes; one beside it keeps the code (moved from sim's
/// tests/unit/wide.rs, the core's write in place of the chip's; study codetrack: no rule of the same bytes).
#[test]
fn a_write_that_changes_a_marked_halfword_changes_the_code_in_each_target() {
    for (index, (base, _)) in WINDOWS.into_iter().enumerate() {
        let addr = base + 0x10;
        let halfword = 0xBE00;
        let mut translator = Translator::new().unwrap();
        let mut core = marking(Wide::new(), index, &[0x10]);
        for (write, changed) in [
            ((addr, Width::W16, halfword), true),
            ((addr + 1, Width::W8, halfword >> 8), true),
            ((addr - 2, Width::W16, !halfword), false),
            ((addr + 1, Width::W8, !halfword >> 8), true),
        ] {
            translate(&mut translator, &mut core, addr);
            let ran = written(&mut translator, &mut core, write);
            assert_eq!(ran, (Ok(()), changed), "{index} {write:x?}");
        }
        assert!(!marked(&core, addr), "{index}");
        assert_eq!(wide(&core).rams[index].bytes()[0x11], 0x41, "{index}");
    }
}

/// A write over a marked halfword that its target refuses, past the RAM's bytes, is the write's bus fault, and the code
/// and the mark stay (moved from sim's tests/unit/wide.rs).
#[test]
fn a_refused_write_over_a_mark_is_a_bus_fault_and_keeps_the_code() {
    let mut wide = Wide::new();
    wide.rams[5] = Ram::new(vec![0; 0x82]);
    let mut core = marking(wide, 5, &[0x80]);
    let mut translator = Translator::new().unwrap();
    let addr = WINDOWS[5].0 + 0x80;
    translate(&mut translator, &mut core, addr);
    let bus = Fault {
        kind: FaultKind::Bus,
        addr,
        access: AccessKind::Write,
    };
    let ran = written(&mut translator, &mut core, (addr, Width::W32, 1));
    assert_eq!(ran, (Err(bus), false));
    assert!(marked(&core, addr));
}
