//! The `--gpio=` pin trace of the board command lines (docs/reference/cli.md): each level change of
//! the pins of the named pin arrays, for the corpus examples that signal through the board LEDs.
//!
//! The times by hand: the core runs at the reset clock (4 MHz, 250 ns a cycle, `RESET_HCLK`) with the interim cost
//! table (`sim_isa_thumb::costs`: a load or a store 2 cycles, `movs` 1), a store's access is at the instant its
//! instruction starts (after the cycles of the instructions before it, time-model.md "Instruction costs"), and a
//! port drives what a store changes one port-clock cycle after it (GPIO-042-drive-timing).

use sim_board_stm32u585::{CpuOnly, Full, Outcome, cli};
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};
use sim_machine::{Machine, PinError};
use sim_periph::Drive;

const FLASH: u32 = 0x0800_0000;
// ldr r0,=RCC_AHB2ENR1; movs r1,#0x80 (GPIOHEN); str r1,[r0]; ldr r0,=GPIOH_MODER; ldr r1,=0x5000 (PH6, PH7 outputs);
// str r1,[r0]; ldr r1,=0x0080 (BSRR: set PH7); str r1,[r0,#0x18]; b .; the literal pool
const LED7_HIGH: &[u8] = &[
    0x04, 0x48, 0x80, 0x21, 0x01, 0x60, 0x04, 0x48, 0x04, 0x49, 0x01, 0x60, 0x04, 0x49, 0x81, 0x61,
    0xfe, 0xe7, 0x00, 0x00, // code
    0x8c, 0x0c, 0x02, 0x46, // RCC_AHB2ENR1 = 0x46020c8c
    0x00, 0x1c, 0x02, 0x42, // GPIOH_MODER = 0x42021c00
    0x00, 0x50, 0x00, 0x00, // 0x5000
    0x80, 0x00, 0x00, 0x00, // 0x80
];

// ldr r0,=RCC_AHB2ENR1; movs r1,#0x80 (GPIOHEN); str r1,[r0]; ldr r0,=GPIOH_MODER; ldr r1,=0x5000 (PH6, PH7 outputs);
// str r1,[r0]; movs r1,#0x80 (BSRR: set PH7); str r1,[r0,#0x18]; ldr r2,=0x0080_0000 (BSRR: reset PH7);
// str r2,[r0,#0x18]; str r1,[r0,#0x18]; b .; the literal pool
const LED7_TOGGLES: &[u8] = &[
    0x05, 0x48, 0x80, 0x21, 0x01, 0x60, 0x05, 0x48, 0x05, 0x49, 0x01, 0x60, 0x80, 0x21, 0x81, 0x61,
    0x04, 0x4a, 0x82, 0x61, 0x81, 0x61, 0xfe, 0xe7, // code
    0x8c, 0x0c, 0x02, 0x46, // RCC_AHB2ENR1 = 0x46020c8c
    0x00, 0x1c, 0x02, 0x42, // GPIOH_MODER = 0x42021c00
    0x00, 0x50, 0x00, 0x00, // 0x5000
    0x00, 0x00, 0x80, 0x00, // 0x0080_0000
];

/// An ELF with a vector table (reset, NMI and `HardFault` at the program) and `prog` at `0x0800_0010`.
fn elf(prog: &[u8]) -> Vec<u8> {
    let entry = FLASH + 0x10 + 1;
    let mut flash: Vec<u8> = [0x200C_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    flash.extend_from_slice(prog);
    let mut b = ElfBuilder::new(EM_ARM);
    b.phs = vec![Ph::load(FLASH, FLASH, &flash, 0x40)];
    b.build()
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

fn stderr(o: &Outcome) -> (u8, String) {
    (o.code, String::from_utf8_lossy(&o.stderr).into_owned())
}

/// The outcome of `u585-full` with `option` running `prog` for 1 ms.
fn full(option: &str, prog: &[u8]) -> (u8, String) {
    let o = cli::<Full, String>(&args(&["--for=1ms", option, "fw.elf"]), |_| Ok(elf(prog)));
    stderr(&o)
}

#[test]
fn the_trace_gives_the_level_changes_the_moder_and_bsrr_stores_cause() {
    // PH7 reads low from reset (MODER analog, released: GPIO-048-idr-idle-value, 0 on port H) and after the MODER
    // store (an output of ODR 0, GPIO-041-push-pull-drive), so only the BSRR store changes it: that store starts after
    // ldr, movs, str, ldr, ldr, str, ldr (2 + 1 + 2 + 2 + 2 + 2 + 2 = 13 cycles, 3.25 us), and the drive follows one
    // port-clock cycle later: 14 cycles, 3.5 us. Port A changes nothing.
    assert_eq!(
        full("--gpio=gpioh.pin,gpioa.pin", LED7_HIGH),
        (
            0,
            "SIM-GPIO pin=gpioh.pin[7] level=high at=0.003500ms\n".to_owned()
        )
    );
}

#[test]
fn three_toggles_of_ph7_give_three_lines_in_order() {
    // The BSRR stores start after 2 + 1 + 2 + 2 + 2 + 2 + 1 = 12 cycles, then after str and ldr (+ 4 = 16) and after
    // str (+ 2 = 18); each drive one cycle later: 13, 17 and 19 cycles.
    assert_eq!(
        full("--gpio=gpioh.pin", LED7_TOGGLES),
        (
            0,
            "SIM-GPIO pin=gpioh.pin[7] level=high at=0.003250ms\n\
             SIM-GPIO pin=gpioh.pin[7] level=low at=0.004250ms\n\
             SIM-GPIO pin=gpioh.pin[7] level=high at=0.004750ms\n"
                .to_owned()
        )
    );
}

#[test]
fn the_trace_of_gpioi_taps_its_16_pins_and_prints_nothing_undriven() {
    let m = Machine::build(&Full::new()).expect("the full board builds");
    for n in 0..16 {
        let pin = format!("gpioi.pin[{n}]");
        assert!(m.pin_level::<Drive>(&pin).is_ok(), "{pin}");
    }
    assert_eq!(
        m.pin_level::<Drive>("gpioi.pin[16]"),
        Err(PinError::Unknown("gpioi.pin[16]".to_owned())),
        "the probe ends after 16 pins"
    );
    assert_eq!(full("--gpio=gpioi.pin", LED7_HIGH), (0, String::new()));
}

#[test]
fn a_path_the_assembly_has_no_pin_of_fails_the_run() {
    let o = cli::<CpuOnly, String>(&args(&["--for=1ms", "--gpio=gpioh.pin", "fw.elf"]), |_| {
        Ok(elf(LED7_HIGH))
    });
    assert_eq!(
        stderr(&o),
        (
            2,
            "u585-cpu-only: --gpio=gpioh.pin: no pin gpioh.pin[0]\n".to_owned()
        )
    );
}

#[test]
fn a_malformed_option_is_a_usage_error() {
    for (bad, message) in [
        (
            "--gpio=",
            "u585-full: --gpio=: expected pin-array paths (gpioh.pin)\n",
        ),
        (
            "--gpio=gpioh.pin,",
            "u585-full: --gpio=gpioh.pin,: empty path\n",
        ),
        ("--gpio=h", "u585-full: --gpio=h: no pin h[0]\n"),
        (
            "--gpio=gpioh.pin[7]",
            "u585-full: --gpio=gpioh.pin[7]: bad path gpioh.pin[7] (letters, digits, _ and . only)\n",
        ),
        (
            "--gpio=gpioh..pin",
            "u585-full: --gpio=gpioh..pin: bad path gpioh..pin (letters, digits, _ and . only)\n",
        ),
    ] {
        assert_eq!(full(bad, LED7_HIGH), (2, message.to_owned()), "{bad}");
    }
}
