//! The register image's direct words (mmio.md "Register image"): every word whose register the layout lets load
//! from the image holds what a pure read of the register answers, after writes to every word of the window, on TIM,
//! GPIO, and USART. A load kind serves that word without the model, so the two
//! must agree whenever a kind could be set. The harness shows the image through its inspection seams
//! (`DV3-image-seams`): `image_allowance` for the kinds a register allows, `image_word` for the word a load reads.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Freq, SimDuration};
use sim_periph_stm32::gpio::{Gpio, Port};
use sim_periph_stm32::tim::Tim;
use sim_periph_stm32::usart::Usart;
use sim_types::image::ALLOW_LOAD;

/// The window of each model here (RM0456 r7 Table 4: 1 KB per GPIO port, per TIM2 to TIM4, and per USART).
const WINDOW: u32 = 0x400;

/// The offsets in the window whose register the layout lets load from the image.
fn direct_words(h: &Harness) -> Vec<u32> {
    let direct = |at: &u32| h.image_allowance(*at).is_some_and(|a| a & ALLOW_LOAD != 0);
    (0..WINDOW).step_by(4).filter(direct).collect()
}

/// Writes `value(word)` to every word of the window (a refused write changes nothing), `pause` apart, and checks
/// every direct word's image word against the register's pure read after each.
fn writes_keep_direct_words(h: &mut Harness, value: impl Fn(u32) -> u32, pause: SimDuration) {
    let direct = direct_words(h);
    assert!(!direct.is_empty(), "the model has direct words");
    for offset in (0..WINDOW).step_by(4) {
        let _ = h.access(Request::write(offset, value(offset)));
        h.advance(pause);
        for &at in &direct {
            let (image, pure) = (h.image_word(at), h.peek(at));
            assert!(
                image.is_some() && image == pure,
                "{at:#x} after the write at {offset:#x}: image {image:x?}, pure read {pure:x?}"
            );
        }
    }
}

/// A pattern of set and clear bits that differs per word.
fn pattern(offset: u32) -> u32 {
    0xA5A5_5A5A ^ offset.wrapping_mul(0x0101_0101)
}

#[test]
fn the_direct_words_of_a_timer_are_its_pure_reads_after_every_write() {
    let tim = Tim::default();
    let kernel_clock = tim.kernel_clock();
    let mut h = Harness::of(tim).expect("the harness builds");
    h.clock(&kernel_clock, Freq::hz(4_000_000).ok());
    let pause = SimDuration::from_ps(3_000_000);
    writes_keep_direct_words(&mut h, pattern, pause);
    writes_keep_direct_words(&mut h, |o| !pattern(o), pause);
}

#[test]
fn the_direct_words_of_a_gpio_port_are_its_pure_reads_after_every_write() {
    let gpio = Gpio::of(Port::A).build();
    let clock = gpio.clock();
    let mut h = Harness::of(gpio).expect("the harness builds");
    h.clock(&clock, Freq::hz(4_000_000).ok());
    let pause = SimDuration::from_ps(1_000_000);
    writes_keep_direct_words(&mut h, pattern, pause);
    writes_keep_direct_words(&mut h, |o| !pattern(o), pause);
}

#[test]
fn the_direct_words_of_a_usart_are_its_pure_reads_after_every_write() {
    let usart = Usart::usart().build();
    let kernel_clock = usart.kernel_clock();
    let mut h = Harness::of(usart).expect("the harness builds");
    h.clock(&kernel_clock, Freq::hz(16_000_000).ok());
    let pause = SimDuration::from_ps(1_000_000);
    writes_keep_direct_words(&mut h, pattern, pause);
    writes_keep_direct_words(&mut h, |o| !pattern(o), pause);
}
