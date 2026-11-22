//! USART-117-reset-input: the reset input (crates/sim-periph-stm32/spec/usart/tests.md "Reset and access size"). `usart_118_subword` needs
//! `ApbBridge`'s middleware in front of the USART in its harness (`with`) (tests/usart/DEFERRED.md).

use crate::fixture::{Fx, READY, ch, t};
use crate::regs::*;
use sim_periph::{Reset, SimDuration};

/// The registers and their reset values on USART1 (USART-006-reset-values, USART-007-isr-reset-usart).
const RESET_VALUES: [(u32, u32); 13] = [
    (CR1, 0),
    (CR2, 0),
    (CR3, 0),
    (BRR, 0),
    (GTPR, 0),
    (RTOR, 0),
    (ISR, ISR_RESET_FULL),
    (RDR, 0),
    (TDR, 0),
    (PRESC, 0),
    (AUTOCR, 0x8000_0000),
    (RQR, 0),
    (ICR, 0),
];

#[test]
fn usart_117_reset_input() {
    let mut fx = Fx::new("USART-117-reset-input");
    let t0 = fx.setup(TE | RE | FIFOEN);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0x11));
    fx.flag_at("RXFNE", B_RXNE, t_r + 1540, true);
    fx.at(t_r + 1600);
    for data in 1..=4 {
        fx.w(TDR, data);
    }
    fx.adv(1);
    let t_s = fx.t_s(1);
    fx.at(t_s + 480);
    fx.reset(Reset::Asserted);
    fx.at(t_s + 481);
    fx.reset(Reset::Released);
    assert_eq!(
        fx.aborts(),
        [t(t_s + 480) + SimDuration::from_ps(1)],
        "USART-117-reset-input: Abort at the reset"
    );
    for (offset, value) in RESET_VALUES {
        fx.is(offset, value);
    }
    // BRR is 0 after the reset; the transmitter gets a valid baud rate again so that "no Start" shows the
    // dropped queue, not a stopped baud generator.
    fx.w(BRR, 0x00A0);
    let t1 = fx.now();
    fx.w(CR1, TE | UE);
    fx.at(t1 + 3200);
    assert_eq!(
        fx.starts().len(),
        1,
        "USART-117-reset-input: queued data after the reset"
    );
    fx.is(RDR, 0);
}
