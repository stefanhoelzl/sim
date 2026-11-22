//! `LedStatus` with fake time and a fake USB link. Every expected edge is computed by hand from the README's numbers:
//! a blink of 200 ms on and 300 ms off, 1.5 s off after a code's last blink, and code 1 after 5 s.

use core::ops::Range;
use std::vec::Vec;

use super::LedState::{Off, On};
use super::*;

/// No session and no state machine running.
const IDLE: Activity = Activity {
    session: Session::Closed,
    machines: Machines::Stopped,
};

/// A session open, no state machine running.
const SESSION: Activity = Activity {
    session: Session::Open,
    machines: Machines::Stopped,
};

/// A state machine running, outside a session.
const RUNNING: Activity = Activity {
    session: Session::Closed,
    machines: Machines::Running,
};

const fn ms(t: u64) -> Millis {
    Millis::new(t)
}

const fn usb_ok() -> UsbState {
    UsbState::configured(ms(0))
}

/// The LED over `range` without a session or a running state machine, as [`edges_with`].
fn edges(
    led: &mut LedStatus,
    range: Range<u64>,
    usb: impl Fn(u64) -> UsbState,
) -> Vec<(u64, LedState)> {
    edges_with(led, range, usb, IDLE)
}

/// The LED over `range`, asked every millisecond with the USB link `usb` gives for that time and `activity`: the
/// level at the range's start and the time and level of each change.
fn edges_with(
    led: &mut LedStatus,
    range: Range<u64>,
    usb: impl Fn(u64) -> UsbState,
    activity: Activity,
) -> Vec<(u64, LedState)> {
    let mut changes: Vec<(u64, LedState)> = Vec::new();
    for t in range {
        let level = led.level(ms(t), usb(t), activity);
        if changes.last().is_none_or(|&(_, last)| last != level) {
            changes.push((t, level));
        }
    }
    changes
}

/// The edges of code 1 from boot without a configuration, asked every millisecond from 0 to 12000 ms.
const CODE_1_FROM_BOOT: [(u64, LedState); 10] = [
    (0, On),
    (5_000, Off),
    (6_500, On),
    (6_700, Off),
    (8_200, On),
    (8_400, Off),
    (9_900, On),
    (10_100, Off),
    (11_600, On),
    (11_800, Off),
];

#[test]
fn steady_on_without_a_code() {
    let mut led = LedStatus::default();
    assert_eq!(edges(&mut led, 0..30_000, |_| usb_ok()), [(0, On)]);
}

#[test]
fn code_1_starts_5_s_after_boot_without_a_configuration() {
    let mut led = LedStatus::default();
    let usb = UsbState::unconfigured(ms(0));
    assert_eq!(
        edges(&mut led, 0..12_000, |_| usb),
        CODE_1_FROM_BOOT,
        "steady on, then 1.5 s off, one blink, 1.5 s off; the next rounds at 6500 + k x 1700 ms"
    );
}

#[test]
fn the_100_ms_ticker_sees_the_same_levels_as_a_query_every_millisecond() {
    let usb = UsbState::unconfigured(ms(0));
    let mut led = LedStatus::default();
    // The first query that sees code 1 comes at 5037 ms, so every later edge comes 37 ms later than at a query
    // every millisecond.
    for t in (37..12_000).step_by(100) {
        let truth = CODE_1_FROM_BOOT
            .iter()
            .rev()
            .find(|&&(edge, _)| edge == 0 || edge + 37 <= t)
            .map(|&(_, level)| level);
        assert_eq!(Some(led.level(ms(t), usb, IDLE)), truth, "at {t} ms");
    }
}

#[test]
fn a_long_gap_between_queries_keeps_the_rounds_on_their_grid() {
    let mut led = LedStatus::default();
    let usb = UsbState::unconfigured(ms(0));
    assert_eq!(led.level(ms(0), usb, IDLE), On);
    assert_eq!(led.level(ms(5_000), usb, IDLE), Off);
    assert_eq!(
        led.level(ms(11_650), usb, IDLE),
        On,
        "the rounds blink at 6500, 8200, 9900, and 11600 ms"
    );
    assert_eq!(led.level(ms(11_800), usb, IDLE), Off);
}

#[test]
fn code_1_ends_when_usb_is_configured() {
    let mut led = LedStatus::default();
    let usb = |t| match t {
        ..7_100 => UsbState::unconfigured(ms(0)),
        _ => UsbState::configured(ms(7_100)),
    };
    assert_eq!(
        edges(&mut led, 0..12_000, usb),
        [
            (0, On),
            (5_000, Off),
            (6_500, On),
            (6_700, Off),
            (8_200, On)
        ],
        "code 1 ends mid-round at 7100 ms; its round ends at 5000 + 1500 + 1700 = 8200 ms, then steady on"
    );
}

#[test]
fn code_1_starts_5_s_after_a_usb_reset_a_deconfiguration_or_a_suspend() {
    // `fw` writes `UsbState::unconfigured` at a USB reset and at the host's deconfiguration alike.
    for after in [
        UsbState::unconfigured(ms(3_000)),
        usb_ok().after_suspend(ms(3_000)),
    ] {
        let mut led = LedStatus::default();
        let usb = |t| if t < 3_000 { usb_ok() } else { after };
        assert_eq!(
            edges(&mut led, 0..8_100, usb),
            [(0, On), (8_000, Off)],
            "{after:?}"
        );
    }
}

#[test]
fn a_suspend_of_an_unconfigured_link_restarts_the_5_s() {
    let mut led = LedStatus::default();
    let usb = |t| match t {
        ..4_000 => UsbState::unconfigured(ms(0)),
        _ => UsbState::unconfigured(ms(0)).after_suspend(ms(4_000)),
    };
    assert_eq!(edges(&mut led, 0..9_100, usb), [(0, On), (9_000, Off)]);
}

#[test]
fn code_1_ends_at_the_resume_from_a_suspend_that_came_while_configured() {
    let mut led = LedStatus::default();
    let suspended = usb_ok().after_suspend(ms(1_000));
    let usb = |t| match t {
        ..1_000 => usb_ok(),
        1_000..7_000 => suspended,
        _ => suspended.after_resume(ms(7_000)),
    };
    assert_eq!(
        edges(&mut led, 0..12_000, usb),
        [
            (0, On),
            (6_000, Off),
            (7_500, On),
            (7_700, Off),
            (9_200, On)
        ],
        "code 1 from 6000 ms; the round ends at 6000 + 1500 + 1700 = 9200 ms"
    );
}

#[test]
fn a_resume_without_an_earlier_configuration_keeps_the_5_s_from_the_suspend() {
    let mut led = LedStatus::default();
    let suspended = UsbState::unconfigured(ms(0)).after_suspend(ms(1_000));
    let usb = |t| match t {
        ..1_000 => UsbState::unconfigured(ms(0)),
        1_000..2_000 => suspended,
        _ => suspended.after_resume(ms(2_000)),
    };
    assert_eq!(edges(&mut led, 0..6_100, usb), [(0, On), (6_000, Off)]);
}

#[test]
fn a_suspend_remembers_the_configuration_and_a_resume_restores_it() {
    let configured = usb_ok();
    let unconfigured = UsbState::unconfigured(ms(0));
    let was_configured = configured.after_suspend(ms(500));
    let was_unconfigured = unconfigured.after_suspend(ms(500));
    assert_eq!(
        was_configured,
        UsbState {
            link: UsbLink::Suspended {
                was_configured: true
            },
            since: ms(500)
        }
    );
    assert_eq!(
        was_unconfigured,
        UsbState {
            link: UsbLink::Suspended {
                was_configured: false
            },
            since: ms(500)
        }
    );
    assert_eq!(
        was_configured.after_suspend(ms(900)),
        was_configured,
        "a second suspend"
    );
    assert_eq!(
        was_configured.after_resume(ms(900)),
        UsbState::configured(ms(900))
    );
    assert_eq!(
        was_unconfigured.after_resume(ms(900)),
        UsbState::unconfigured(ms(500))
    );
    assert_eq!(configured.after_resume(ms(900)), configured);
    assert_eq!(unconfigured.after_resume(ms(900)), unconfigured);
}

#[test]
fn code_1_blinks_once() {
    assert_eq!(ErrorCode::NoUsbHost.blinks(), 1);
    assert_eq!(ErrorCode::NoUsbHost.duration(), 1_700);
}

#[test]
fn a_slow_blink_of_500_ms_on_and_500_ms_off_while_a_session_is_open() {
    let mut led = LedStatus::default();
    assert_eq!(
        edges_with(&mut led, 0..2_000, |_| usb_ok(), SESSION),
        [(0, On), (500, Off), (1_000, On), (1_500, Off)]
    );
}

#[test]
fn a_fast_blink_of_100_ms_on_and_100_ms_off_while_any_state_machine_runs() {
    let mut led = LedStatus::default();
    assert_eq!(
        edges_with(&mut led, 0..400, |_| usb_ok(), RUNNING),
        [(0, On), (100, Off), (200, On), (300, Off)]
    );
}

#[test]
fn the_fast_blink_wins_over_the_slow_blink() {
    let mut led = LedStatus::default();
    let both = Activity {
        session: Session::Open,
        machines: Machines::Running,
    };
    assert_eq!(
        edges_with(&mut led, 0..400, |_| usb_ok(), both),
        [(0, On), (100, Off), (200, On), (300, Off)]
    );
}

#[test]
fn an_error_code_wins_over_the_fast_blink() {
    let mut led = LedStatus::default();
    let usb = UsbState::unconfigured(ms(0));
    let blinks = edges_with(&mut led, 4_800..12_000, |_| usb, RUNNING);
    assert_eq!(
        blinks[..2],
        [(4_800, On), (4_900, Off)],
        "the fast blink first"
    );
    assert_eq!(
        blinks[2..],
        CODE_1_FROM_BOOT[2..],
        "code 1 from 5000 ms, off until its first blink"
    );
}
