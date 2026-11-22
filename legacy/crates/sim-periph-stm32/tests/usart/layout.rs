//! USART-001-register-windows..USART-011-isr-fifo-flags-off: instances, layout, reset values, UART4/5 reserved bits, FIFO bit aliases (crates/sim-periph-stm32/spec/usart/tests.md
//! "Instances, layout, reset"). The `[machine]` tests `usart_001_bases_machine`, `usart_002_irq_numbers` and
//! `usart_003_dma_mapping` are in tests/usart/DEFERRED.md.

use crate::fixture::{Fx, READY, ch, chr, format};
use crate::regs::*;
use sim_iface::{BusDrive, Parity, StopBits};
use sim_periph::Reset;
use sim_periph_stm32::regs::usart_v4::UsartInstance;

const BASES: [(UsartInstance, u32); 5] = [
    (UsartInstance::Usart1, 0x4001_3800),
    (UsartInstance::Usart2, 0x4000_4400),
    (UsartInstance::Usart3, 0x4000_4800),
    (UsartInstance::Uart4, 0x4000_4C00),
    (UsartInstance::Uart5, 0x4000_5000),
];

#[test]
fn usart_001_bases() {
    for (inst, base) in BASES {
        let mut fx = Fx::of("USART-001-register-windows", inst);
        assert_eq!(
            inst.base(),
            base,
            "USART-001-register-windows: {inst:?} base"
        );
        fx.w(BRR, 0x1234);
        fx.is(BRR, 0x1234);
    }
}

#[test]
fn usart_002_irq_output() {
    for (inst, _) in BASES {
        let mut fx = Fx::of("USART-002-interrupt-lines", inst);
        let t0 = fx.setup(TE | TCIE);
        fx.at(t0 + READY);
        fx.w(TDR, 0x00);
        fx.adv(1);
        let t_s = fx.t_s(1);
        fx.at(t_s + 1599);
        fx.irq_is(false);
        fx.at(t_s + 1600);
        fx.irq_is(true);
    }
}

#[test]
fn usart_004_register_offsets() {
    let mut fx = Fx::new("USART-004-register-offsets");
    let values = [
        (CR2, 0x0000_0010),
        (CR3, 0x0000_0001),
        (BRR, 0x0123),
        (GTPR, 0x0201),
        (RTOR, 0x05),
        (PRESC, 0x2),
        (AUTOCR, 0x0000_0007),
    ];
    for (offset, value) in values {
        fx.w(offset, value);
    }
    for (offset, value) in values {
        fx.is(offset, value);
    }
}

#[test]
fn usart_004_writable_masks() {
    let mut fx = Fx::new("USART-004-register-offsets (P2)");
    let masks = [
        (CR2, 0xFFFF_FF79),
        (CR3, 0xFF8E_FFFF),
        (BRR, 0x0000_FFFF),
        (GTPR, 0x0000_FFFF),
        (RTOR, 0xFFFF_FFFF),
        (PRESC, 0x0000_000F),
    ];
    for (offset, mask) in masks {
        fx.w(offset, 0xFFFF_FFFF);
        fx.is(offset, mask);
    }
}

#[test]
fn usart_005_ro_wo() {
    let mut fx = Fx::new("USART-005-write-only-read-only (P7)");
    let t0 = fx.setup(TE | RE);
    fx.at(t0 + READY);
    fx.w(ISR, 0);
    fx.w(RDR, 0x55);
    let isr = fx.r(ISR);
    for (name, bit) in [
        ("TXE", B_TXE),
        ("TC", B_TC),
        ("TEACK", B_TEACK),
        ("REACK", B_REACK),
    ] {
        fx.bit_is(name, isr, bit, true);
    }
    let rdr = fx.r(RDR) & 0x1FF;
    fx.value_is("RDR & 0x1FF", rdr, 0);
    fx.w(RQR, 0);
    fx.is(RQR, 0);
    fx.w(ICR, 0);
    fx.is(ICR, 0);
    fx.flag("TC (anchor)", B_TC, true);
}

/// The "dirty" values of `usart_006_reset_values` (inside the writable masks).
const DIRTY: [(u32, u32); 8] = [
    (CR1, 0x2000_960C),
    (CR2, 0x0008_3000),
    (CR3, 0xA000_1800),
    (BRR, 0x0681),
    (GTPR, 0x0201),
    (RTOR, 0x05),
    (PRESC, 1),
    (AUTOCR, 0x0004_0003),
];

#[test]
fn usart_006_reset_values() {
    let mut fx = Fx::new("USART-006-reset-values, USART-117-reset-input");
    for (offset, value) in DIRTY {
        fx.w(offset, value);
    }
    for (offset, value) in DIRTY {
        fx.is(offset, value);
    }
    fx.at(100);
    fx.reset(Reset::Asserted);
    fx.at(101);
    fx.reset(Reset::Released);
    for offset in [CR1, CR2, CR3, BRR, GTPR, RTOR, PRESC, TDR, RDR] {
        fx.is(offset, 0);
    }
    fx.is(AUTOCR, 0x8000_0000);
    fx.is(ISR, ISR_RESET_FULL);
}

#[test]
fn usart_006_teclren() {
    let mut fx = Fx::new("USART-006-reset-values (P15)");
    let before = fx.nwarn();
    fx.w(AUTOCR, 0);
    fx.is(AUTOCR, 0);
    fx.new_warnings(before, 1, "clearing TECLREN");
    let before = fx.nwarn();
    fx.w(AUTOCR, TECLREN);
    fx.is(AUTOCR, TECLREN);
    fx.new_warnings(before, 0, "setting TECLREN");
}

#[test]
fn usart_007_isr_reset_full() {
    for inst in [
        UsartInstance::Usart1,
        UsartInstance::Usart2,
        UsartInstance::Usart3,
    ] {
        let mut fx = Fx::of("USART-007-isr-reset-usart", inst);
        fx.is(ISR, ISR_RESET_FULL);
    }
}

#[test]
fn usart_008_isr_reset_basic() {
    for inst in [UsartInstance::Uart4, UsartInstance::Uart5] {
        let mut fx = Fx::of("USART-008-isr-reset-uart (C1)", inst);
        fx.is(ISR, ISR_RESET_BASIC);
    }
}

#[test]
fn usart_009_basic_no_sync() {
    let mut fx = Fx::of("USART-009-uart-no-sync-modes (P3)", UsartInstance::Uart4);
    fx.w(CR2, 0x0000_0800);
    fx.is(CR2, 0);
    fx.w(BRR, 0x00A0);
    let t0 = fx.now();
    fx.w(CR1, TE | UE);
    fx.at(t0 + READY);
    fx.w(TDR, 0x55);
    fx.adv(1600);
    fx.tx_is(&[(t0 + READY + 1, BusDrive::Start(ch(0x55)))]);
}

#[test]
fn usart_009_basic_no_smartcard() {
    let mut fx = Fx::of("USART-009-uart-no-sync-modes (P3)", UsartInstance::Uart4);
    fx.w(CR3, 0x20);
    fx.is(CR3, 0);
    fx.w(CR2, STOP_TWO);
    fx.w(BRR, 0x00A0);
    let t0 = fx.now();
    fx.w(CR1, M0 | PCE | TE | UE);
    fx.w(TDR, 0x55);
    fx.adv(12 * 160 + 10);
    let want = chr(
        0x55,
        Some(false),
        true,
        format(8, Parity::Even, StopBits::Two),
    );
    fx.start_is(1, t0 + 1 + 12 * 160, want);
}

#[test]
fn usart_009_basic_reserved_masks() {
    let cases = [
        (
            UsartInstance::Uart4,
            [0xFFFF_F070, 0xFE80_FFCF, 0x0000_00FF, 0],
        ),
        (
            UsartInstance::Uart5,
            [0xFFFF_F070, 0xFE80_FFCF, 0x0000_00FF, 0],
        ),
        (
            UsartInstance::Usart1,
            [0xFFFF_FF79, 0xFF8E_FFFF, 0x0000_FFFF, 0x0800_0000],
        ),
    ];
    for (inst, [cr2, cr3, gtpr, cr1]) in cases {
        let mut fx = Fx::of("USART-009-uart-no-sync-modes (P3)", inst);
        fx.w(CR2, 0xFFFF_FFFF);
        fx.w(CR3, 0xFFFF_FFFF);
        fx.w(GTPR, 0xFFFF_FFFF);
        fx.w(CR1, 0x0800_0000);
        fx.is(CR2, cr2);
        fx.is(CR3, cr3);
        fx.is(GTPR, gtpr);
        fx.is(CR1, cr1);
    }
}

/// TDR = 0x00 at ready, TDR = 0x11 at `t_S` + 100; returns ISR read in that second write instant.
fn two_writes(fx: &mut Fx, fifo: u32) -> u32 {
    let t0 = fx.setup(TE | fifo);
    fx.at(t0 + READY);
    fx.w(TDR, 0x00);
    fx.adv(1);
    let t_s = fx.t_s(1);
    fx.at(t_s + 100);
    fx.w_then(TDR, 0x11, ISR)
}

#[test]
fn usart_010_bit_aliases() {
    let mut fx = Fx::new("USART-010-isr-fifoen-bits");
    let isr = two_writes(&mut fx, 0);
    fx.bit_is("TXE (FIFOEN=0)", isr, B_TXE, false);
    let mut fx = Fx::new("USART-010-isr-fifoen-bits");
    let isr = two_writes(&mut fx, FIFOEN);
    fx.bit_is("TXFNF (FIFOEN=1)", isr, B_TXE, true);
}

#[test]
fn usart_011_fifo_bits_zero() {
    let mut fx = Fx::new("USART-011-isr-fifo-flags-off");
    let t0 = fx.setup(TE | RE);
    let t_r = t0 + READY;
    fx.rx(t_r, ch(0x5A));
    fx.at(t_r + 1540);
    let isr = fx.r(ISR);
    fx.bit_is("RXNE", isr, B_RXNE, true);
    for (name, bit) in [("TXFT", B_TXFT), ("RXFT", B_RXFT), ("RXFF", B_RXFF)] {
        fx.bit_is(name, isr, bit, false);
    }
}

/// Asserts TXFE (bit 23) == `want` and == TXE (bit 7) now.
fn txfe_is_txe(fx: &mut Fx, want: bool) {
    let isr = fx.r(ISR);
    fx.bit_is("TXFE (FIFOEN=0)", isr, B_TXFE, want);
    fx.bit_is("TXE", isr, B_TXE, want);
}

#[test]
fn usart_011_txfe_nofifo() {
    let mut fx = Fx::new("USART-011-isr-fifo-flags-off (P14)");
    let t0 = fx.setup(TE);
    fx.at(t0 + READY);
    txfe_is_txe(&mut fx, true);
    fx.w(TDR, 0x00);
    fx.at(t0 + READY + 100);
    fx.w(TDR, 0x11);
    txfe_is_txe(&mut fx, false);
    let t_s1 = fx.t_s(1);
    fx.at(t_s1 + 1599);
    txfe_is_txe(&mut fx, false);
    fx.at(t_s1 + 1600);
    txfe_is_txe(&mut fx, true);
}
