//! The hardware test's PIO programs, the forced instructions and register values that configure a state machine for
//! them, and the register fields that the SWD driver's program builds its values from too (RP2350 Datasheet r8
//! §11.7, Tables 1038 and 1051 to 1056: `CTRL`, `SMx_CLKDIV`, `SMx_EXECCTRL`, `SMx_SHIFTCTRL`, and `SMx_PINCTRL`).
//!
//! The host writes each value through the PIO bridge: the program words with a stream to `InstrMem`, the registers
//! with one stream each to `PioReg`, and forced instructions with a stream to `SmInstr`.

use fw_protocol::{OutOfRange, Slot};
use pio::{InstructionOperands, JmpCondition, MovDestination, MovOperation, MovSource};
use pio::{Program, SetDestination, pio_asm};

/// The instruction slots of a PIO block.
pub(crate) const SLOTS: u8 = 32;
/// The address bits of a `jmp` instruction.
const JMP_ADDRESS: u16 = 0x1F;
/// The opcode bits of an instruction; a `jmp` has 0 there.
const OPCODE: u16 = 0xE000;

/// `SMx_CLKDIV`: the integer divisor (Table 1051).
const CLKDIV_INT: u32 = 16;
/// `SMx_EXECCTRL` (Table 1052): the bit `SIDE_EN` and the positions of the fields.
pub(crate) const SIDE_EN: u32 = 1 << 30;
const JMP_PIN: u32 = 24;
pub(crate) const WRAP_TOP: u32 = 12;
pub(crate) const WRAP_BOTTOM: u32 = 7;
/// `SMx_SHIFTCTRL` (Table 1053): changing `FJOIN_RX` flushes both FIFOs.
pub(crate) const FJOIN_RX: u32 = 1 << 31;
pub(crate) const OUT_SHIFTDIR_RIGHT: u32 = 1 << 19;
pub(crate) const IN_SHIFTDIR_RIGHT: u32 = 1 << 18;
pub(crate) const AUTOPULL: u32 = 1 << 17;
pub(crate) const AUTOPUSH: u32 = 1 << 16;
/// `SMx_PINCTRL` (Table 1056): the positions of the fields.
pub(crate) const SIDESET_COUNT: u32 = 29;
pub(crate) const SET_COUNT: u32 = 26;
pub(crate) const OUT_COUNT: u32 = 20;
pub(crate) const IN_BASE: u32 = 15;
pub(crate) const SIDESET_BASE: u32 = 10;
pub(crate) const SET_BASE: u32 = 5;
pub(crate) const OUT_BASE: u32 = 0;
/// `CTRL` (Table 1038): the positions of `SM_ENABLE` and of `SM_RESTART` above it.
pub(crate) const SM_ENABLE: u32 = 0;
pub(crate) const SM_RESTART: u32 = 4;

/// A program placed at a slot of a block's instruction memory: its words with every jump moved by the slot, and its
/// wrap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placed {
    /// The first slot, which is also the program's entry.
    pub(crate) origin: Slot,
    /// The instruction words.
    pub(crate) code: Vec<u16>,
    /// The slot execution wraps to.
    wrap_bottom: u8,
    /// The slot after which execution wraps.
    wrap_top: u8,
}

impl Placed {
    /// `program` placed at `origin`.
    ///
    /// # Errors
    ///
    /// [`OutOfRange`] if the program doesn't fit the instruction memory from `origin` on.
    pub(crate) fn new(
        program: &Program<{ SLOTS as usize }>,
        origin: Slot,
    ) -> Result<Self, OutOfRange> {
        let at = origin.get();
        if usize::from(at) + program.code.len() > usize::from(SLOTS) {
            return Err(OutOfRange);
        }
        Ok(Self {
            origin,
            code: program.code.iter().map(|&i| relocated(i, at)).collect(),
            wrap_bottom: at + program.wrap.target,
            wrap_top: at + program.wrap.source,
        })
    }

    /// `SMx_EXECCTRL` for the program, with `jmp_pin` as the pin of `jmp pin`.
    pub(crate) fn execctrl(&self, jmp_pin: u8) -> u32 {
        u32::from(jmp_pin) << JMP_PIN
            | u32::from(self.wrap_top) << WRAP_TOP
            | u32::from(self.wrap_bottom) << WRAP_BOTTOM
    }
}

/// `instruction` of a program placed at `origin`: a `jmp` targets its address plus `origin`.
fn relocated(instruction: u16, origin: u8) -> u16 {
    if instruction & OPCODE == 0 {
        instruction & !JMP_ADDRESS | (instruction + u16::from(origin)) & JMP_ADDRESS
    } else {
        instruction
    }
}

/// `SMx_CLKDIV` with the integer divisor `int` and no fraction; 0 divides by 65536.
pub(crate) fn clkdiv(int: u16) -> u32 {
    u32::from(int) << CLKDIV_INT
}

/// `SMx_SHIFTCTRL` of the I2C target: both shift registers shift left, so the first bit is the most significant, and
/// the ISR pushes itself every 32 bits.
pub(crate) const SHIFT_I2C: u32 = AUTOPUSH;

/// `SMx_SHIFTCTRL` of the other programs: its reset value, both shift registers shifting right, no automatic push or
/// pull.
pub(crate) const SHIFT_PLAIN: u32 = OUT_SHIFTDIR_RIGHT | IN_SHIFTDIR_RIGHT;

/// `SMx_PINCTRL` with `pin` as the one pin of `out`, `set`, and the base of `in`.
pub(crate) fn pinctrl(pin: u8) -> u32 {
    let pin = u32::from(pin);
    1 << SET_COUNT | 1 << OUT_COUNT | pin << IN_BASE | pin << SET_BASE | pin << OUT_BASE
}

/// `CTRL` that enables the state machines of `mask` and disables the others of the block, restarting the enabled
/// ones.
pub(crate) fn ctrl(mask: u8) -> u32 {
    u32::from(mask) << SM_ENABLE | u32::from(mask) << SM_RESTART
}

/// The forced instruction `set destination, data`.
pub(crate) const fn set(destination: SetDestination, data: u8) -> u16 {
    InstructionOperands::SET { destination, data }.encode()
}

/// The forced instruction `jmp address`.
pub(crate) const fn jmp(address: u8) -> u16 {
    InstructionOperands::JMP {
        condition: JmpCondition::Always,
        address,
    }
    .encode()
}

/// The forced instruction `push noblock`: it pushes what the ISR holds.
pub(crate) const PUSH_NOBLOCK: u16 = InstructionOperands::PUSH {
    if_full: false,
    block: false,
}
.encode();

/// The forced instruction `push`.
pub(crate) const PUSH: u16 = InstructionOperands::PUSH {
    if_full: false,
    block: true,
}
.encode();

/// The forced instruction `mov isr, x`.
pub(crate) const MOV_ISR_X: u16 = InstructionOperands::MOV {
    destination: MovDestination::ISR,
    op: MovOperation::None,
    source: MovSource::X,
}
.encode();

/// The I2C target on SDA, the pin that `in` and `out` start at, and SCL, the pin after it; `X` holds its 7-bit
/// address.
///
/// It waits for a START (SDA falls while SCL is high), shifts in the 7 address bits, and compares them with `X`; at
/// another address it waits for the next START, so the controller sees no acknowledgment. At its own address it
/// runs every following clock of SCL alike: while SCL is low it sets SDA's direction from the next bit of the TX
/// FIFO (1 pulls SDA low, 0 releases it), and while SCL is high it samples SDA into the RX FIFO. The host fills the
/// TX FIFO with the directions of a whole transfer, the R/W bit and the acknowledgments included, and ends them with
/// a released bit for the STOP.
pub(crate) fn i2c_target() -> Program<{ SLOTS as usize }> {
    pio_asm!(
        "start:",
        "    wait 1 pin 1",
        "    wait 1 pin 0",
        "    wait 0 pin 0",
        "    jmp pin address",
        "    jmp start",
        "address:",
        "    mov isr, null",
        "    set y, 6",
        "address_bit:",
        "    wait 0 pin 1",
        "    wait 1 pin 1",
        "    in pins, 1",
        "    jmp y-- address_bit",
        "    mov y, isr",
        "    jmp x!=y start",
        "    mov isr, null",
        ".wrap_target",
        "    pull",
        "    set y, 31",
        "bit:",
        "    wait 0 pin 1",
        "    out pindirs, 1",
        "    wait 1 pin 1",
        "    in pins, 1",
        "    jmp y-- bit",
        ".wrap",
    )
    .program
}

/// A loopback from the TX FIFO to the RX FIFO, one word at a time.
pub(crate) fn loopback() -> Program<{ SLOTS as usize }> {
    pio_asm!(
        ".wrap_target",
        "    pull",
        "    mov isr, osr",
        "    push",
        ".wrap",
    )
    .program
}

/// Pushes the empty ISR, a word of 0, at the pace of its clock.
pub(crate) fn pusher() -> Program<{ SLOTS as usize }> {
    pio_asm!(".wrap_target", "    push", ".wrap").program
}

/// Pushes the word `0xFFFF_FFEA` (the complement of 21) once, then halts.
pub(crate) fn emitter() -> Program<{ SLOTS as usize }> {
    pio_asm!(
        "    set x, 21",
        "    mov isr, ~x",
        "    push",
        "halt:",
        "    jmp halt",
    )
    .program
}

/// One instruction that changes nothing, so the state machine stays at its slot.
pub(crate) fn nop() -> Program<{ SLOTS as usize }> {
    pio_asm!(".wrap_target", "    nop", ".wrap").program
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(n: u8) -> Slot {
        Slot::try_from(n).expect("slot n exists")
    }

    #[test]
    fn a_program_fits_up_to_the_last_slot_and_one_slot_further_is_out_of_range() {
        let loopback = loopback();
        assert_eq!(loopback.code.len(), 3);
        let last = Placed::new(&loopback, slot(29)).expect("the loopback fits from slot 29");
        assert_eq!(
            (last.wrap_bottom, last.wrap_top),
            (29, 31),
            "it ends at slot 31, the last"
        );
        assert_eq!(
            Placed::new(&loopback, slot(30)),
            Err(OutOfRange),
            "it would end past slot 31"
        );
    }

    #[test]
    fn a_jump_moves_by_the_origin_and_other_instructions_stay() {
        let placed = Placed::new(&emitter(), slot(4)).expect("the emitter fits from slot 4");
        assert_eq!(placed.code[3], jmp(7), "jmp halt, at slot 3 of the program");
        assert_eq!(placed.code[..3], emitter().code[..3]);
        assert_eq!(
            relocated(jmp(31), 1),
            jmp(0),
            "the address wraps within the 32 slots"
        );
    }

    #[test]
    fn the_wrap_moves_by_the_origin_into_execctrl() {
        let loopback = Placed::new(&loopback(), slot(3)).expect("the loopback fits from slot 3");
        assert_eq!((loopback.wrap_bottom, loopback.wrap_top), (3, 5));
        assert_eq!(loopback.execctrl(7), 7 << 24 | 5 << 12 | 3 << 7);
    }

    #[test]
    fn the_i2c_target_fits_its_block_and_wraps_over_its_bit_loop() {
        let target =
            Placed::new(&i2c_target(), Slot::MIN).expect("the I2C target fits from slot 0");
        assert_eq!(target.code.len(), 21);
        assert_eq!((target.wrap_bottom, target.wrap_top), (14, 20));
        assert_eq!(target.code[3], 0x00C5, "jmp pin address");
    }

    #[test]
    fn the_i2c_target_waits_on_scl_as_the_pin_after_sda() {
        // `wait 1 pin 1`: opcode 001, polarity 1, source 01 (a pin relative to `IN_BASE`), index 1.
        let code = i2c_target().code;
        assert_eq!(code[0], 0x20A1);
        assert_eq!(
            [code[7], code[8], code[16], code[18]],
            [0x2021, 0x20A1, 0x2021, 0x20A1]
        );
    }

    #[test]
    fn register_values_follow_the_datasheet_tables() {
        assert_eq!(clkdiv(144), 0x0090_0000);
        assert_eq!(clkdiv(0), 0);
        assert_eq!(pinctrl(6), 0x0413_00C6);
        assert_eq!(ctrl(0b1001), 0x99);
        assert_eq!(
            (SHIFT_I2C, SHIFT_PLAIN, FJOIN_RX),
            (0x0001_0000, 0x000C_0000, 0x8000_0000)
        );
    }

    #[test]
    fn forced_instructions_encode_as_the_pio_assembler_does() {
        assert_eq!(set(SetDestination::X, 29), 0xE03D);
        assert_eq!(set(SetDestination::PINDIRS, 0), 0xE080);
        assert_eq!(jmp(0), 0x0000);
        assert_eq!((PUSH, PUSH_NOBLOCK), (0x8020, 0x8000));
        assert_eq!(MOV_ISR_X, 0xA0C1);
        assert_eq!(pusher().code.as_slice(), [PUSH]);
        assert_eq!(nop().code.as_slice(), [0xA042]);
    }
}
