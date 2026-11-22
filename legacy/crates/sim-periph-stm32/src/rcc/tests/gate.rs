//! The RCC's gate as middleware (RCC-119-gated-access-answer): each position follows its own gated line, and the
//! framework's memoized answer of a gated place changes when that line does.

use super::{APB1ENR1, APB2ENR, Rcc, hc, write};
use sim_machine::Harness;
use sim_periph::Instant;
use sim_periph::access::Request;
use sim_periph::model::Reply;

/// The register list of the test model: one read-write register that resets to [`V`].
macro_rules! target_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DR @ 0x0 reset 0x1234_5678 { V @ 0:32 rw; }
        } }
    };
}

/// A test model with one plain register.
#[sim_regs_macro::model(regs = target_regs)]
pub mod target {
    /// The description.
    pub struct Target {}

    struct Model {}
}

/// The reset value of the test model's register.
const V: u32 = 0x1234_5678;

/// A test model behind `rcc.usart1_bus()`.
const BEHIND_USART1: u32 = 0x4001_3800;

/// A test model behind `rcc.tim2_bus()`.
const BEHIND_TIM2: u32 = 0x4000_0000;

/// A test model behind no gate.
const UNGATED: u32 = 0x2000_0000;

/// The RCC at 0 and three test models: behind the USART1 gate, behind the TIM2 gate, and behind none.
fn three_targets() -> Harness {
    let rcc = Rcc::default();
    let (usart1, tim2) = (rcc.usart1_bus(), rcc.tim2_bus());
    Harness::default()
        .at(0, rcc)
        .at(BEHIND_USART1, target::Target::default())
        .at(BEHIND_TIM2, target::Target::default())
        .at(UNGATED, target::Target::default())
        .with(BEHIND_USART1..BEHIND_USART1 + 4, usart1)
        .with(BEHIND_TIM2..BEHIND_TIM2 + 4, tim2)
        .build()
        .expect("the harness builds")
}

/// What the three test models read at `t`: behind USART1, behind TIM2, ungated.
fn reads(h: &mut Harness, t: Instant) -> [u32; 3] {
    h.advance_to(t);
    [BEHIND_USART1, BEHIND_TIM2, UNGATED].map(|addr| {
        let reply = h.access(Request::read(addr));
        let Ok(value) = reply.into_result() else {
            panic!("read {addr:#x}: a bus error")
        };
        value
    })
}

/// Each position of the gate follows its own line: a line change reaches the answer of the places behind its
/// position, which the framework kept from the reads before it, while the other position's answer and the ungated
/// model's stay what their own lines (or no line) give.
#[test]
fn each_gate_position_follows_its_own_line() {
    let mut h = three_targets();
    assert_eq!(reads(&mut h, hc(0)), [0, 0, V], "every gated line off");
    assert_eq!(reads(&mut h, hc(1)), [0, 0, V], "the answers kept");
    write(&mut h, APB2ENR, 0x4000);
    assert_eq!(reads(&mut h, hc(3)), [V, 0, V], "USART1's line on");
    write(&mut h, APB1ENR1, 1);
    assert_eq!(reads(&mut h, hc(5)), [V, V, V], "TIM2's line on");
    write(&mut h, APB2ENR, 0);
    assert_eq!(reads(&mut h, hc(6)), [0, V, V], "USART1's line off");
    assert_eq!(h.access(Request::write(BEHIND_USART1, 7)), Reply::ok(0));
    write(&mut h, APB2ENR, 0x4000);
    assert_eq!(
        reads(&mut h, hc(8)),
        [V, V, V],
        "the write while off was ignored"
    );
}
