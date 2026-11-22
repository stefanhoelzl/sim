//! The peripheral reset lines (RCC-077-rstr-assert, RCC-087-rstr-release, RCC-088-system-reset-or) and the system
//! reset (RCC-010-system-reset).

use super::super::{GATES_AT_POWER_ON, Model, Rcc};
use super::{
    AHB1ENR, AHB1RSTR, AHB2RSTR1, APB1RSTR1, APB2RSTR, ICSCR1, clock, hc, icscr1, ps, write,
};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{OutputHandle, Reset, SimDuration};

/// A peripheral reset line's handle, taken from the description.
type RstLine = fn(&Rcc) -> OutputHandle<Rcc, Reset>;

/// `(RSTR offset, bit)` and the output of each peripheral reset line (RCC-077-rstr-assert).
const RST_LINES: [(u32, u32, RstLine); 16] = [
    (AHB2RSTR1, 0, Rcc::gpioa_rst),
    (AHB2RSTR1, 1, Rcc::gpiob_rst),
    (AHB2RSTR1, 2, Rcc::gpioc_rst),
    (AHB2RSTR1, 3, Rcc::gpiod_rst),
    (AHB2RSTR1, 4, Rcc::gpioe_rst),
    (AHB2RSTR1, 5, Rcc::gpiof_rst),
    (AHB2RSTR1, 6, Rcc::gpiog_rst),
    (AHB2RSTR1, 7, Rcc::gpioh_rst),
    (AHB2RSTR1, 8, Rcc::gpioi_rst),
    (APB1RSTR1, 18, Rcc::usart3_rst),
    (APB1RSTR1, 19, Rcc::uart4_rst),
    (AHB1RSTR, 0, Rcc::gpdma1_rst),
    (APB1RSTR1, 0, Rcc::tim2_rst),
    (APB1RSTR1, 1, Rcc::tim3_rst),
    (APB1RSTR1, 2, Rcc::tim4_rst),
    (APB2RSTR, 14, Rcc::usart1_rst),
];

/// A harness of the power-on RCC with the handles of every reset line and of the `reset` input.
fn with_lines() -> (
    Harness,
    Vec<OutputHandle<Rcc, Reset>>,
    sim_periph::InputHandle<Rcc, Reset>,
) {
    let rcc = Rcc::default();
    let lines = RST_LINES.iter().map(|(_, _, line)| line(&rcc)).collect();
    let reset = rcc.reset();
    (Harness::of(rcc).expect("the harness builds"), lines, reset)
}

#[test]
fn an_rstr_bit_asserts_and_releases_its_line_one_hclk_cycle_later() {
    for (offset, bit, line) in RST_LINES {
        let rcc = Rcc::default();
        let line = line(&rcc);
        let mut h = Harness::of(rcc).expect("the harness builds");
        write(&mut h, offset, 1 << bit);
        h.advance(SimDuration::from_ps(1_000_000));
        write(&mut h, offset, 0);
        h.advance(SimDuration::from_ps(1_000_000));
        assert_eq!(
            h.history(&line),
            [
                (ps(250_000), Reset::Asserted),
                (ps(1_250_000), Reset::Released)
            ],
            "RSTR {offset:#x} bit {bit}"
        );
    }
}

#[test]
fn a_write_that_keeps_the_reset_bits_arms_nothing() {
    let (mut h, lines, _) = with_lines();
    for (offset, _, _) in RST_LINES {
        let bits = RST_LINES.iter().filter(|l| l.0 == offset);
        let mask = bits.fold(0, |mask, l| mask | 1 << l.1);
        write(&mut h, offset, !mask);
    }
    h.advance(SimDuration::from_ps(1_000_000));
    for line in &lines {
        assert_eq!(h.history(line), []);
    }
    assert_eq!(h.inspect(|m: &Model| *m.rst_at), None);
}

#[test]
fn the_system_reset_asserts_every_line_and_clears_the_rstr_bits() {
    let (mut h, lines, reset) = with_lines();
    write(&mut h, APB1RSTR1, 0b111 | 0b11 << 18);
    h.advance(SimDuration::from_ps(500_000));
    h.drive(&reset, Reset::Asserted);
    h.advance(SimDuration::from_ps(1));
    for line in &lines {
        assert_eq!(h.output(line), Reset::Asserted);
    }
    h.advance(SimDuration::from_ps(1_000_000));
    h.drive(&reset, Reset::Released);
    h.advance(SimDuration::from_ps(1));
    for line in &lines {
        assert_eq!(h.output(line), Reset::Released);
    }
    assert_eq!(
        h.access(Request::read(APB1RSTR1)),
        sim_periph::model::Reply::ok(0)
    );
    h.advance(SimDuration::from_ps(1_000_000));
    for line in &lines {
        assert_eq!(
            h.history(line).last(),
            Some(&(ps(1_500_002), Reset::Released))
        );
    }
}

#[test]
fn flash_hclk_runs_from_power_on_and_follows_flashen() {
    // FLASHEN resets to 1 (RCC-020-ahb1enr-reset, AHB1ENR 0xD000_0100): the line runs at power-on, not after the
    // latency of RCC-051-clock-enable-latency.
    let rcc = Rcc::default();
    let line = rcc.flash_hclk();
    let mut h = Harness::of(rcc).expect("the harness builds");
    assert_eq!(h.history(&line), [(ps(0), clock(4_000_000))]);
    h.advance_to(hc(10));
    write(&mut h, AHB1ENR, 0);
    h.advance_to(hc(20));
    write(&mut h, AHB1ENR, 1 << 8);
    h.advance_to(hc(30));
    // Off 1 hclk cycle after the clearing write (RCC-052-clock-disable-latency), on again 2 cycles after the
    // setting write (RCC-051-clock-enable-latency).
    assert_eq!(
        h.history(&line),
        [
            (ps(0), clock(4_000_000)),
            (hc(11), None),
            (hc(22), clock(4_000_000))
        ]
    );
}

#[test]
fn flash_hclk_runs_again_after_a_system_reset() {
    let rcc = Rcc::default();
    let (line, reset, sysclk) = (rcc.flash_hclk(), rcc.reset(), rcc.sysclk());
    let mut h = Harness::of(rcc).expect("the harness builds");
    write(&mut h, ICSCR1, icscr1(2)); // 16 MHz from hc(1)
    write(&mut h, AHB1ENR, 0);
    h.advance_to(hc(10));
    assert_eq!(h.output(&line), None);
    h.drive(&reset, Reset::Asserted);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.inspect(|m: &Model| *m.gate_on), GATES_AT_POWER_ON);
    assert_eq!(h.output(&line), clock(4_000_000), "the reset clock tree");
    assert_eq!(h.output(&sysclk), clock(4_000_000));
    assert_eq!(
        h.access(Request::read(AHB1ENR)),
        sim_periph::model::Reply::ok(0xD000_0100)
    );
}
