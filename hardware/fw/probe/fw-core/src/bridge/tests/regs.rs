//! The register values the bridge computes, against RP2350 Datasheet r8.

use crate::bridge::regs::{Ctrl, dma_ctrl, fifo, instr_mem, pio_reg, sm_instr, timer};
use crate::bridge::{Function, Isolation, PadControl};
use fw_protocol::{
    Block, Drive, Fifo, Input, Pace, PioReg, Pull, Schmitt, Size, Slew, Slot, Sm, Step,
};

fn sm(n: u8) -> Sm {
    Sm::try_from(n).expect("sm n exists")
}

#[test]
fn each_pio_block_has_its_base_address() {
    assert_eq!(pio_reg(Block::Pio0, PioReg::Ctrl), 0x5020_0000);
    assert_eq!(pio_reg(Block::Pio1, PioReg::Ctrl), 0x5030_0000);
    assert_eq!(pio_reg(Block::Pio2, PioReg::Ctrl), 0x5040_0000);
}

#[test]
fn the_fifos_are_one_word_per_state_machine_from_txf0_and_rxf0() {
    assert_eq!(fifo(Block::Pio0, sm(0), Fifo::Tx), 0x5020_0010);
    assert_eq!(fifo(Block::Pio0, sm(3), Fifo::Tx), 0x5020_001C);
    assert_eq!(fifo(Block::Pio0, sm(0), Fifo::Rx), 0x5020_0020);
    assert_eq!(fifo(Block::Pio0, sm(3), Fifo::Rx), 0x5020_002C);
}

#[test]
fn the_instruction_slots_are_one_word_each_from_instr_mem0() {
    assert_eq!(instr_mem(Block::Pio0, Slot::MIN), 0x5020_0048);
    assert_eq!(instr_mem(Block::Pio0, Slot::MAX), 0x5020_00C4);
}

#[test]
fn each_state_machines_registers_follow_every_0x18_bytes() {
    let at = |reg| pio_reg(Block::Pio0, reg) - 0x5020_0000;
    assert_eq!(
        [
            PioReg::ClkDiv(sm(0)),
            PioReg::ExecCtrl(sm(0)),
            PioReg::ShiftCtrl(sm(0)),
            PioReg::PinCtrl(sm(0))
        ]
        .map(at),
        [0x0C8, 0x0CC, 0x0D0, 0x0DC]
    );
    assert_eq!(
        [
            PioReg::ClkDiv(sm(3)),
            PioReg::ExecCtrl(sm(3)),
            PioReg::ShiftCtrl(sm(3)),
            PioReg::PinCtrl(sm(3))
        ]
        .map(at),
        [0x110, 0x114, 0x118, 0x124]
    );
    assert_eq!(sm_instr(Block::Pio0, sm(0)), 0x5020_00D8);
    assert_eq!(sm_instr(Block::Pio0, sm(3)), 0x5020_0120);
}

#[test]
fn the_block_registers_a_stream_may_write_are_at_their_offsets() {
    let at = |reg| pio_reg(Block::Pio2, reg) - 0x5040_0000;
    assert_eq!(
        [
            PioReg::Ctrl,
            PioReg::Fdebug,
            PioReg::Irq,
            PioReg::IrqForce,
            PioReg::InputSyncBypass
        ]
        .map(at),
        [0x000, 0x008, 0x030, 0x034, 0x038]
    );
}

#[test]
fn a_dma_ctrl_sets_en_the_size_the_increments_the_chain_the_request_and_clears_the_errors() {
    let ctrl = Ctrl {
        size: Size::Halfword,
        read: Step::Increment,
        write: Step::Increment,
        pace: Pace::Dreq(Block::Pio1, sm(2), Fifo::Tx),
        chain_to: 3,
    };
    let expected = 1 | 1 << 2 | 1 << 4 | 1 << 6 | 3 << 13 | 10 << 17 | 1 << 29 | 1 << 30;
    assert_eq!(dma_ctrl(ctrl), expected);
    let fixed = Ctrl {
        size: Size::Byte,
        read: Step::Fixed,
        write: Step::Fixed,
        pace: Pace::Dreq(Block::Pio0, sm(0), Fifo::Rx),
        chain_to: 0,
    };
    assert_eq!(dma_ctrl(fixed), 1 | 4 << 17 | 1 << 29 | 1 << 30);
}

#[test]
fn a_pacing_timer_holds_x_in_its_high_half_and_y_in_its_low_half() {
    assert_eq!(timer(1, 0xFFFF), 0x0001_FFFF);
}

#[test]
fn the_pad_register_holds_each_field_at_its_bit() {
    let pad = |pull, drive, slew, schmitt, input, isolation| {
        PadControl::bits(PadControl {
            pull,
            drive,
            slew,
            schmitt,
            input,
            isolation,
        })
    };
    let off = (Slew::Slow, Schmitt::Off, Input::Off, Isolation::Off);
    let bits = |pull, drive| pad(pull, drive, off.0, off.1, off.2, off.3);
    assert_eq!(bits(Pull::None, Drive::Ma2), 0);
    assert_eq!(bits(Pull::Up, Drive::Ma4), 1 << 3 | 1 << 4);
    assert_eq!(bits(Pull::Down, Drive::Ma8), 1 << 2 | 2 << 4);
    assert_eq!(bits(Pull::Keeper, Drive::Ma12), 3 << 2 | 3 << 4);
    let on = pad(
        Pull::None,
        Drive::Ma2,
        Slew::Fast,
        Schmitt::On,
        Input::On,
        Isolation::On,
    );
    assert_eq!(on, 1 | 1 << 1 | 1 << 6 | 1 << 8);
}

#[test]
fn funcsel_selects_null_or_a_pio_block() {
    assert_eq!(
        [
            Function::Null,
            Function::Pio(Block::Pio0),
            Function::Pio(Block::Pio1),
            Function::Pio(Block::Pio2)
        ]
        .map(Function::bits),
        [31, 6, 7, 8]
    );
}
