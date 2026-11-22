//! The register maps the bridge computes with, each value cited: the PIO blocks' addresses that a stream reads or
//! writes, the DMA channel's `CTRL` fields and transfer requests, the PIO status fields, the pad and function fields,
//! I2C1's abort source, and the I2C driver's speed check.
//!
//! RP2350 Datasheet r8 is "DS" below: §2.2 for the base addresses (p. 30), §11.7 for the PIO registers (Table 1037,
//! p. 847 to 849), and §12.6.10 for the DMA registers (p. 1025 to 1052).

use crate::bridge::hardware::{Function, Isolation, PadControl};
use fw_protocol::{
    Block, Drive, Fifo, Input, Pace, PioReg, Pull, Schmitt, Size, Slew, Slot, Sm, Step,
};

/// The base address of each PIO block: `PIO0_BASE`, `PIO1_BASE`, `PIO2_BASE` (DS §2.2, p. 30).
const fn pio_base(block: Block) -> u32 {
    match block {
        Block::Pio0 => 0x5020_0000,
        Block::Pio1 => 0x5030_0000,
        Block::Pio2 => 0x5040_0000,
    }
}

/// `CTRL` (DS Table 1037).
const CTRL: u32 = 0x000;
/// `FDEBUG`.
const FDEBUG: u32 = 0x008;
/// `TXF0`; `TXF1` to `TXF3` follow every 4 bytes.
const TXF0: u32 = 0x010;
/// `RXF0`; `RXF1` to `RXF3` follow every 4 bytes.
const RXF0: u32 = 0x020;
/// `IRQ`.
const IRQ: u32 = 0x030;
/// `IRQ_FORCE`.
const IRQ_FORCE: u32 = 0x034;
/// `INPUT_SYNC_BYPASS`.
const INPUT_SYNC_BYPASS: u32 = 0x038;
/// `INSTR_MEM0`; `INSTR_MEM1` to `INSTR_MEM31` follow every 4 bytes.
const INSTR_MEM0: u32 = 0x048;
/// `SM0_CLKDIV`; each state machine's registers follow every [`SM_STRIDE`] bytes.
const SM0_CLKDIV: u32 = 0x0c8;
/// `SM0_EXECCTRL`.
const SM0_EXECCTRL: u32 = 0x0cc;
/// `SM0_SHIFTCTRL`.
const SM0_SHIFTCTRL: u32 = 0x0d0;
/// `SM0_INSTR`.
const SM0_INSTR: u32 = 0x0d8;
/// `SM0_PINCTRL`.
const SM0_PINCTRL: u32 = 0x0dc;
/// The distance between two state machines' registers: `SM1_CLKDIV` at 0x0e0 after `SM0_CLKDIV` at 0x0c8.
const SM_STRIDE: u32 = 0x18;
/// The distance between two FIFOs or two instruction slots.
const WORD: u32 = 4;

/// The address of a state machine's register whose state machine 0 copy is at `sm0`.
fn sm_reg(block: Block, sm: Sm, sm0: u32) -> u32 {
    pio_base(block) + sm0 + SM_STRIDE * u32::from(sm.get())
}

/// The address of the state machine's FIFO `fifo`.
pub(crate) fn fifo(block: Block, sm: Sm, fifo: Fifo) -> u32 {
    let first = match fifo {
        Fifo::Tx => TXF0,
        Fifo::Rx => RXF0,
    };
    pio_base(block) + first + WORD * u32::from(sm.get())
}

/// The address of the block's instruction slot `slot`.
pub(crate) fn instr_mem(block: Block, slot: Slot) -> u32 {
    pio_base(block) + INSTR_MEM0 + WORD * u32::from(slot.get())
}

/// The address of the state machine's `SMx_INSTR`.
pub(crate) fn sm_instr(block: Block, sm: Sm) -> u32 {
    sm_reg(block, sm, SM0_INSTR)
}

/// The address of the block's register `reg`.
pub(crate) fn pio_reg(block: Block, reg: PioReg) -> u32 {
    let base = pio_base(block);
    match reg {
        PioReg::Ctrl => base + CTRL,
        PioReg::Fdebug => base + FDEBUG,
        PioReg::IrqForce => base + IRQ_FORCE,
        PioReg::Irq => base + IRQ,
        PioReg::InputSyncBypass => base + INPUT_SYNC_BYPASS,
        PioReg::ClkDiv(sm) => sm_reg(block, sm, SM0_CLKDIV),
        PioReg::ExecCtrl(sm) => sm_reg(block, sm, SM0_EXECCTRL),
        PioReg::ShiftCtrl(sm) => sm_reg(block, sm, SM0_SHIFTCTRL),
        PioReg::PinCtrl(sm) => sm_reg(block, sm, SM0_PINCTRL),
    }
}

/// `CTRL.SM_ENABLE`, bits 3:0, one per state machine (DS §11.7, Table 1038, p. 852).
pub(crate) const SM_ENABLE: u32 = 0xF;

/// `SMx_EXECCTRL.EXEC_STALLED`, bit 31 (DS Table 1052, p. 856).
pub(crate) const EXEC_STALLED: u32 = 1 << 31;

/// `SMx_ADDR`, bits 4:0 (DS Table 1054).
pub(crate) const SM_ADDR: u32 = 0x1F;

/// `IRQ`, bits 7:0 (DS Table 1044, p. 854).
pub(crate) const IRQ_FLAGS: u32 = 0xFF;

/// The `GPIOBASE` value of a window from GPIO 16: bit 4, the only writable one (DS Table 1070, p. 865).
pub(crate) const GPIOBASE_16: u32 = 1 << 4;

/// `CHx_CTRL_TRIG.EN`, bit 0 (DS §12.6.10, Table 1259, p. 1041 to 1043).
pub(crate) const DMA_EN: u32 = 1;
/// `DATA_SIZE`, bits 3:2.
const DATA_SIZE_SHIFT: u32 = 2;
/// `INCR_READ`, bit 4.
const INCR_READ: u32 = 1 << 4;
/// `INCR_WRITE`, bit 6.
const INCR_WRITE: u32 = 1 << 6;
/// `CHAIN_TO`, bits 16:13; a channel that chains to itself chains to none.
pub(crate) const CHAIN_TO_SHIFT: u32 = 13;
/// The bits of `CHAIN_TO`.
pub(crate) const CHAIN_TO: u32 = 0xF << CHAIN_TO_SHIFT;
/// `TREQ_SEL`, bits 22:17.
const TREQ_SEL_SHIFT: u32 = 17;
/// `BUSY`, bit 26.
pub(crate) const DMA_BUSY: u32 = 1 << 26;
/// `WRITE_ERROR`, bit 29, cleared by writing 1.
pub(crate) const WRITE_ERROR: u32 = 1 << 29;
/// `READ_ERROR`, bit 30, cleared by writing 1.
pub(crate) const READ_ERROR: u32 = 1 << 30;

/// `CHx_TRANS_COUNT.COUNT`, bits 27:0, below `MODE` (DS Table 1258, p. 1040).
pub(crate) const COUNT: u32 = 0x0FFF_FFFF;

/// The `TREQ_SEL` of the first pacing timer, `TIMER0`; `TIMER1` to `TIMER3` follow (Table 1259, p. 1043).
const TREQ_TIMER0: u32 = 59;
/// The `TREQ_SEL` of no pacing: `PERMANENT`.
const TREQ_PERMANENT: u32 = 63;
/// The `TREQ_SEL` distance between two PIO blocks' requests: `PIO1_TX0` is 8 after `PIO0_TX0` at 0 (p. 1042).
const TREQ_PER_BLOCK: u32 = 8;
/// The `TREQ_SEL` offset of a block's RX requests: `PIO0_RX0` is 4.
const TREQ_RX: u32 = 4;

/// The `TREQ_SEL` of `pace`.
const fn treq(pace: Pace) -> u32 {
    match pace {
        Pace::Dreq(block, sm, fifo) => {
            let dir = match fifo {
                Fifo::Tx => 0,
                Fifo::Rx => TREQ_RX,
            };
            TREQ_PER_BLOCK * block as u32 + dir + sm.get() as u32
        }
        Pace::Timer(timer) => TREQ_TIMER0 + timer.get() as u32,
        Pace::None => TREQ_PERMANENT,
    }
}

/// The `DATA_SIZE` of `size`, which is also log2 of its bytes.
const fn data_size(size: Size) -> u32 {
    match size {
        Size::Byte => 0,
        Size::Halfword => 1,
        Size::Word => 2,
    }
}

/// The bytes of one transfer of `size`.
pub(crate) const fn size_bytes(size: Size) -> u32 {
    1 << data_size(size)
}

/// The fields of a channel's `CTRL` that a stream sets.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ctrl {
    /// The transfer size.
    pub(crate) size: Size,
    /// How the read address moves.
    pub(crate) read: Step,
    /// How the write address moves.
    pub(crate) write: Step,
    /// What paces it.
    pub(crate) pace: Pace,
    /// The channel it triggers when it finishes; its own number for none.
    pub(crate) chain_to: u8,
}

/// The increment bit `bit` if `step` increments.
const fn incr(step: Step, bit: u32) -> u32 {
    match step {
        Step::Fixed => 0,
        Step::Increment => bit,
    }
}

/// The `CTRL` value of `ctrl`: enabled, both error flags written 1 to clear them, priority normal, no ring, no byte
/// swap, no sniffing, IRQs not quiet.
pub(crate) const fn dma_ctrl(ctrl: Ctrl) -> u32 {
    DMA_EN
        | data_size(ctrl.size) << DATA_SIZE_SHIFT
        | incr(ctrl.read, INCR_READ)
        | incr(ctrl.write, INCR_WRITE)
        | (ctrl.chain_to as u32) << CHAIN_TO_SHIFT
        | treq(ctrl.pace) << TREQ_SEL_SHIFT
        | READ_ERROR
        | WRITE_ERROR
}

/// The `TIMERn` value of the fraction `x`/`y`: X in bits 31:16, Y in 15:0 (DS Table 1285, p. 1051).
pub(crate) const fn timer(x: u16, y: u16) -> u32 {
    (x as u32) << 16 | y as u32
}

/// `IC_TX_ABRT_SOURCE.ABRT_TXDATA_NOACK`, bit 3: the target didn't acknowledge a data byte (DS §12.2.17, p. 937).
pub(crate) const ABRT_TXDATA_NOACK: u32 = 1 << 3;

/// The pad register's value of `pad` (DS §9.11.3, Table 885, p. 705): `ISO` bit 8, `OD` bit 7 (0), `IE` bit 6, `DRIVE`
/// bits 5:4, `PUE` bit 3, `PDE` bit 2, `SCHMITT` bit 1, `SLEWFAST` bit 0.
pub(crate) const fn pad_bits(pad: PadControl) -> u32 {
    let iso = match pad.isolation {
        Isolation::Off => 0,
        Isolation::On => 1 << 8,
    };
    let ie = match pad.input {
        Input::Off => 0,
        Input::On => 1 << 6,
    };
    let drive = match pad.drive {
        Drive::Ma2 => 0,
        Drive::Ma4 => 1,
        Drive::Ma8 => 2,
        Drive::Ma12 => 3,
    } << 4;
    let pull = match pad.pull {
        Pull::None => 0,
        Pull::Up => 1 << 3,
        Pull::Down => 1 << 2,
        Pull::Keeper => 1 << 3 | 1 << 2,
    };
    let schmitt = match pad.schmitt {
        Schmitt::Off => 0,
        Schmitt::On => 1 << 1,
    };
    let slew = match pad.slew {
        Slew::Slow => 0,
        Slew::Fast => 1,
    };
    iso | ie | drive | pull | schmitt | slew
}

/// The `FUNCSEL` value of `function`: `NULL` 31, `pio0` 6, `pio1` 7, `pio2` 8 (DS §9.11.1, Table 683, p. 554).
pub(crate) const fn funcsel(function: Function) -> u8 {
    match function {
        Function::Null => 31,
        Function::Pio(Block::Pio0) => 6,
        Function::Pio(Block::Pio1) => 7,
        Function::Pio(Block::Pio2) => 8,
    }
}

/// Whether embassy-rp 0.10.0's I2C driver accepts the speed `speed` Hz at a `clk_peri` of `clk` Hz: the checks of
/// `set_config_inner` (`i2c.rs` lines 411 to 462) that can refuse a speed, by the same formulas; `new_inner` panics
/// on a refusal (line 405), so the bridge checks first. A speed of 0 would divide by zero (line 427).
///
/// The SDA hold check (lines 443 to 462) never refuses a speed these checks accept: below 1 MHz the hold count is
/// clk x 3 / 10^7 + 1 and the low count about 0.6 x clk / speed, so at least clk x 6 / 10^7 - 2; at 1 MHz, with clk
/// above 32 MHz, the hold count is clk x 3 / 2.5 x 10^7 + 1 against a low count of about clk x 6 / 10^7. A property
/// test compares this check with the driver's whole one.
pub(crate) const fn i2c_accepts(clk: u32, speed: u32) -> bool {
    if speed == 0 || speed > 1_000_000 {
        return false;
    }
    let (clk, speed) = (clk as u64, speed as u64);
    let period = (clk + speed / 2) / speed;
    let lcnt = period * 3 / 5;
    let hcnt = period - lcnt;
    // The driver checks both counts against both bounds; the low count is at least the high count wherever the high
    // count reaches 8, so the low count decides the upper bound and the high count the lower one.
    let counts_fit = lcnt <= 0xffff && hcnt >= 8;
    // Fast mode plus needs a clk_peri above 32 MHz (lines 449 to 452).
    counts_fit && (speed < 1_000_000 || clk > 32_000_000)
}
