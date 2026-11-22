//! A pin trace observes only (docs/reference/cli.md): the taps of `--gpio=` add no net, and a pin in no net
//! resolves its own drive with or without one, so the guest reads the same `IDR` words and the machine raises the
//! same warnings with the trace and without it.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Board, Full};
use sim_loader::Image;
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};
use sim_machine::{Machine, PinError, PinRecorder, TakenWarnings};
use sim_periph::{Drive, SimDuration};
use sim_semihost::MemConsole;

const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;

// ldr r0,=RCC_AHB2ENR1; movs r1,#1 (GPIOAEN); str r1,[r0]; ldr r0,=GPIOA; ldr r1,[r0,#0x10] (IDR); ldr r2,=SRAM;
// str r1,[r2]; ldr r1,=0xABFF_FFFD (MODER: PA0 an output); str r1,[r0]; nop; nop; ldr r1,[r0,#0x10] (IDR);
// str r1,[r2,#4]; b .; the literal pool
const IDR_TWICE: &[u8] = &[
    0x06, 0x48, 0x01, 0x21, 0x01, 0x60, 0x06, 0x48, 0x01, 0x69, 0x06, 0x4a, 0x11, 0x60, 0x06, 0x49,
    0x01, 0x60, 0x00, 0xbf, 0x00, 0xbf, 0x01, 0x69, 0x51, 0x60, 0xfe, 0xe7, // code
    0x8c, 0x0c, 0x02, 0x46, // RCC_AHB2ENR1 = 0x46020c8c
    0x00, 0x00, 0x02, 0x42, // GPIOA = 0x42020000
    0x00, 0x00, 0x00, 0x20, // SRAM = 0x20000000
    0xfd, 0xff, 0xff, 0xab, // 0xabfffffd
];

/// The image with a vector table (reset, NMI and `HardFault` at the program) and `prog` at `0x0800_0010`.
fn image(prog: &[u8]) -> Image {
    let entry = FLASH + 0x10 + 1;
    let mut flash: Vec<u8> = [0x200C_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    flash.extend_from_slice(prog);
    let mut b = ElfBuilder::new(EM_ARM);
    b.phs = vec![Ph::load(FLASH, FLASH, &flash, 0x40)];
    Image::from_elf(&b.build()).unwrap()
}

/// Taps `gpioa.pin[0]`, `gpioa.pin[1]`, ... of `m` as `--gpio=gpioa.pin` does, up to the first unknown index; the
/// number of taps.
fn tap_port_a(m: &mut Machine) -> usize {
    for n in 0.. {
        let pin = format!("gpioa.pin[{n}]");
        if let Err(e) = m.add_pin_tap(&pin, PinRecorder::<Drive>::new()) {
            assert_eq!(e, PinError::Unknown(pin));
            return n;
        }
    }
    unreachable!("a port has finitely many pins")
}

/// The two `IDR` words [`IDR_TWICE`] stores and the warnings of its run for 1 ms on `u585-full`, with the pins of
/// `gpioa.pin` tapped (`traced`) or untapped; the number of taps.
fn run(traced: bool) -> ([u32; 2], TakenWarnings, usize) {
    let mut board = Board::new(Full::new(), MemConsole::new());
    board.load(&image(IDR_TWICE)).unwrap();
    let m = board.machine();
    let taps = if traced { tap_port_a(m) } else { 0 };
    m.run_for(SimDuration::from_ps(1_000_000_000)).unwrap();
    let mut words = [0; 8];
    assert!(m.read_memory(SRAM, &mut words), "SRAM");
    let word = |i: usize| u32::from_le_bytes(words[i..i + 4].try_into().unwrap());
    ([word(0), word(4)], m.take_warnings(), taps)
}

#[test]
fn a_traced_run_reads_the_same_idr_words_and_raises_the_same_warnings() {
    let (words, warnings, taps) = run(true);
    assert_eq!(taps, 16, "every pin of port A");
    assert_eq!(
        words[0], 0x0000_A000,
        "GPIO-048-idr-idle-value: PA15 and PA13 pulled up, PA14 pulled down, the other pins analog"
    );
    let (untraced, untraced_warnings, _) = run(false);
    assert_eq!(words, untraced);
    assert_eq!(warnings, untraced_warnings);
}
