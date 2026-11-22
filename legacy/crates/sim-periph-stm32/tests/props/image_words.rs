//! The register image's direct words under random write sequences (the unit tests of `tests/image_words.rs` write
//! every word once): after each write and pause, every word whose register the layout lets load from the image holds
//! what a pure read of the register answers, on TIM, GPIO, and USART, through the harness's inspection seams
//! (`DV3-image-seams`).
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

use proptest::prelude::*;
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Freq, SimDuration};
use sim_periph_stm32::gpio::{Gpio, Port};
use sim_periph_stm32::tim::Tim;
use sim_periph_stm32::usart::Usart;
use sim_types::image::ALLOW_LOAD;

/// The window of each model here (RM0456 r7 Table 4: 1 KB per GPIO port, per TIM2 to TIM4, and per USART).
const WINDOW: u32 = 0x400;

/// The first direct word of `h`'s window whose image word is not its register's pure read, with both.
fn mismatch(h: &Harness) -> Option<(u32, Option<u32>, Option<u32>)> {
    (0..WINDOW)
        .step_by(4)
        .filter(|&at| h.image_allowance(at).is_some_and(|a| a & ALLOW_LOAD != 0))
        .map(|at| (at, h.image_word(at), h.peek(at)))
        .find(|&(_, image, pure)| image.is_none() || image != pure)
}

/// Applies `writes` (word, value, pause in ns) to `h` and checks the direct words after each.
fn check(h: &mut Harness, writes: &[(u32, u32, u64)]) -> Result<(), TestCaseError> {
    for &(word, value, pause) in writes {
        let _ = h.access(Request::write(4 * (word % (WINDOW / 4)), value));
        h.advance(SimDuration::from_ps(pause * 1_000));
        prop_assert_eq!(mismatch(h), None);
    }
    Ok(())
}

fn writes() -> impl Strategy<Value = Vec<(u32, u32, u64)>> {
    prop::collection::vec((any::<u32>(), any::<u32>(), 0_u64..5_000), 1..40)
}

/// A TIM2 with its kernel clock at 4 MHz.
fn timer() -> Harness {
    let tim = Tim::default();
    let kernel_clock = tim.kernel_clock();
    let mut h = Harness::of(tim).expect("the harness builds");
    h.clock(&kernel_clock, Freq::hz(4_000_000).ok());
    h
}

/// GPIOA with its clock at 4 MHz.
fn port() -> Harness {
    let gpio = Gpio::of(Port::A).build();
    let clock = gpio.clock();
    let mut h = Harness::of(gpio).expect("the harness builds");
    h.clock(&clock, Freq::hz(4_000_000).ok());
    h
}

/// A USART1 with its kernel clock at 16 MHz.
fn usart() -> Harness {
    let usart = Usart::usart().build();
    let kernel_clock = usart.kernel_clock();
    let mut h = Harness::of(usart).expect("the harness builds");
    h.clock(&kernel_clock, Freq::hz(16_000_000).ok());
    h
}

proptest! {
    #[test]
    fn a_timers_direct_words_are_its_pure_reads(writes in writes()) {
        check(&mut timer(), &writes)?;
    }

    #[test]
    fn a_gpio_ports_direct_words_are_its_pure_reads(writes in writes()) {
        check(&mut port(), &writes)?;
    }

    #[test]
    fn a_usarts_direct_words_are_its_pure_reads(writes in writes()) {
        check(&mut usart(), &writes)?;
    }
}
