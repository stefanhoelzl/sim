//! The engine's access on `WideCode` (specs/architecture/memory.md, "Coverage of generic code"), `Wide`'s windows and
//! bytes as plain RAMs, so that code runs there: guest code reaches each of the ten targets with a load and a store of
//! any alignment, `LDR` and `STR`, of one transfer and split; a bus fault, a store that changes translated code, of one
//! transfer and split, and a split that faults; the core's write over a mark in each target (one its target refuses
//! is code.rs's, on the ROM); and two chips of different layouts run in turns on translators of their own. What a target sees is
//! `Wide`'s, which runs no code; these tests read the values loaded and the bytes stored.

use crate::{STKERR, Timed, bkpt, locked_up};
use sim::CoreState;
use sim::Transfers;
use sim::memory::{Bus, Chip, Shape, Target, Width};
use sim::{AccessKind, Fault, FaultKind};
use sim_arch_armv8m::{Armv8m, Armv8mState};
use sim_engine::__private::{marked, stats};
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_test_support::wide::{WINDOWS, byte};

use crate::{arch, run};

sim_test_support::wide_code_chip!();

/// `LDR r1, [r0]` (T1, §C2.4.78), Load 3; `STR r1, [r2]` (T1, §C2.4.183) at cycle 3, Store 4; `BKPT #0` (§C2.4.25)
/// at 4, in target 0 at address 0.
const PROGRAM: [u16; 3] = [0x6801, 0x6011, 0xBE00];

/// The value of `width` at `offset` of target `index`'s RAM as `WideCode::bus` fills it.
fn value(index: usize, offset: u32, width: Width) -> u32 {
    (0..width.bytes()).fold(0, |value, k| {
        value | u32::from(byte(index, offset + k)) << (8 * k)
    })
}

/// A core at 0 of the chip `WideCode` whose target 0 holds [`PROGRAM`], r0 and r2 at `load` and `store`.
fn core(load: u32, store: u32) -> Timed<WideCode> {
    let mut wide = WideCode::bus();
    let code = PROGRAM.iter().flat_map(|h| h.to_le_bytes());
    for (at, byte) in wide
        .view_mut(0)
        .expect("target 0 has a view")
        .iter_mut()
        .zip(code)
    {
        *at = byte;
    }
    let mut state = Armv8mState {
        t: 1,
        ..Armv8mState::default()
    };
    (state.r[0], state.r[2]) = (load, store);
    crate::timed_of(arch(48), state, wide)
}

/// The bytes of target `index` of `core`'s chip.
fn bytes(core: &Timed<WideCode>, index: usize) -> &[u8] {
    core.bus()
        .view(WINDOWS[index].0)
        .expect("each window has a view")
}

/// The word at `offset` of target `index`'s RAM.
fn word(core: &Timed<WideCode>, index: usize, offset: usize) -> u32 {
    let bytes = bytes(core, index);
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("four bytes at the offset"),
    )
}

/// Each target, from guest code: the `LDR` reads its word at its offset, the `STR` writes it 0x20 bytes on, each one
/// transfer.
#[test]
fn a_load_and_a_store_of_one_transfer_reach_each_target() {
    let mut translator = Translator::new().expect("the translator builds");
    for (index, (base, _)) in WINDOWS.into_iter().enumerate() {
        let mut core = core(base + 0x20, base + 0x40);
        let end = run(&mut translator, &mut core, 1000);
        assert_eq!(end, bkpt(4), "{index}");
        let loaded = value(index, 0x20, Width::W32);
        assert_eq!(
            (core.state().r[1], word(&core, index, 0x40)),
            (loaded, loaded)
        );
    }
}

/// An unaligned word, loaded and stored in each target, split into its transfers: the value loaded and the bytes
/// stored.
#[test]
fn an_unaligned_load_and_store_take_their_transfers_in_each_target() {
    let mut translator = Translator::new().expect("the translator builds");
    for (index, (base, _)) in WINDOWS.into_iter().enumerate() {
        let mut core = core(base + 0x21, base + 0x43);
        let end = run(&mut translator, &mut core, 1000);
        assert_eq!(end, bkpt(4), "{index}");
        let loaded = value(index, 0x21, Width::W32);
        let stored = (word(&core, index, 0x40) >> 24) | (word(&core, index, 0x44) << 8);
        assert_eq!((core.state().r[1], stored), (loaded, loaded));
    }
}

/// CFSR after a precise data bus fault: PRECISERR and BFARVALID, BFAR the fault's address [DDI0553 rB.z §D1.2.7
/// p.1467-1469, §D1.2.6 p.1466]; the fault, escalated, whose frame, at SP 0 less 0x20, where no window lies, can't be
/// stacked, STKERR; the `HardFault` taken, its vector at VTOR 0 a window's pattern with bit 0 clear, so that its first
/// instruction raises INVSTATE [DDI0553 rB.z §D1.2.270 p.1898], which locks up (`locked_up`).
const PRECISE: u32 = 1 << 9 | 1 << 15 | STKERR | 1 << 17;

/// A load and a store no window holds fault on the bus at their address; nothing is written.
#[test]
fn a_load_and_a_store_past_the_windows_fault_on_the_bus() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut load = core(0x1000_0000, 0x40);
    let read = Fault {
        kind: FaultKind::Bus,
        addr: 0x1000_0000,
        access: AccessKind::Read,
    };
    let fault = locked_up();
    assert_eq!(run(&mut translator, &mut load, 1000), fault);
    assert_eq!((load.state().cfsr, load.state().bfar), (PRECISE, read.addr));
    let mut store = core(0x20, 0x0900_0100);
    let write = Fault {
        kind: FaultKind::Bus,
        addr: 0x0900_0100,
        access: AccessKind::Write,
    };
    let fault = locked_up();
    assert_eq!(run(&mut translator, &mut store, 1000), fault);
    assert_eq!(
        (store.state().cfsr, store.state().bfar),
        (PRECISE, write.addr)
    );
    assert_eq!(store.state().r[1], value(0, 0x20, Width::W32));
}

/// An unaligned load whose second transfer lies past target 9's window faults at its address after its first transfer;
/// a store there writes its first transfer and faults.
#[test]
fn a_split_access_past_a_window_faults_after_its_first_transfer() {
    let (base, size) = WINDOWS[9];
    let last = base + size - 2;
    let mut translator = Translator::new().expect("the translator builds");
    let mut load = core(last, 0x40);
    let read = Fault {
        kind: FaultKind::Bus,
        addr: last,
        access: AccessKind::Read,
    };
    let fault = locked_up();
    assert_eq!(run(&mut translator, &mut load, 1000), fault);
    assert_eq!((load.state().cfsr, load.state().bfar), (PRECISE, read.addr));
    let mut store = core(0x20, last);
    let write = Fault {
        kind: FaultKind::Bus,
        addr: last,
        access: AccessKind::Write,
    };
    let fault = locked_up();
    assert_eq!(run(&mut translator, &mut store, 1000), fault);
    assert_eq!(
        (store.state().cfsr, store.state().bfar),
        (PRECISE, write.addr)
    );
    let loaded = value(0, 0x20, Width::W32);
    let bytes = &bytes(&store, 9)[(size - 2) as usize..];
    assert_eq!(bytes, &loaded.to_le_bytes()[..2]);
}

/// The core of [`core`] whose `LDR` loads `code` from target 0 at 0x20.
fn changing(store: u32, code: u32) -> Timed<WideCode> {
    let mut changing = core(0x20, store);
    let ram = changing.bus_mut().view_mut(0).expect("target 0 has a view");
    ram[0x20..0x24].copy_from_slice(&code.to_le_bytes());
    changing
}

/// A store of one transfer over the `BKPT`, which the translator fetched, writes `MOVS r3, #1` (T1, §C2.4.119) and a
/// `BKPT` in its place: the run goes on with the new code at the next instruction, after a flush.
#[test]
fn a_store_of_one_transfer_over_the_code_changes_it_at_the_next_instruction() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = changing(4, 0xBE00_2301);
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!((end, core.state().r[3]), (bkpt(6), 1));
    assert_eq!(stats(&translator).flushes, 2);
}

/// An unaligned store over the `BKPT` at 4, a byte at 5, a halfword at 6, and a byte at 8, makes the halfwords
/// `MOVS r3, #0` (T1, §C2.4.119) and `BKPT`: the run goes on with them at the next instruction, after a flush.
#[test]
fn a_split_store_over_the_code_changes_it_at_the_next_instruction() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = changing(5, 0x00BE_0023);
    core.state_mut().r[3] = 5;
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!((end, core.state().r[3]), (bkpt(6), 0));
    assert_eq!(stats(&translator).flushes, 2);
}

/// A second chip, of another layout: one RAM at `0x2000_0000` that holds the code.
struct Narrow;

impl Chip for Narrow {
    type State = Ram<0x100>;
    const TARGETS: &'static [Target<Ram<0x100>>] = &[Target {
        base: 0x2000_0000,
        shape: Shape::of::<Ram<0x100>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): each of `WideCode`'s a RAM
/// of its window's size, and the second chip's its RAM's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let wide: Vec<Shape> = WideCode::TARGETS.iter().map(|t| t.shape).collect();
    assert_eq!(
        wide,
        [
            Shape::of::<Ram<{ WINDOWS[0].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[1].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[2].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[3].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[4].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[5].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[6].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[7].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[8].1 }>>(),
            Shape::of::<Ram<{ WINDOWS[9].1 }>>()
        ]
    );
    assert_eq!(Narrow::TARGETS[0].shape, Shape::of::<Ram<0x100>>());
}

/// A translator shows its engine, whatever its chip type.
#[test]
fn a_translator_s_debug_shows_its_engine() {
    let translator = Translator::<Armv8m, Narrow>::new().expect("the translator builds");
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
fn counting<C: Chip>(bus: Bus<C>, pc: u32, counter: u32) -> Timed<C> {
    let mut state = Armv8mState {
        t: 1,
        pc,
        ..Armv8mState::default()
    };
    state.r[0] = counter;
    crate::timed_of(arch(48), state, bus)
}

/// `WideCode` with [`COUNT`] at 0 and its counter in target 3, and the second chip with it at its base and its counter
/// 0x80 bytes on, each on a translator of its own, run in turns of 128 cycles: each counter holds its start plus the
/// count of its chip's loops, and each core's r1 the same.
#[test]
fn two_chips_of_other_layouts_run_in_turns_on_translators_of_their_own() {
    let code: Vec<u8> = COUNT.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut chip = WideCode::bus();
    chip.view_mut(0).expect("target 0 has a view")[..8].copy_from_slice(&code);
    let counter = WINDOWS[3].0 + 0x80;
    let mut big = counting(chip, 0, counter);
    let mut narrow = Bus::<Narrow>::new(Ram);
    narrow
        .view_mut(0x2000_0000)
        .expect("the narrow chip's RAM has a view")[..8]
        .copy_from_slice(&code);
    let mut small = counting(narrow, 0x2000_0000, 0x2000_0080);
    let (mut on_big, mut on_small) = (
        Translator::new().expect("the translator builds"),
        Translator::new().expect("the translator builds"),
    );
    for turn in 1..=10 {
        assert_eq!(run(&mut on_big, &mut big, 128 * turn), CoreState::Running);
        assert_eq!(
            run(&mut on_small, &mut small, 128 * turn),
            CoreState::Running
        );
    }
    let start = value(3, 0x80, Width::W32);
    assert_eq!(
        (word(&big, 3, 0x80), big.state().r[1]),
        (start + 10, start + 10)
    );
    let ram = small
        .bus()
        .view(0x2000_0000)
        .expect("the narrow chip's RAM has a view");
    let count = u32::from_le_bytes(
        ram[0x80..0x84]
            .try_into()
            .expect("the counter's four bytes"),
    );
    assert_eq!((count, small.state().r[1]), (10, 10));
}

/// `BKPT #0` (§C2.4.25), little-endian.
const BKPT: [u8; 2] = [0x00, 0xBE];

/// The probe: a BKPT in target 0 at 0xF0, never written, which a test runs to read the key.
const PROBE: u32 = 0xF0;

/// A core on `wide` with the probe's BKPT, and the BKPT at each offset of `marks` in target `index`.
fn marking(mut wide: Bus<WideCode>, index: usize, marks: &[u32]) -> Timed<WideCode> {
    wide.view_mut(0).expect("target 0 has a view")[PROBE as usize..][..2].copy_from_slice(&BKPT);
    for &offset in marks {
        let bytes = wide
            .view_mut(WINDOWS[index].0)
            .expect("each window has a view");
        bytes[offset as usize..][..2].copy_from_slice(&BKPT);
    }
    let state = Armv8mState {
        t: 1,
        ..Armv8mState::default()
    };
    crate::timed_of(arch(48), state, wide)
}

/// Runs the BKPT at `pc`, which marks its halfword.
fn translate(translator: &mut Translator<Armv8m, WideCode>, core: &mut Timed<WideCode>, pc: u32) {
    core.jump(pc);
    let deadline = core.now().get() + 100;
    assert_eq!(run(translator, core, deadline), bkpt(pc));
}

/// Writes `value` of `width` at `addr` through the core's write, each transfer, and gives whether the code changed:
/// whether the probe's run flushes `translator`. The write's fault, if any.
fn written(
    translator: &mut Translator<Armv8m, WideCode>,
    core: &mut Timed<WideCode>,
    (addr, width, value): (u32, Width, u32),
) -> (Result<(), Fault>, bool) {
    let done = Transfers::split(addr, width).write(value, |t, v| core.write(t, v));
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
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = marking(WideCode::bus(), index, &[0x10]);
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
        assert_eq!(bytes(&core, index)[0x11], 0x41, "{index}");
    }
}

// A write over a marked halfword that its target refuses: no target of `WideCode` refuses one, since each backs its
// whole window; code.rs, `a_refused_write_over_translated_code_is_a_bus_fault_and_keeps_the_key`, holds the same
// assertions on the ROM.
