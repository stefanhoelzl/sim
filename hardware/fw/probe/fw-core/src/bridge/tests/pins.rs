//! The pin ops: ownership per pin and block, the fixed pins, GPIOBASE, and the pad and function writes.

use super::fake::{Clock, Event};
use super::{Rig, pins};
use crate::bridge::hardware::{ASSIGNED_PAD, BOOT_PAD};
use crate::bridge::{Function, Isolation, PadControl, ReadReg, WriteReg};
use fw_protocol::{Block, Drive, GpioBase, Input, Op, OpResult, Pull, Schmitt, Slew};
use std::vec::Vec;

fn assign(ns: &[u8], block: Block) -> Op<'static> {
    Op::PinAssign {
        pins: pins(ns),
        block,
    }
}

fn release(ns: &[u8]) -> Op<'static> {
    Op::PinRelease { pins: pins(ns) }
}

fn pad_config(ns: &[u8]) -> Op<'static> {
    Op::PadConfig {
        pins: pins(ns),
        pull: Pull::Up,
        drive: Drive::Ma12,
        slew: Slew::Fast,
        schmitt: Schmitt::Off,
        input: Input::Off,
    }
}

/// The calls that write `GPIOBASE`.
fn base_writes(events: &[Event]) -> std::vec::Vec<Event> {
    events
        .iter()
        .filter(|e| matches!(e, Event::Write(WriteReg::PioGpioBase(_), _)))
        .cloned()
        .collect()
}

#[test]
fn every_pin_op_refuses_the_fixed_pins_2_3_and_25() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    for fixed in [2, 3, 25] {
        assert_eq!(
            rig.one(assign(&[6, fixed], Block::Pio0)),
            OpResult::FixedPin
        );
        assert_eq!(rig.one(release(&[fixed])), OpResult::FixedPin);
        assert_eq!(rig.one(pad_config(&[fixed])), OpResult::FixedPin);
    }
    assert_eq!(rig.hw.take(), [], "no pin changed");
}

#[test]
fn a_pin_assign_selects_the_block_and_starts_the_pad_at_4_ma_slow_input_on_isolation_off() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(
        rig.one(assign(&[6, 7], Block::Pio1)),
        OpResult::GpioBase(GpioBase::Gpio0)
    );
    let pad = PadControl {
        pull: Pull::None,
        drive: Drive::Ma4,
        slew: Slew::Slow,
        schmitt: Schmitt::On,
        input: Input::On,
        isolation: Isolation::Off,
    };
    assert_eq!(ASSIGNED_PAD, pad);
    assert_eq!(
        rig.hw.take(),
        [
            Event::Funcsel(6, Function::Pio(Block::Pio1)),
            Event::Pad(6, pad),
            Event::Funcsel(7, Function::Pio(Block::Pio1)),
            Event::Pad(7, pad),
        ]
    );
}

#[test]
fn a_pin_another_block_holds_answers_pin_taken() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(assign(&[6], Block::Pio0));
    rig.hw.take();
    assert_eq!(rig.one(assign(&[5, 6], Block::Pio2)), OpResult::PinTaken);
    assert_eq!(rig.hw.take(), []);
    assert_eq!(
        rig.one(assign(&[6], Block::Pio0)),
        OpResult::GpioBase(GpioBase::Gpio0),
        "the block that holds it may assign it again"
    );
}

#[test]
fn a_released_pin_is_free_for_another_block() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(assign(&[6], Block::Pio0));
    rig.one(release(&[6]));
    assert_eq!(
        rig.one(assign(&[6], Block::Pio2)),
        OpResult::GpioBase(GpioBase::Gpio0)
    );
}

#[test]
fn pins_15_and_16_keep_gpiobase_0() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(
        rig.one(assign(&[15, 16], Block::Pio0)),
        OpResult::GpioBase(GpioBase::Gpio0)
    );
    assert_eq!(base_writes(&rig.hw.take()), []);
}

#[test]
fn pin_31_keeps_gpiobase_0_and_pin_32_sets_16() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(
        rig.one(assign(&[31], Block::Pio0)),
        OpResult::GpioBase(GpioBase::Gpio0)
    );
    assert_eq!(
        rig.one(assign(&[32], Block::Pio0)),
        OpResult::GpioBase(GpioBase::Gpio16)
    );
    assert_eq!(
        base_writes(&rig.hw.take()),
        [Event::Write(WriteReg::PioGpioBase(Block::Pio0), 1 << 4)]
    );
}

#[test]
fn pins_below_16_and_from_32_in_one_block_answer_window_conflict() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(
        rig.one(assign(&[15, 32], Block::Pio0)),
        OpResult::WindowConflict
    );
    rig.one(assign(&[16], Block::Pio0));
    assert_eq!(
        rig.one(assign(&[47], Block::Pio0)),
        OpResult::GpioBase(GpioBase::Gpio16),
        "16 to 47 fit the window from 16"
    );
    assert_eq!(
        rig.one(assign(&[15], Block::Pio0)),
        OpResult::WindowConflict
    );
}

#[test]
fn a_pin_assign_that_changes_gpiobase_while_a_state_machine_runs_answers_block_running() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(assign(&[20], Block::Pio1));
    rig.hw.pio_ctrl[1] = 0b0100;
    rig.hw.take();
    assert_eq!(rig.one(assign(&[40], Block::Pio1)), OpResult::BlockRunning);
    assert_eq!(rig.hw.take(), [Event::Read(ReadReg::PioCtrl(Block::Pio1))]);
    assert_eq!(
        rig.one(assign(&[21], Block::Pio1)),
        OpResult::GpioBase(GpioBase::Gpio0),
        "no change of GPIOBASE"
    );
}

#[test]
fn a_pin_release_returns_the_pins_to_the_boot_pad_state() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(assign(&[6], Block::Pio0));
    rig.hw.take();
    assert_eq!(rig.one(release(&[6, 9])), OpResult::Done);
    // An isolated pad keeps the controls it latched (RP2350 Datasheet r8 §9.7, p. 544): GPIO 9 was isolated, so its
    // fields reach it only with ISO off, and the second write latches them.
    let open = PadControl {
        isolation: Isolation::Off,
        ..BOOT_PAD
    };
    assert_eq!(
        rig.hw.take(),
        [
            Event::Funcsel(6, Function::Null),
            Event::Pad(6, open),
            Event::Pad(6, BOOT_PAD),
            Event::Funcsel(9, Function::Null),
            Event::Pad(9, open),
            Event::Pad(9, BOOT_PAD),
        ]
    );
}

#[test]
fn a_pin_release_that_changes_gpiobase_writes_it_and_answers_block_running_while_a_state_machine_runs()
 {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(assign(&[20, 40], Block::Pio2));
    rig.hw.pio_ctrl[2] = 1;
    rig.hw.take();
    assert_eq!(rig.one(release(&[40])), OpResult::BlockRunning);
    assert_eq!(
        rig.hw.take(),
        [Event::Read(ReadReg::PioCtrl(Block::Pio2))],
        "the refusal changes nothing"
    );
    assert_eq!(rig.one(release(&[20])), OpResult::Done, "GPIOBASE stays 16");
    rig.hw.pio_ctrl[2] = 0;
    rig.hw.take();
    assert_eq!(rig.one(release(&[40])), OpResult::Done);
    assert_eq!(
        base_writes(&rig.hw.take()),
        [Event::Write(WriteReg::PioGpioBase(Block::Pio2), 0)]
    );
}

#[test]
fn a_refused_release_of_pins_of_two_blocks_releases_neither() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(assign(&[6], Block::Pio0));
    rig.one(assign(&[40], Block::Pio2));
    rig.hw.pio_ctrl[2] = 1;
    rig.hw.take();
    assert_eq!(rig.one(release(&[6, 40])), OpResult::BlockRunning);
    let changes: Vec<Event> = rig
        .hw
        .take()
        .into_iter()
        .filter(|event| !matches!(event, Event::Read(_)))
        .collect();
    assert_eq!(changes, [], "no write, no pad, no function");
    assert_eq!(
        rig.one(assign(&[6], Block::Pio2)),
        OpResult::PinTaken,
        "PIO0 still holds GPIO 6"
    );
}

#[test]
fn a_pad_config_sets_every_field_and_keeps_the_pins_isolation() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(assign(&[6], Block::Pio0));
    rig.hw.take();
    assert_eq!(rig.one(pad_config(&[6, 9])), OpResult::Done);
    let pad = |isolation| PadControl {
        pull: Pull::Up,
        drive: Drive::Ma12,
        slew: Slew::Fast,
        schmitt: Schmitt::Off,
        input: Input::Off,
        isolation,
    };
    // GPIO 9 is isolated, so its fields reach the pad only with ISO off, and the second write latches them (RP2350
    // Datasheet r8 §9.7, p. 544).
    assert_eq!(
        rig.hw.take(),
        [
            Event::Pad(6, pad(Isolation::Off)),
            Event::Pad(9, pad(Isolation::Off)),
            Event::Pad(9, pad(Isolation::On))
        ]
    );
}

#[test]
fn the_boot_pad_state_is_input_on_pulls_off_isolation_on() {
    assert_eq!(
        BOOT_PAD,
        PadControl {
            pull: Pull::None,
            drive: Drive::Ma4,
            slew: Slew::Slow,
            schmitt: Schmitt::On,
            input: Input::On,
            isolation: Isolation::On,
        }
    );
    assert_eq!(BOOT_PAD.bits(), 0x152, "ISO, IE, 4 mA, Schmitt");
}

#[test]
fn stop_all_returns_assigned_pins_and_gpiobase_to_boot() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(assign(&[40], Block::Pio1));
    rig.one(Op::StopAll);
    assert_eq!(
        rig.one(assign(&[40], Block::Pio0)),
        OpResult::GpioBase(GpioBase::Gpio16),
        "no block holds GPIO 40 after StopAll"
    );
    assert_eq!(
        rig.one(assign(&[10], Block::Pio1)),
        OpResult::GpioBase(GpioBase::Gpio0),
        "PIO1 holds nothing"
    );
}
