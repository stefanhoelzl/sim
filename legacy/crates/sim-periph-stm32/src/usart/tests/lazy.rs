//! The laziness of IDLE and RTOF (timelines.md "Concepts", the `Step`; USART-074-idle-detect,
//! USART-077-receiver-timeout..USART-079-timeout-re-off): they are cycles the flags are set
//! from, so a gap nobody observes costs no event, a read or the interrupt line shows the flag at the same instant
//! a read after every kc does, and `IDLECF` / `RTOCF` clear what is set but not a rise still ahead.

use super::*;

const ICR: u32 = 0x20;
const RTOR: u32 = 0x14;
const IDLECF: u32 = 1 << 4;
const RTOCF: u32 = 1 << 11;
const IDLEIE: u32 = 1 << 4;
const RTOIE: u32 = 1 << 26;
const RTOEN: u32 = 1 << 23;

/// A receiver (RTOR = 5 bit times when `rto`) that gets one character at kc 100 with `cr1` extra bits in `CR1`.
fn receiving(cr1: u32, rto: bool) -> Rig {
    let mut h = running();
    if rto {
        h.w(CR2, RTOEN);
        h.w(RTOR, 5);
    }
    h.w(CR1, RE | UE | cr1);
    deliver(&mut h, 100, ch(0x55));
    h
}

/// The first kc at which a read of `ISR` shows a flag of `mask`, reading after every kc.
fn first_seen(h: &mut Rig, mask: u32, until_kc: u64) -> Option<u64> {
    (101..until_kc).find(|&kc| {
        h.advance_to(t(kc));
        h.r(ISR) & mask != 0
    })
}

fn irq_rises(h: &Rig) -> Vec<Instant> {
    h.irq_history()
        .into_iter()
        .filter(|&(at, level)| at != Instant::ZERO && level == Level::High)
        .map(|(at, _)| at)
        .collect()
}

#[test]
fn a_polled_receiver_costs_no_event_for_its_idle_and_timeout_gaps() {
    let mut h = receiving(0, true);
    // The character ends and RXNE is set; the idle frame and the timeout count that follow are not events.
    h.advance_to(t(1800));
    assert_eq!(h.r(ISR) & isr::RXNE, isr::RXNE);
    let now = h.h.now();
    let ahead = h.inspect(|m| {
        (
            m.tx_end().next_change(now),
            m.rx_done().next_change(now),
            m.irq_line().next_change(now),
        )
    });
    assert_eq!(
        ahead,
        (None, None, None),
        "no trigger and no line change ahead"
    );
    h.advance_to(t(1_000_000));
    assert_eq!(h.r(ISR) & (isr::IDLE | isr::RTOF), isr::IDLE | isr::RTOF);
}

/// The interrupt line rises at the kc a read after every kc first sees the flag.
#[test]
fn the_line_rises_when_a_read_every_kc_first_sees_the_flag() {
    for (cr1, mask) in [(IDLEIE, isr::IDLE), (RTOIE, isr::RTOF)] {
        let mut polled = receiving(0, true);
        let seen = first_seen(&mut polled, mask, 5000).expect("the flag is set");
        let mut lazy = receiving(cr1, true);
        lazy.advance_to(t(5000));
        assert_eq!(irq_rises(&lazy), [t(seen)], "mask {mask:#x}");
        // A read at one instant, with nothing read before, shows the same.
        let mut late = receiving(0, true);
        late.advance_to(t(seen - 1));
        assert_eq!(late.r(ISR) & mask, 0);
        late.advance_to(t(seen));
        assert_eq!(late.r(ISR) & mask, mask);
    }
}

/// `IDLECF` before the rise clears nothing that is set and leaves the rise (L4-Q1); after the rise it clears.
#[test]
fn a_clear_before_the_rise_keeps_the_rise_and_a_clear_after_it_clears() {
    for (cf, mask) in [(IDLECF, isr::IDLE), (RTOCF, isr::RTOF)] {
        let mut probe = receiving(0, true);
        let seen = first_seen(&mut probe, mask, 5000).expect("the flag is set");
        let mut h = receiving(0, true);
        h.advance_to(t(seen - 5));
        h.w(ICR, cf);
        h.advance_to(t(seen));
        assert_eq!(h.r(ISR) & mask, mask, "the rise ahead stays");
        h.w(ICR, cf);
        assert_eq!(h.r(ISR) & mask, 0, "set: cleared");
        h.advance_to(t(seen + 100));
        assert_eq!(h.r(ISR) & mask, 0, "and stays low");
    }
}

/// A new start bit drops the idle rise ahead; the flag is set after the next character's idle frame, and a flag
/// set stays through a start bit.
#[test]
fn a_start_bit_drops_the_rise_ahead_and_keeps_a_flag_set() {
    let mut h = receiving(0, false);
    h.advance_to(t(1900));
    assert_eq!(h.r(ISR) & isr::IDLE, 0, "the idle frame is not over");
    deliver(&mut h, 3000, ch(0x66));
    h.advance_to(t(3300));
    assert_eq!(h.r(ISR) & isr::IDLE, 0, "the count was stopped");
    h.advance_to(t(30_000));
    assert_eq!(h.r(ISR) & isr::IDLE, isr::IDLE);
    deliver(&mut h, 40_000, ch(0x77));
    h.advance_to(t(40_100));
    assert_eq!(h.r(ISR) & isr::IDLE, isr::IDLE, "a flag set stays");
}

/// `UE` off discards the flags and the rises ahead.
#[test]
fn ue_off_discards_the_flags_and_the_rises_ahead() {
    let mut h = receiving(IDLEIE | RTOIE, true);
    h.advance_to(t(1800));
    let rises = irq_rises(&h).len();
    h.w(CR1, 0);
    h.advance_to(t(1_000_000));
    assert_eq!(h.r(ISR) & (isr::IDLE | isr::RTOF), 0);
    assert_eq!(irq_rises(&h).len(), rises, "no rise after the discard");
}

/// An asserted line (`RXNEIE` with RXNE) stays high when an idle rise is ahead: one rise.
#[test]
fn an_asserted_line_stays_high_with_a_rise_ahead() {
    const RXNEIE: u32 = 1 << 5;
    let mut h = receiving(RXNEIE | IDLEIE, false);
    h.advance_to(t(1_000_000));
    assert_eq!(irq_rises(&h).len(), 1);
}

/// A receiver whose flags are set from the first character and that gets a second one at kc 30 100, read at kc
/// 32 000: the second character is complete (RXNE) and its idle frame and timeout are still ahead.
fn set_with_a_rise_ahead(cr1: u32) -> Rig {
    let mut h = receiving(cr1, true);
    h.advance_to(t(30_000));
    assert_eq!(h.r(ISR) & (isr::IDLE | isr::RTOF), isr::IDLE | isr::RTOF);
    deliver(&mut h, 30_100, ch(0x66));
    h.advance_to(t(32_000));
    assert_eq!(h.r(ISR) & isr::RXNE, isr::RXNE);
    h
}

/// A flag set, then a character, then `IDLECF` / `RTOCF` before that character's idle frame / timeout ends:
/// the clear takes the flag down, the rise the character placed comes (RM0456 r7 §66.8.10 bit 4 note p.2833,
/// USART-074-idle-detect, USART-075-idle-clear, USART-077-receiver-timeout).
#[test]
fn a_clear_while_set_keeps_the_rise_a_later_character_placed() {
    for (cf, mask, ie) in [(IDLECF, isr::IDLE, IDLEIE), (RTOCF, isr::RTOF, RTOIE)] {
        let mut h = set_with_a_rise_ahead(ie);
        h.w(ICR, cf);
        assert_eq!(h.r(ISR) & mask, 0, "cleared");
        h.advance_to(t(40_000));
        assert_eq!(h.r(ISR) & mask, mask, "the rise ahead came");
        assert_eq!(irq_rises(&h).len(), 2, "mask {mask:#x}: set, then again");
    }
}

/// A clear after the later rise clears for good.
#[test]
fn a_clear_after_the_later_rise_clears_for_good() {
    for (cf, mask) in [(IDLECF, isr::IDLE), (RTOCF, isr::RTOF)] {
        let mut h = set_with_a_rise_ahead(0);
        h.advance_to(t(40_000));
        h.w(ICR, cf);
        assert_eq!(h.r(ISR) & mask, 0);
        h.advance_to(t(50_000));
        assert_eq!(h.r(ISR) & mask, 0);
    }
}

/// The count is cycles: a kernel-clock change before the rise moves it by the cycles that remain, and the line
/// rises there (L4-Q5).
#[test]
fn a_kernel_clock_change_before_the_rise_moves_it_by_cycles() {
    for (cr1, mask) in [(IDLEIE, isr::IDLE), (RTOIE, isr::RTOF)] {
        let mut probe = receiving(0, true);
        let seen = first_seen(&mut probe, mask, 5000).expect("the flag is set");
        let change = seen - 400;
        let mut h = receiving(cr1, true);
        h.advance_to(t(change));
        h.clock(Freq::hz(8_000_000).ok());
        // The cycles that remain take twice as long.
        let due = Instant::from_ps(t(change).as_ps() + 2 * (seen - change) * KC_PS);
        let kc2 = 2 * KC_PS;
        h.advance_to(Instant::from_ps(due.as_ps() - kc2));
        assert_eq!(h.r(ISR) & mask, 0, "mask {mask:#x}: not yet");
        h.advance_to(Instant::from_ps(due.as_ps() + kc2));
        assert_eq!(h.r(ISR) & mask, mask, "mask {mask:#x}: set");
        let rises = irq_rises(&h);
        assert_eq!(rises.len(), 1);
        assert!(rises[0].as_ps().abs_diff(due.as_ps()) <= kc2, "{rises:?}");
    }
}

/// A restore with a rise ahead (and, in the second case, one placed while the flag was set) continues like the
/// original: the flags, the line and the clear. The restore goes into a fresh harness of the same USART.
#[test]
fn a_restore_mid_idle_continues_like_the_original() {
    type Make = fn() -> Rig;
    let cases: [(Make, u64); 2] = [
        (|| receiving(IDLEIE | RTOIE, true), 1800),
        (|| set_with_a_rise_ahead(IDLEIE | RTOIE), 32_000),
    ];
    for (make, kc) in cases {
        let finish = |h: &mut Rig| {
            h.advance_to(t(kc + 500));
            h.w(ICR, IDLECF | RTOCF);
            h.advance_to(t(60_000));
            h.r(ISR)
        };
        let after = |rises: Vec<Instant>| {
            rises
                .into_iter()
                .filter(|&at| at > t(kc))
                .collect::<Vec<_>>()
        };
        let mut original = make();
        original.advance_to(t(kc));
        let snapshot = original.h.snapshot().unwrap();
        let mut restored = Rig::new(Usart::usart());
        restored.h.restore(&snapshot).unwrap();
        let want = finish(&mut original);
        assert_eq!(finish(&mut restored), want, "kc {kc}");
        assert_eq!(after(irq_rises(&restored)), after(irq_rises(&original)));
        assert!(!after(irq_rises(&original)).is_empty(), "a rise is pending");
    }
}
