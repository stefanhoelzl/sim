//! Firmware on the core exchanges two words with the external model, by the peripheral and by toggling pins.

use sim::memory::Bus;
use sim::signal::Digital;
use sim::time::{Clock, Freq};
use sim_engine::Translator;
use sim_model_bench::gpio::{IDR, MODE, SETCLR};
use sim_model_bench::link::{DATA as BYTE, STATUS};
use sim_model_cortex_m::{CortexM, CortexMConfig};

use super::board::{ANSWER, CLOCK, DATA, Rack, SELECT};
use super::{COMPLEMENT, FIRST, OPENING, SECOND, Way, ps};
use crate::gpio::desk::{BIT, FLASH, PORT, RAM, SHIFTER};

// The instructions of the programs, by their fields [DDI0553 rB.z §C2.4].
const fn movs(rd: u16, value: u16) -> u16 {
    0x2000 | rd << 8 | value
}
const fn subs(rd: u16, value: u16) -> u16 {
    0x3800 | rd << 8 | value
}
const fn cmp(rn: u16, value: u16) -> u16 {
    0x2800 | rn << 8 | value
}
const fn lsls(rd: u16, rm: u16, by: u16) -> u16 {
    by << 6 | rm << 3 | rd
}
const fn lsrs(rd: u16, rm: u16, by: u16) -> u16 {
    0x0800 | lsls(rd, rm, by)
}
const fn ands(rd: u16, rm: u16) -> u16 {
    0x4000 | rm << 3 | rd
}
const fn orrs(rd: u16, rm: u16) -> u16 {
    0x4300 | rm << 3 | rd
}
const fn str(rt: u16, rn: u16, offset: u32) -> u16 {
    0x6000 | (offset.to_le_bytes()[0] as u16) << 4 | rn << 3 | rt
}
const fn ldr(rt: u16, rn: u16, offset: u32) -> u16 {
    0x0800 | str(rt, rn, offset)
}
/// `stm r3!, {rt}`.
const fn keep(rt: u16) -> u16 {
    0xC300 | 1 << rt
}
const BKPT: u16 = 0xBE00;

/// `bne` at index `from` of a program to index `to`, before it.
fn bne(from: usize, to: usize) -> u16 {
    let back = u16::try_from(from + 2 - to).expect("a short branch");
    0xD100 | (0x100 - back)
}

/// Where the programs start, and their literals: port A, the peripheral, the RAM, the two words, and the value of
/// `SETCLR` that raises the clock and lowers the data line.
const CODE: u32 = FLASH + 0x100;
const LITERALS: u32 = FLASH + 0x180;
const WORDS: u32 = FIRST as u32 | (SECOND as u32) << 8;
const POOL: [u32; 5] = [PORT[0], SHIFTER, RAM, WORDS, 1 << CLOCK | 1 << (DATA + 16)];

/// `ldr rt, =POOL[k]` at index `at` of a program, whose base is the word of its address plus 4.
fn literal(rt: u16, k: u16, at: usize) -> u16 {
    let words = (0x80 - ((2 * at + 4) & !3)) / 4;
    0x4800 | rt << 8 | (u16::try_from(words).expect("a near literal") + k)
}

/// r1 port A, r3 the RAM, r5 the words, the pins in the way's mode, and select high.
fn prologue(way: Way) -> Vec<u16> {
    let mode = way.mode().to_le_bytes()[0].into();
    let mut code: Vec<u16> = [(1, 0), (2, 1), (3, 2), (5, 3)]
        .into_iter()
        .enumerate()
        .map(|(at, (rt, k))| literal(rt, k, at))
        .collect();
    code.extend([
        movs(0, mode),
        str(0, 1, MODE),
        movs(0, 1 << SELECT),
        str(0, 1, SETCLR),
    ]);
    code
}

/// Select low, and the end.
const EPILOGUE: [u16; 4] = [
    movs(0, 1 << SELECT),
    lsls(0, 0, 16),
    str(0, 1, SETCLR),
    BKPT,
];

/// Two words by the peripheral, whose `STATUS` it polls.
fn by_the_peripheral() -> Vec<u16> {
    let mut code = prologue(Way::Peripheral);
    code.push(movs(4, 2));
    let word = code.len();
    code.push(str(5, 2, BYTE));
    let poll = code.len();
    code.extend([ldr(0, 2, STATUS), cmp(0, 0)]);
    code.push(bne(code.len(), poll));
    code.extend([ldr(0, 2, BYTE), keep(0), lsrs(5, 5, 8), subs(4, 1)]);
    code.push(bne(code.len(), word));
    code.extend(EPILOGUE);
    code
}

/// Two words by toggling the pins: r0 a value of `SETCLR`, r2 the words left, r4 the bits left, r6 the answer, and r7
/// the answer's pin.
fn by_toggling_pins() -> Vec<u16> {
    let mut code = prologue(Way::Writes);
    code.extend([movs(2, 2), movs(7, 1 << ANSWER)]);
    let word = code.len();
    code.extend([movs(4, 8), movs(6, 0)]);
    let bit = code.len();
    // The rise with the word's lowest bit, which the carry takes: bcc past the high data line.
    code.extend([
        literal(0, 4, bit),
        lsrs(5, 5, 1),
        0xD300,
        movs(0, 1 << CLOCK | 1 << DATA),
    ]);
    code.push(str(0, 1, SETCLR));
    // The answer's pin, 2, to bit 7.
    code.extend([
        ldr(0, 1, IDR),
        lsrs(6, 6, 1),
        ands(0, 7),
        lsls(0, 0, 5),
        orrs(6, 0),
    ]);
    // The fall.
    code.extend([
        movs(0, 1 << CLOCK),
        lsls(0, 0, 16),
        str(0, 1, SETCLR),
        subs(4, 1),
    ]);
    code.push(bne(code.len(), bit));
    code.extend([keep(6), subs(2, 1)]);
    code.push(bne(code.len(), word));
    code.extend(EPILOGUE);
    code
}

/// Runs `program` to its end on a core at 160 MHz: the words the external model heard, and those the program kept.
fn firmware(program: &[u16]) -> (Vec<u8>, [u32; 2]) {
    let clock = Clock::new(Freq::from_hz(160_000_000).expect("160 MHz"), ps(0));
    let mut bus = Bus::<Rack<false>>::new(Rack::new(Digital::clock(clock)));
    let flash = bus.view_mut(FLASH).expect("the flash has a view");
    let mut put = |addr: u32, bytes: &[u8]| {
        let at = (addr - FLASH) as usize;
        flash[at..at + bytes.len()].copy_from_slice(bytes);
    };
    put(FLASH, &(RAM + 0x800).to_le_bytes());
    put(FLASH + 4, &(CODE + 1).to_le_bytes());
    let code: Vec<u8> = program.iter().flat_map(|half| half.to_le_bytes()).collect();
    assert!(code.len() <= (LITERALS - CODE) as usize);
    put(CODE, &code);
    put(LITERALS, POOL.map(u32::to_le_bytes).as_flattened());
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    let mut cpu = CortexM::new(config, bus, Translator::new().expect("a translator"));
    cpu.run_until(ps(100 * BIT));
    assert!(cpu.stop().is_some(), "the program ends at its breakpoint");
    let ram = cpu.bus().view(RAM).expect("the RAM has a view");
    let kept =
        [0, 4].map(|at| u32::from_le_bytes([ram[at], ram[at + 1], ram[at + 2], ram[at + 3]]));
    let words = cpu.bus().state().responder.words();
    (words.map(|word| word.0).collect(), kept)
}

/// Firmware exchanges the two words both ways: the external model hears equal words, and both read its answers.
#[test]
fn firmware_exchanges_two_words_both_ways() {
    let expected = (vec![FIRST, SECOND], [OPENING.into(), COMPLEMENT.into()]);
    assert_eq!(firmware(&by_the_peripheral()), expected);
    assert_eq!(firmware(&by_toggling_pins()), expected);
}
