//! Step 1, the I2C loopback (hardware-test.md "The hardware test"): I2C1 on GPIO 2 and 3 drives a PIO I2C target on GPIO 6
//! (SDA) and 7 (SCL), wired to them on the module, at 10 kHz with the pads' own pull-ups.
//!
//! The target ([`i2c_target`]) acknowledges its address and then drives SDA's direction from its TX FIFO and samples
//! SDA into its RX FIFO, one bit per clock of SCL. The host keeps the target's register file of 4 bytes. For each
//! transfer it re-arms the target (flushes its FIFOs and jumps it to its entry) and fills its TX FIFO with the
//! directions of the whole transfer. After a write it reads the samples back: the R/W bit, the acknowledgments, the
//! bytes, and SDA low at the STOP. It records the bytes of the samples as the register file, and a read drives them
//! back, so the read returns what the write wrote.
//!
//! ```text
//!  I2cWrite ──► target samples ──► RX FIFO ──► arena ──► BufRead ──► register file (host)
//!                                                                           │
//!  I2cRead  ◄── target drives SDA ◄── TX FIFO ◄── directions of the bytes ◄─┘
//! ```

use super::Lab;
use super::expect::Expect;
use super::plan::{Action, Batch, Check, Line, Planned, SHORT, Setup, Spec, arena, bytes, rx, tx};
use crate::program::{FJOIN_RX, PUSH_NOBLOCK, SHIFT_I2C, clkdiv, i2c_target, jmp, pinctrl, set};
use fw_protocol::{
    Block, Endpoint, Fifo, GpioBase, Hz, Nack, Op, OpResult, Pace, PioReg, Slot, Sm,
};
use pio::SetDestination;
use std::iter::once;

/// The target's block and state machine.
const BLOCK: Block = Block::Pio0;
const SM: Sm = Sm::MIN;
/// The target's pins: SDA, wired to GPIO 2, and SCL, the pin after it, wired to GPIO 3.
const SDA: u8 = 6;
const SCL: u8 = SDA + 1;
const PINS: u64 = 1 << SDA | 1 << SCL;
/// The target's address, and an address no target on the bus has.
const ADDRESS: u8 = 0x1D;
const UNMATCHED: u8 = 0x1C;
/// The bus clock: the internal pull-ups are too weak for standard mode (hardware-test.md "The hardware test").
const SPEED: Hz = Hz::new(10_000);
/// The target's clock divider: 1 MHz at `clk_sys` 144 MHz, well above the bus clock.
const DIVIDER: u16 = 144;
/// What the controller writes to the register file, and reads back from it.
const WRITTEN: [u8; 4] = [0xA5, 0x3C, 0x00, 0xFF];
/// Where the directions and the samples go in the arena.
const TX_AT: u32 = 0x100;
const RX_AT: u32 = 0x200;
/// Where the `SHIFTCTRL` values of a re-arm go.
const REARM_AT: u32 = 0x0B0;
/// The bits of a FIFO word.
const WORD: usize = 32;
/// The bits of a byte on the bus with its acknowledgment.
const BYTE_BITS: usize = 9;
/// The bits before a transfer's first byte: the R/W bit and the address's acknowledgment.
const HEAD_BITS: usize = 2;

/// The checks of step 1.
pub(super) fn checks(lab: &Lab) -> Vec<Check> {
    vec![setup(lab), write_and_read(lab), unmatched(lab)]
}

/// I2C1 at 10 kHz, the target's pins with their pull-ups, and the target loaded, configured, and enabled.
fn setup(lab: &Lab) -> Check {
    let target = Setup {
        block: BLOCK,
        sm: SM,
        program: i2c_target(),
        slot: Slot::MIN,
        clkdiv: clkdiv(DIVIDER),
        jmp_pin: SCL,
        shiftctrl: SHIFT_I2C,
        pinctrl: pinctrl(SDA),
        forced: vec![
            set(SetDestination::PINS, 0),
            set(SetDestination::PINDIRS, 0),
            set(SetDestination::X, ADDRESS),
        ],
    };
    let mut batch = Batch::new(lab);
    batch
        .op(Op::I2cConfig { speed: SPEED }, Expect::DONE)
        .line(
            Planned::PinAssign {
                pins: PINS,
                block: BLOCK,
            },
            Expect::Is(OpResult::GpioBase(GpioBase::Gpio0)),
        )
        .line(Planned::PullUp { pins: PINS }, Expect::DONE)
        .configure(&target)
        .enable(BLOCK, 1 << SM.get());
    Check {
        name: "the target's setup",
        actions: vec![batch.action()],
    }
}

/// A write of 4 bytes to the register file and the target's samples of it, then a read of the register file.
fn write_and_read(lab: &Lab) -> Check {
    let ch = lab.ch;
    let samples = rx_words(&write_samples(&WRITTEN));
    let mut batch = Batch::new(lab);
    rearm(&mut batch);
    feed(&mut batch, &write_dirs(WRITTEN.len()));
    batch
        .line(
            Planned::I2cWrite {
                addr: ADDRESS,
                bytes: WRITTEN.to_vec(),
            },
            Expect::DONE,
        )
        .force(BLOCK, SM, &[u32::from(PUSH_NOBLOCK)])
        .stream(
            Spec::words(ch[2], rx(BLOCK, SM), arena(RX_AT), samples.len()).paced(Pace::Dreq(
                BLOCK,
                SM,
                Fifo::Rx,
            )),
        )
        .run(&[ch[2]], SHORT)
        .read(RX_AT, bytes(&samples));
    Check {
        name: "a write to the register file and a read of it",
        actions: vec![batch.action(), Action::Replay(read_back)],
    }
}

/// The read of the register file that the samples `recorded` of the write hold: it must answer what was written.
fn read_back(lab: &Lab, recorded: &[u8]) -> Vec<Line> {
    let mut batch = Batch::new(lab);
    rearm(&mut batch);
    feed(&mut batch, &read_dirs(&written(recorded, WRITTEN.len())));
    batch.line(
        Planned::I2cRead {
            addr: ADDRESS,
            len: WRITTEN.len(),
        },
        Expect::Data(WRITTEN.to_vec()),
    );
    batch.lines
}

/// A read at an address no target matches, with the directions of a read fed, so that a target that matched it
/// would acknowledge.
fn unmatched(lab: &Lab) -> Check {
    let mut batch = Batch::new(lab);
    rearm(&mut batch);
    feed(&mut batch, &read_dirs(&WRITTEN[..1]));
    batch.line(
        Planned::I2cRead {
            addr: UNMATCHED,
            len: 1,
        },
        Expect::Is(OpResult::Nack(Nack::Address)),
    );
    Check {
        name: "a read at an unmatched address",
        actions: vec![batch.action()],
    }
}

/// Adds the ops that flush the target's FIFOs and jump it to its entry, with SDA released.
fn rearm(batch: &mut Batch<'_>) {
    let ch = batch.lab.ch[3];
    let shiftctrl = Endpoint::PioReg {
        block: BLOCK,
        reg: PioReg::ShiftCtrl(SM),
    };
    batch
        .write(REARM_AT, bytes(&[SHIFT_I2C ^ FJOIN_RX, SHIFT_I2C]))
        .stream(Spec::words(ch, arena(REARM_AT), shiftctrl, 2))
        .run(&[ch], SHORT);
    let release = set(SetDestination::PINDIRS, 0);
    batch.force(
        BLOCK,
        SM,
        &[u32::from(release), u32::from(jmp(Slot::MIN.get()))],
    );
}

/// Adds the ops that fill the target's TX FIFO with the SDA directions `dirs`.
fn feed(batch: &mut Batch<'_>, dirs: &[bool]) {
    let ch = batch.lab.ch[1];
    let words = tx_words(dirs);
    batch
        .write(TX_AT, bytes(&words))
        .stream(
            Spec::words(ch, arena(TX_AT), tx(BLOCK, SM), words.len()).paced(Pace::Dreq(
                BLOCK,
                SM,
                Fifo::Tx,
            )),
        )
        .run(&[ch], SHORT);
}

/// The bits of `byte`, the most significant first.
fn bits(byte: u8) -> impl Iterator<Item = bool> {
    (0..8).rev().map(move |n| byte >> n & 1 == 1)
}

/// The SDA directions of a write of `n` bytes (true pulls SDA low): the R/W bit released, the address
/// acknowledged, each byte released and acknowledged, and SDA released for the STOP.
fn write_dirs(n: usize) -> Vec<bool> {
    let byte = [false; 8].into_iter().chain(once(true));
    [false, true]
        .into_iter()
        .chain((0..n).flat_map(|_| byte.clone()))
        .chain(once(false))
        .collect()
}

/// The SDA directions of a read of `bytes`: the R/W bit released, the address acknowledged, each byte's bits
/// driven (a 0 pulls SDA low) with SDA released for the controller's acknowledgment, and SDA released for the STOP.
fn read_dirs(bytes: &[u8]) -> Vec<bool> {
    [false, true]
        .into_iter()
        .chain(
            bytes
                .iter()
                .flat_map(|&b| bits(b).map(|bit| !bit).chain(once(false))),
        )
        .chain(once(false))
        .collect()
}

/// The samples the target takes during a write of `bytes`: the R/W bit 0, its acknowledgment 0, each byte and its
/// acknowledgment 0, and SDA low while SCL rises for the STOP.
fn write_samples(bytes: &[u8]) -> Vec<bool> {
    [false, false]
        .into_iter()
        .chain(bytes.iter().flat_map(|&b| bits(b).chain(once(false))))
        .chain(once(false))
        .collect()
}

/// The number of samples of a write of `n` bytes: the head, each byte with its acknowledgment, and the STOP.
const fn sample_count(n: usize) -> usize {
    HEAD_BITS + BYTE_BITS * n + 1
}

/// The `n` bytes of a write in the target's samples `recorded`, its RX words as the arena holds them (the layout of
/// [`rx_words`]); fewer if `recorded` is shorter.
fn written(recorded: &[u8], n: usize) -> Vec<u8> {
    let count = sample_count(n);
    let samples: Vec<bool> = recorded
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(i, word)| {
            let width = if i < count / WORD { WORD } else { count % WORD };
            let word = u32::from_le_bytes(*word);
            (0..width).rev().map(move |bit| word >> bit & 1 == 1)
        })
        .skip(HEAD_BITS)
        .collect();
    samples
        .as_chunks::<BYTE_BITS>()
        .0
        .iter()
        .take(n)
        .map(|byte| {
            byte.iter()
                .take(8)
                .fold(0, |b, &bit| b << 1 | u8::from(bit))
        })
        .collect()
}

/// `bits` as one number, the first the most significant.
fn number(bits: &[bool]) -> u32 {
    bits.iter().fold(0, |word, &bit| word << 1 | u32::from(bit))
}

/// The TX words of the directions `dirs`: 32 each, the first in the most significant bit, the last word filled with
/// released bits.
fn tx_words(dirs: &[bool]) -> Vec<u32> {
    dirs.chunks(WORD)
        .map(|chunk| number(chunk) << (WORD - chunk.len()))
        .collect()
}

/// The RX words of `samples`: one word for each 32 samples, which the target pushes, the first in the most
/// significant bit, then the rest, right-aligned, which the forced `push` adds.
fn rx_words(samples: &[bool]) -> Vec<u32> {
    let (words, rest) = samples.as_chunks::<WORD>();
    words
        .iter()
        .map(|word| number(word))
        .chain(once(number(rest)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bits: &[bool]) -> String {
        bits.iter().map(|&b| if b { '1' } else { '0' }).collect()
    }

    #[test]
    fn the_setup_assigns_gpio_6_and_7_with_pull_ups_and_jumps_on_scl_gpio_7() {
        use crate::hardware_test::tests::{lab, lines, written};
        let check = setup(&lab());
        let lines = lines(&check);
        let planned: Vec<&Planned> = lines.iter().map(|line| &line.planned).collect();
        assert_eq!(
            planned[1..3],
            [
                &Planned::PinAssign {
                    pins: 1 << 6 | 1 << 7,
                    block: Block::Pio0
                },
                &Planned::PullUp {
                    pins: 1 << 6 | 1 << 7
                }
            ]
        );
        let config = written(&lines, 0x080);
        assert_eq!(config[0][1] >> 24 & 0x1F, 7, "JMP_PIN of EXECCTRL");
    }

    #[test]
    fn a_write_acknowledges_the_address_and_each_byte_and_releases_for_the_stop() {
        assert_eq!(
            text(&write_dirs(2)),
            "01000000001000000001".to_owned() + "0"
        );
    }

    #[test]
    fn a_read_drives_the_complement_of_each_bit_and_releases_for_the_acknowledgments() {
        assert_eq!(
            text(&read_dirs(&[0x80, 0x01])),
            "01".to_owned() + "011111110" + "111111100" + "0"
        );
    }

    #[test]
    fn the_samples_of_a_write_hold_its_bytes_and_zeros_for_every_acknowledgment() {
        assert_eq!(
            text(&write_samples(&[0xA5])),
            "00".to_owned() + "101001010" + "0"
        );
        assert_eq!(write_samples(&WRITTEN).len(), sample_count(WRITTEN.len()));
    }

    #[test]
    fn the_bytes_of_a_write_come_back_from_its_samples() {
        let recorded = |written: &[u8]| bytes(&rx_words(&write_samples(written)));
        assert_eq!(written(&recorded(&WRITTEN), 4), WRITTEN);
        let long: Vec<u8> = (1..=8).collect();
        assert_eq!(
            written(&recorded(&long), 8),
            long,
            "two full words and a rest"
        );
        assert_eq!(
            written(&recorded(&WRITTEN)[..4], 4),
            WRITTEN[..3],
            "the first word alone holds three whole bytes"
        );
    }

    #[test]
    fn the_read_back_drives_the_recorded_bytes_and_expects_what_was_written() {
        let lab = crate::hardware_test::tests::lab();
        let other = [1, 2, 3, 4];
        let lines = read_back(&lab, &bytes(&rx_words(&write_samples(&other))));
        let fed = Planned::Write {
            offset: TX_AT,
            bytes: bytes(&tx_words(&read_dirs(&other))),
        };
        assert!(lines.iter().any(|line| line.planned == fed), "{lines:?}");
        assert_eq!(
            lines.last(),
            Some(&Line {
                planned: Planned::I2cRead {
                    addr: ADDRESS,
                    len: 4
                },
                expect: Expect::Data(WRITTEN.to_vec()),
            })
        );
    }

    #[test]
    fn tx_words_start_at_the_top_bit_and_fill_the_rest_with_releases() {
        let mut dirs = vec![true; 33];
        dirs[1] = false;
        assert_eq!(tx_words(&dirs), [0xBFFF_FFFF, 0x8000_0000]);
    }

    #[test]
    fn rx_words_put_full_words_first_and_the_rest_right_aligned() {
        let mut samples = vec![false; 39];
        samples[0] = true;
        samples[32] = true;
        assert_eq!(rx_words(&samples), [0x8000_0000, 0b100_0000]);
        assert_eq!(
            rx_words(&[true; 32]),
            [u32::MAX, 0],
            "an empty ISR pushes 0"
        );
    }
}
