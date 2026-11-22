//! The break request during a break (USART-050-sbkrq-sets-sbkf..USART-052-sbkf-clear) and the receiver timeout
//! with the receiver off (USART-079-timeout-re-off): behavior the L3 tests leave open.

use super::*;

const ICR: u32 = 0x20;
const RTOR: u32 = 0x14;
const RTOCF: u32 = 1 << 11;
const RTOEN: u32 = 1 << 23;
const TCCF: u32 = 1 << 6;

/// The instants of the `Start`s of a break on `tx`.
fn breaks(h: &Rig) -> Vec<Instant> {
    h.sent()
        .into_iter()
        .filter(|(_, drive)| matches!(drive, BusDrive::Start(Symbol::Break { .. })))
        .map(|(at, _)| at)
        .collect()
}

/// A transmitter after its idle frame, ready for a break at kc 1700.
fn ready_to_break() -> Rig {
    let mut h = running();
    h.w(CR1, TE | UE);
    h.advance_to(t(1700));
    h.w(ICR, TCCF);
    h
}

/// A request while `SBKF` is set (it stays set from the write to the end of the low part, USART-052-sbkf-clear)
/// is part of that break: one break follows, not two. [RM0456 r7 §66.8.9 bit 1 p.2828, §66.8.10 bit 18 p.2830:
/// the flag is "set by software ... reset by hardware during the stop bit of break transmission"; a second break
/// for a request while it is set is not stated (HW-CHECK).]
#[test]
fn a_request_while_sbkf_is_set_makes_no_second_break() {
    let mut h = ready_to_break();
    h.w(RQR, SBKRQ);
    h.w(RQR, SBKRQ);
    h.advance_to(t(2300));
    assert_eq!(breaks(&h), [t(1701)], "one break for two requests");
    h.w(RQR, SBKRQ);
    assert_eq!(h.r(ISR) & SBKF, SBKF, "still set in the low part");
    h.advance_to(t(1701 + 1600));
    assert_eq!(h.r(ISR) & SBKF, 0, "cleared at the end of the low part");
    h.advance_to(t(8000));
    assert_eq!(
        breaks(&h),
        [t(1701)],
        "the request in the low part is part of the break"
    );
}

/// A request after the low part (SBKF clear again, in the stop bits) is a new request: a second break follows
/// the stop bits (USART-051-break-transmit).
#[test]
fn a_request_in_the_stop_bits_of_a_break_makes_the_next_break() {
    let mut h = ready_to_break();
    h.w(RQR, SBKRQ);
    h.advance_to(t(1701 + 1600 + 100));
    assert_eq!(h.r(ISR) & SBKF, 0);
    h.w(RQR, SBKRQ);
    assert_eq!(h.r(ISR) & SBKF, SBKF);
    h.advance_to(t(1701 + 1600 + 320));
    assert_eq!(breaks(&h), [t(1701), t(1701 + 1920)]);
}

/// A receiver with RTOEN, RTOR = 5, that got one character at kc 100.
fn timing_out_receiver() -> Rig {
    let mut h = running();
    h.w(CR2, RTOEN);
    h.w(RTOR, 5);
    h.w(CR1, RE | UE);
    deliver(&mut h, 100, ch(0x55));
    h
}

/// [`timing_out_receiver`] and the kc a read after every kc first sees RTOF.
fn timing_out() -> (Rig, u64) {
    let mut probe = timing_out_receiver();
    let seen = (101..5000)
        .find(|&kc| rtof(&mut probe, kc))
        .expect("RTOF is set");
    (timing_out_receiver(), seen)
}

fn rtof(h: &mut Rig, kc: u64) -> bool {
    h.advance_to(t(kc));
    h.r(ISR) & isr::RTOF != 0
}

/// `RE` cleared with the RTOF rise ahead: the count goes on, RTOF is not set while the receiver is off, and
/// `RE` set after the count has elapsed sets it one kc later (USART-079-timeout-re-off).
#[test]
fn re_off_holds_back_the_rise_and_re_on_sets_it_after_the_elapsed_count() {
    let (mut h, seen) = timing_out();
    h.advance_to(t(seen - 50));
    h.w(CR1, UE);
    assert!(!rtof(&mut h, seen + 400), "no RTOF with RE = 0");
    h.w(CR1, RE | UE);
    assert_eq!(h.r(ISR) & isr::RTOF, 0, "not in the writing kc");
    assert!(rtof(&mut h, seen + 401), "one kc after the write");
}

/// `RE` back on before the count elapsed: RTOF comes at the instant the uninterrupted count gives.
#[test]
fn re_back_on_before_the_count_elapsed_keeps_the_instant() {
    let (mut h, seen) = timing_out();
    h.advance_to(t(seen - 50));
    h.w(CR1, UE);
    h.advance_to(t(seen - 20));
    h.w(CR1, RE | UE);
    assert!(!rtof(&mut h, seen - 1));
    assert!(rtof(&mut h, seen));
}

/// A character on the line while `RE` = 0 is not seen: it does not restart the count, so `RE` set after it
/// finds the count elapsed even after RTOF was cleared meanwhile.
#[test]
fn a_character_with_re_off_does_not_restart_the_count() {
    let (mut h, seen) = timing_out();
    h.advance_to(t(seen - 50));
    h.w(CR1, UE);
    h.r(RDR);
    deliver(&mut h, seen + 100, ch(0x66));
    h.advance_to(t(seen + 2500));
    assert_eq!(h.r(ISR) & isr::RXNE, 0, "not received");
    h.w(ICR, RTOCF);
    h.w(CR1, RE | UE);
    assert!(rtof(&mut h, seen + 2501));
}
