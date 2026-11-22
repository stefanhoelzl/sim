use super::*;
use sim_types::Freq;

const BAUD: u64 = 115_200;

fn fmt_at(baud: u64, data_bits: u8, parity: Parity, stop: StopBits) -> Format {
    Format {
        bit_time: BitTime::from_rate(Freq::hz(baud).unwrap()),
        data_bits,
        parity,
        stop,
    }
}

fn fmt(data_bits: u8, parity: Parity, stop: StopBits) -> Format {
    fmt_at(BAUD, data_bits, parity, stop)
}

fn n1(data_bits: u8) -> Format {
    fmt(data_bits, Parity::None, StopBits::One)
}

fn ch(data: u16, parity_error: bool, framing_error: bool) -> Received {
    Received::Char {
        data,
        parity_error,
        framing_error,
    }
}

fn bits(s: &Symbol) -> (u16, Option<bool>) {
    match *s {
        Symbol::Char {
            data, parity_bit, ..
        } => (data, parity_bit),
        Symbol::Break { .. } => panic!("not a character"),
    }
}

// ---- Symbol::char: data bits, parity ----

#[test]
fn char_cuts_data_to_the_data_bits() {
    assert_eq!(bits(&Symbol::char(0xFFFF, n1(6))).0, 0x3F);
    assert_eq!(bits(&Symbol::char(0xFFFF, n1(7))).0, 0x7F);
    assert_eq!(bits(&Symbol::char(0x180, n1(7))).0, 0x00);
    assert_eq!(bits(&Symbol::char(0xFFFF, n1(8))).0, 0xFF);
    assert_eq!(bits(&Symbol::char(0xFFFF, n1(9))).0, 0x1FF);
    // Beyond 16 data bits: all of the u16.
    assert_eq!(bits(&Symbol::char(0xFFFF, n1(16))).0, 0xFFFF);
    assert_eq!(bits(&Symbol::char(0xFFFF, n1(17))).0, 0xFFFF);
    assert_eq!(bits(&Symbol::char(0xFFFF, n1(40))).0, 0xFFFF);
}

#[test]
fn char_parity_bit_even_odd_none() {
    let even = fmt(8, Parity::Even, StopBits::One);
    let odd = fmt(8, Parity::Odd, StopBits::One);
    // 0x01: one 1 → even parity bit 1, odd parity bit 0.
    assert_eq!(bits(&Symbol::char(0x01, even)).1, Some(true));
    assert_eq!(bits(&Symbol::char(0x01, odd)).1, Some(false));
    // 0x03: two 1s → even 0, odd 1.
    assert_eq!(bits(&Symbol::char(0x03, even)).1, Some(false));
    assert_eq!(bits(&Symbol::char(0x03, odd)).1, Some(true));
    assert_eq!(bits(&Symbol::char(0x03, n1(8))).1, None);
    // Parity over the sent data bits only: 0x81 with 7 data bits is 0x01.
    let even7 = fmt(7, Parity::Even, StopBits::One);
    assert_eq!(bits(&Symbol::char(0x81, even7)).1, Some(true));
    let Symbol::Char {
        stop_ok, format, ..
    } = Symbol::char(0x81, even7)
    else {
        panic!("not a character")
    };
    assert!(stop_ok);
    assert_eq!(format, even7);
}

// ---- Symbol::duration ----

#[test]
fn duration_is_start_data_parity_stop_bit_times() {
    let bt = n1(8).bit_time;
    let half = |halves: u128| bt.span_parts(halves, BitTime::HALVES);
    let cases = [
        (6, Parity::Even, StopBits::Half, 17), // 1 + 6 + 1 + ½ = 8½ bits (revision 2)
        (6, Parity::None, StopBits::One, 16),
        (7, Parity::None, StopBits::One, 18),
        (7, Parity::Odd, StopBits::OneAndHalf, 21),
        (8, Parity::None, StopBits::One, 20),
        (8, Parity::None, StopBits::Half, 19),
        (8, Parity::Even, StopBits::Two, 24),
        (9, Parity::None, StopBits::Two, 24),
        (9, Parity::Odd, StopBits::OneAndHalf, 25),
    ];
    for (data_bits, parity, stop, halves) in cases {
        let s = Symbol::char(0, fmt(data_bits, parity, stop));
        assert_eq!(
            s.duration(),
            half(halves),
            "{data_bits} {parity:?} {stop:?}"
        );
    }
    // 8N1 at 115 200 baud: 10 bits = 86 805 555.5… ps, rounded once (not 10 × a rounded bit).
    assert_eq!(
        Symbol::char(0, n1(8)).duration(),
        Some(SimDuration::from_ps(86_805_556))
    );
    // ½ stop bit exact: 9½ bits.
    assert_eq!(
        Symbol::char(0, fmt(8, Parity::None, StopBits::Half)).duration(),
        bt.at_fraction(sim_types::Instant::ZERO, 9, 1, BitTime::HALVES)
            .and_then(|t| t.checked_since(sim_types::Instant::ZERO))
    );
}

#[test]
fn break_duration_is_its_bits() {
    let bt = n1(8).bit_time;
    let brk = Symbol::Break {
        bits: 13,
        bit_time: bt,
    };
    assert_eq!(brk.duration(), bt.span(13));
}

// ---- decode: matching formats ----

#[test]
fn matching_formats_round_trip_every_format() {
    let parities = [Parity::None, Parity::Even, Parity::Odd];
    let stops = [
        StopBits::Half,
        StopBits::One,
        StopBits::OneAndHalf,
        StopBits::Two,
    ];
    let formats = (6..=9).flat_map(|data_bits| {
        parities
            .into_iter()
            .flat_map(move |parity| stops.map(|stop| fmt(data_bits, parity, stop)))
    });
    for f in formats {
        for data in [0x001, 0x055, 0x0AA, 0x1FF, 0x13C] {
            let s = Symbol::char(data, f);
            let (sent, _) = bits(&s);
            assert_eq!(
                decode(&s, &f, None),
                ch(sent, false, false),
                "{f:?} {data:#x}"
            );
        }
    }
}

#[test]
fn all_zero_character_with_intact_stop_bit_is_no_break() {
    assert_eq!(
        decode(&Symbol::char(0, n1(8)), &n1(8), None),
        ch(0, false, false)
    );
}

#[test]
fn more_than_16_data_bits_read_as_zero_beyond_bit_15() {
    let f = n1(17);
    assert_eq!(
        decode(&Symbol::char(0xFFFF, f), &f, None),
        ch(0xFFFF, false, false)
    );
}

// ---- decode: parity ----

fn with_parity_bit(s: Symbol, bit: Option<bool>) -> Symbol {
    let Symbol::Char {
        data,
        stop_ok,
        format,
        ..
    } = s
    else {
        panic!("not a character")
    };
    Symbol::Char {
        data,
        parity_bit: bit,
        stop_ok,
        format,
    }
}

#[test]
fn wrong_parity_bit_is_a_parity_error() {
    for parity in [Parity::Even, Parity::Odd] {
        for data_bits in [6, 7, 8, 9] {
            let f = fmt(data_bits, parity, StopBits::One);
            let good = Symbol::char(0x2D, f);
            let (data, bit) = bits(&good);
            let bad = with_parity_bit(good, bit.map(|b| !b));
            assert_eq!(decode(&bad, &f, None), ch(data, true, false), "{f:?}");
        }
    }
}

#[test]
fn missing_parity_bit_of_a_parity_format_is_sent_as_one() {
    let f = fmt(8, Parity::Even, StopBits::One);
    // 0x01 needs an even parity bit of 1: a missing bit (sent as 1) passes; 0x03 needs 0: error.
    let s1 = with_parity_bit(Symbol::char(0x01, f), None);
    let s3 = with_parity_bit(Symbol::char(0x03, f), None);
    assert_eq!(decode(&s1, &f, None), ch(0x01, false, false));
    assert_eq!(decode(&s3, &f, None), ch(0x03, true, false));
}

#[test]
fn receiver_without_parity_reports_no_parity_error() {
    // 8E1 0x01 (parity bit 1) into 8N1: the parity bit is sampled as the stop bit (High).
    let s = Symbol::char(0x01, fmt(8, Parity::Even, StopBits::One));
    assert_eq!(decode(&s, &n1(8), None), ch(0x01, false, false));
}

#[test]
fn receiver_with_parity_samples_the_senders_stop_bit_as_parity() {
    // 8N1 into 8E1: the parity point samples the stop bit (High); the rx stop point samples idle (High).
    let rx = fmt(8, Parity::Even, StopBits::One);
    assert_eq!(
        decode(&Symbol::char(0x01, n1(8)), &rx, None),
        ch(0x01, false, false)
    );
    assert_eq!(
        decode(&Symbol::char(0x03, n1(8)), &rx, None),
        ch(0x03, true, false)
    );
}

// ---- decode: stop bits and framing ----

fn broken_stop(s: Symbol) -> Symbol {
    let Symbol::Char {
        data,
        parity_bit,
        format,
        ..
    } = s
    else {
        panic!("not a character")
    };
    Symbol::Char {
        data,
        parity_bit,
        stop_ok: false,
        format,
    }
}

#[test]
fn broken_stop_bit_is_a_framing_error_for_full_stop_lengths() {
    for stop in [StopBits::One, StopBits::OneAndHalf, StopBits::Two] {
        let f = fmt(8, Parity::None, stop);
        let s = broken_stop(Symbol::char(0x5A, f));
        assert_eq!(decode(&s, &f, None), ch(0x5A, false, true), "{stop:?}");
    }
}

#[test]
fn half_stop_receiver_samples_no_stop_bit() {
    // RM0456 r7 §66.5.7 p.2774: with 0.5 stop bits no sampling is done, no framing error or break is detected.
    let half = fmt(8, Parity::None, StopBits::Half);
    let broken = broken_stop(Symbol::char(0x5A, half));
    assert_eq!(decode(&broken, &half, None), ch(0x5A, false, false));
    // A frame-covering break: data 0, no framing error, no break.
    assert_eq!(decode(&brk(13), &half, None), ch(0x00, false, false));
    // A 1-stop receiver samples at 9½, after the sender's ½ stop bit: idle High, no framing error.
    assert_eq!(decode(&broken, &n1(8), None), ch(0x5A, false, false));
}

#[test]
fn only_the_first_stop_bit_is_checked() {
    // 8N2, the line cut Low after the first stop bit's middle: the second stop bit reads Low, unchecked.
    let f = fmt(8, Parity::None, StopBits::Two);
    let cut = Truncated {
        bits_sent: 10,
        line: Level::Low,
    };
    assert_eq!(
        decode(&Symbol::char(0x5A, f), &f, Some(&cut)),
        ch(0x5A, false, false)
    );
}

// ---- decode: breaks ----

fn brk(bits: u32) -> Symbol {
    Symbol::Break {
        bits,
        bit_time: n1(8).bit_time,
    }
}

#[test]
fn break_covering_the_frame_is_received_as_break() {
    assert_eq!(decode(&brk(10), &n1(8), None), Received::Break);
    assert_eq!(decode(&brk(13), &n1(8), None), Received::Break);
    let even = fmt(8, Parity::Even, StopBits::One);
    assert_eq!(decode(&brk(11), &even, None), Received::Break);
}

#[test]
fn break_shorter_than_the_frame_is_a_character() {
    // 5 bit times Low: start + data bits 0..3 Low, then High.
    assert_eq!(decode(&brk(5), &n1(8), None), ch(0xF0, false, false));
    // 9 bit times: all data Low, the stop bit (9½) High: a 0x00 character.
    assert_eq!(decode(&brk(9), &n1(8), None), ch(0x00, false, false));
    // 10 bit times into 8E1: the stop point (10½) is High; data 0 with parity sampled Low is valid.
    let even = fmt(8, Parity::Even, StopBits::One);
    assert_eq!(decode(&brk(10), &even, None), ch(0x00, false, false));
}

#[test]
fn zero_data_with_high_parity_is_no_break() {
    // 8E1 receiver, 0x00 sent with a wrong parity bit 1 and a broken stop bit.
    let f = fmt(8, Parity::Even, StopBits::One);
    let s = broken_stop(with_parity_bit(Symbol::char(0, f), Some(true)));
    assert_eq!(decode(&s, &f, None), ch(0x00, true, true));
}

// ---- decode: mismatched formats (rule 2) ----

#[test]
fn seven_bit_0x7f_into_8n1_reads_0xff_without_framing_error() {
    // crates/sim-periph-stm32/spec/usart/tests.md usart_124: bit 7 samples the 7N1 stop bit, the stop point
    // samples idle.
    assert_eq!(
        decode(&Symbol::char(0x7F, n1(7)), &n1(8), None),
        ch(0xFF, false, false)
    );
}

#[test]
fn nine_bit_into_8n1_samples_bit_8_as_the_stop_bit() {
    // 9N1 0x0FF into 8N1: data 0xFF, the stop point samples data bit 8 (Low): framing error.
    assert_eq!(
        decode(&Symbol::char(0x0FF, n1(9)), &n1(8), None),
        ch(0xFF, false, true)
    );
    // 6-bit data into a 7-bit receiver: bit 6 samples the stop bit.
    assert_eq!(
        decode(&Symbol::char(0x15, n1(6)), &n1(7), None),
        ch(0x55, false, false)
    );
}

#[test]
fn slower_sender_is_sampled_at_the_receivers_points() {
    // Sender at half the receiver's rate: rx bit k samples sender position (k + ½) / 2.
    // 0x55 sent: positions 0.75 start, 1.25/1.75 d0=1, 2.25/2.75 d1=0, 3.25/3.75 d2=1, 4.25 d3=0 → 0x66;
    // stop point 4.75: d3 = 0 → framing error.
    let s = Symbol::char(0x55, fmt_at(BAUD / 2, 8, Parity::None, StopBits::One));
    assert_eq!(decode(&s, &n1(8), None), ch(0x66, false, true));
}

#[test]
fn faster_sender_is_sampled_at_the_receivers_points() {
    // Sender at twice the receiver's rate: rx bit k samples sender bit 2k + 1.
    // 0x0F sent: d2=1, d4=0, d6=0, stop=1, then idle → 0xF9, stop High.
    let s = Symbol::char(0x0F, fmt_at(BAUD * 2, 8, Parity::None, StopBits::One));
    assert_eq!(decode(&s, &n1(8), None), ch(0xF9, false, false));
}

#[test]
fn small_rate_deviation_samples_the_right_bits() {
    // 3 % fast and slow senders: the last sampling point (9½) still falls into the stop bit.
    for baud in [BAUD * 103 / 100, BAUD * 97 / 100] {
        let s = Symbol::char(0xA5, fmt_at(baud, 8, Parity::Even, StopBits::One));
        let rx = fmt(8, Parity::Even, StopBits::One);
        assert_eq!(decode(&s, &rx, None), ch(0xA5, false, false), "{baud}");
    }
}

// ---- decode: truncated characters (planned rule 3) ----

#[test]
fn truncated_character_samples_the_line_level_from_bits_sent_on() {
    // 0x00 cut after start, d0, d1 (bits_sent 3), line High (pull-up): d2..d7 and stop read High.
    let high = Truncated {
        bits_sent: 3,
        line: Level::High,
    };
    assert_eq!(
        decode(&Symbol::char(0x00, n1(8)), &n1(8), Some(&high)),
        ch(0xFC, false, false)
    );
    // 0xFF cut after d3 (bits_sent 5), line pulled Low: d4..d7 and stop read Low.
    let low = Truncated {
        bits_sent: 5,
        line: Level::Low,
    };
    assert_eq!(
        decode(&Symbol::char(0xFF, n1(8)), &n1(8), Some(&low)),
        ch(0x0F, false, true)
    );
}

#[test]
fn abort_before_the_start_bit_middle_with_the_line_low_is_a_break() {
    let cut = Truncated {
        bits_sent: 0,
        line: Level::Low,
    };
    assert_eq!(
        decode(&Symbol::char(0xFF, n1(8)), &n1(8), Some(&cut)),
        Received::Break
    );
}

#[test]
fn truncated_break_reads_the_line_after_the_cut() {
    let cut = Truncated {
        bits_sent: 3,
        line: Level::High,
    };
    assert_eq!(decode(&brk(20), &n1(8), Some(&cut)), ch(0xFC, false, false));
}

#[test]
fn abort_after_the_frame_changes_nothing_sampled() {
    // bits_sent past the receiver's last sampling point: the full character.
    let cut = Truncated {
        bits_sent: 10,
        line: Level::Low,
    };
    assert_eq!(
        decode(&Symbol::char(0x5A, n1(8)), &n1(8), Some(&cut)),
        ch(0x5A, false, false)
    );
}

// ---- drive, serde ----

#[test]
fn uart_drive_starts_and_aborts() {
    let start: UartDrive = BusDrive::Start(Symbol::char(0x41, n1(8)));
    assert_eq!(start.clone(), start);
    assert_ne!(start, UartDrive::Abort);
    assert!(format!("{start:?}").starts_with("Start(Char"));
}

#[test]
fn values_serde_round_trip() {
    let symbols = [
        Symbol::char(0x41, fmt(7, Parity::Odd, StopBits::OneAndHalf)),
        Symbol::char(0x41, fmt(9, Parity::Even, StopBits::Two)),
        Symbol::char(0x41, fmt(6, Parity::None, StopBits::Half)),
        brk(12),
    ];
    for s in symbols {
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Symbol>(&json).unwrap(), s);
    }
    let t = Truncated {
        bits_sent: 4,
        line: Level::High,
    };
    let json = serde_json::to_string(&t).unwrap();
    assert_eq!(serde_json::from_str::<Truncated>(&json).unwrap(), t);
    assert!(format!("{t:?} {:?}", Received::Break).contains("Break"));
}

#[test]
fn a_bit_time_past_the_time_range_has_no_duration_and_samples_the_idle_line() {
    // 10^-7 bits/s: one bit is 10^19 ps, so the sampling points from bit 2 on lie past the time range.
    let slow = Format {
        bit_time: BitTime::from_rate(Freq::new(1, 10_000_000).unwrap()),
        ..n1(8)
    };
    let sent = Symbol::char(0x00, slow);
    assert_eq!(sent.duration(), None);
    assert_eq!(decode(&sent, &slow, None), ch(0xFE, false, false));
}
