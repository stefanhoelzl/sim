//! The module's LED on GPIO 25 (README "LED and watchdog"): steady on, a slow blink, a fast blink, or the active
//! error code.
//!
//! A code shows an error that only the LED can show, as long as it lasts. An error code wins over the fast blink
//! (any state machine runs), the fast blink over the slow blink (a bridge session is open), and the slow blink over
//! steady on.
//!
//! [`LedStatus`] decides the pattern from the time, the USB link ([`UsbState`]), which `fw` keeps as a latest value,
//! and the bridge's [`Activity`]; its LED task asks [`LedStatus::level`] every 100 ms. A blink follows the time since
//! boot: the slow blink is on for the first 500 ms of each second, the fast blink for the first 100 ms of each 200 ms.
//!
//! ```text
//!  one round of code n: n blinks, then the pause
//!    ┌─────┐       ┌─────┐               ┌─────┐
//!    │ on  │  off  │ on  │      ...      │ on  │           off
//!  ──┘     └───────┘     └──           ──┘     └──────────────────────────
//!     200     300    200                  200            1500 ms
//! ```
//!
//! A round shows the active code once, followed by its 1.5 s off; the code is taken at the round's start, so a code
//! that ends mid-round finishes the round. When the code starts after another pattern, the first round starts with
//! the 1.5 s off, so its first blink stands apart. When no code is active at a round's end, the other patterns
//! follow.

use crate::bridge::{Machines, Session};
use crate::clocks::Millis;

/// Whether the LED is lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedState {
    /// Dark.
    Off,
    /// Lit.
    On,
}

/// The on-phase of one blink of an error code, in ms.
const BLINK_ON: u64 = 200;
/// The off-phase between two blinks of an error code, in ms.
const BLINK_OFF: u64 = 300;
/// The off-phase after an error code's last blink, in ms.
const PAUSE: u64 = 1_500;
/// How long the link stays unconfigured before code 1 starts, in ms.
const USB_DEADLINE: u64 = 5_000;
/// The period of the slow blink, in ms: 500 ms on, 500 ms off.
const SLOW_BLINK: u64 = 1_000;
/// The period of the fast blink, in ms: 100 ms on, 100 ms off.
const FAST_BLINK: u64 = 200;

/// What the bridge does, which the blinks show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Activity {
    /// Whether a bridge session is open.
    pub session: Session,
    /// Whether any state machine runs.
    pub machines: Machines,
}

impl Activity {
    /// The LED at `now` without an error code: the fast blink while any state machine runs, else the slow blink while
    /// a session is open, else on.
    const fn level(self, now: Millis) -> LedState {
        let period = match (self.machines, self.session) {
            (Machines::Running, _) => FAST_BLINK,
            (Machines::Stopped, Session::Open) => SLOW_BLINK,
            (Machines::Stopped, Session::Closed) => return LedState::On,
        };
        if now.get() % period < period / 2 {
            LedState::On
        } else {
            LedState::Off
        }
    }
}

/// The USB link as the host left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UsbLink {
    /// The host configured the device.
    Configured,
    /// The device is not configured: after boot, a USB reset, or the host's deconfiguration.
    Unconfigured,
    /// The host suspended the bus.
    Suspended {
        /// The device was configured when the suspend came.
        was_configured: bool,
    },
}

/// The USB link and the time of its last change, written by `fw`'s USB handler.
///
/// ```
/// use fw_core::clocks::Millis;
/// use fw_core::led::UsbState;
///
/// let suspended = UsbState::configured(Millis::new(100)).after_suspend(Millis::new(900));
/// assert_eq!(suspended.after_resume(Millis::new(2_000)), UsbState::configured(Millis::new(2_000)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbState {
    /// The link.
    link: UsbLink,
    /// When the link last changed; code 1 starts 5 s after it while the link is not configured.
    since: Millis,
}

impl UsbState {
    /// The link unconfigured since `now`: at boot, after a USB reset, or after the host's deconfiguration.
    #[must_use]
    pub const fn unconfigured(now: Millis) -> Self {
        Self {
            link: UsbLink::Unconfigured,
            since: now,
        }
    }

    /// The link configured by the host at `now`.
    #[must_use]
    pub const fn configured(now: Millis) -> Self {
        Self {
            link: UsbLink::Configured,
            since: now,
        }
    }

    /// The state after a suspend at `now`; a suspend of a suspended link changes nothing.
    #[must_use]
    pub const fn after_suspend(self, now: Millis) -> Self {
        match self.link {
            UsbLink::Suspended { .. } => self,
            UsbLink::Configured | UsbLink::Unconfigured => Self {
                link: UsbLink::Suspended {
                    was_configured: matches!(self.link, UsbLink::Configured),
                },
                since: now,
            },
        }
    }

    /// The state after a resume at `now`: configured again if it was configured at the suspend, else unconfigured
    /// since the suspend, so the 5 s run on; a resume of a link that is not suspended changes nothing.
    #[must_use]
    pub const fn after_resume(self, now: Millis) -> Self {
        match self.link {
            UsbLink::Suspended {
                was_configured: true,
            } => Self::configured(now),
            UsbLink::Suspended {
                was_configured: false,
            } => Self::unconfigured(self.since),
            UsbLink::Configured | UsbLink::Unconfigured => self,
        }
    }

    /// Whether code 1 is active at `now`: the link has not been configured for 5 s since its last change.
    const fn lacks_host(self, now: Millis) -> bool {
        !matches!(self.link, UsbLink::Configured) && now.since(self.since) >= USB_DEADLINE
    }
}

/// An error code the LED blinks: its number is the number of blinks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErrorCode {
    /// 1: no USB host configured the device.
    NoUsbHost,
}

impl ErrorCode {
    /// The number of blinks, the code's number.
    const fn blinks(self) -> u64 {
        match self {
            Self::NoUsbHost => 1,
        }
    }

    /// The time from the first blink's start to the end of the pause after the last, in ms.
    const fn duration(self) -> u64 {
        self.blinks() * (BLINK_ON + BLINK_OFF) - BLINK_OFF + PAUSE
    }

    /// The LED `offset` ms after the first blink's start, within [`Self::duration`].
    const fn level_at(self, offset: u64) -> LedState {
        let blinking = self.blinks() * (BLINK_ON + BLINK_OFF) - BLINK_OFF;
        if offset < blinking && offset % (BLINK_ON + BLINK_OFF) < BLINK_ON {
            LedState::On
        } else {
            LedState::Off
        }
    }
}

/// One round of an error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Round {
    /// The code of the round, taken at its start.
    code: ErrorCode,
    /// When the first blink starts: the round's start, or 1.5 s later for a first round after a lit LED.
    blinks_from: Millis,
}

impl Round {
    /// The round of `code` that starts at `start` with its first blink.
    const fn at(start: Millis, code: ErrorCode) -> Self {
        Self {
            code,
            blinks_from: start,
        }
    }

    /// The first round of `code` after another pattern, from `start`: the 1.5 s off, then the blinks.
    const fn after_other(start: Millis, code: ErrorCode) -> Self {
        Self::at(start.after(PAUSE), code)
    }

    const fn end(self) -> Millis {
        self.blinks_from.after(self.code.duration())
    }

    /// The LED at `now`, before the round's end.
    fn level(self, now: Millis) -> LedState {
        if now < self.blinks_from {
            LedState::Off
        } else {
            self.code.level_at(now.since(self.blinks_from))
        }
    }
}

/// What the LED shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Pattern {
    /// No error code: the bridge's [`Activity`] decides.
    #[default]
    NoCode,
    /// A round of an error code.
    Code(Round),
}

impl Pattern {
    /// The pattern at `now`, with the `active` code, if any.
    fn next(self, now: Millis, active: Option<ErrorCode>) -> Self {
        match (self, active) {
            (Self::Code(round), _) if now < round.end() => self,
            (Self::Code(round), _) => Self::after_round(round.end(), now, active),
            (Self::NoCode, Some(code)) => Self::Code(Round::after_other(now, code)),
            (Self::NoCode, None) => Self::NoCode,
        }
    }

    /// The pattern at `now` after a round that ended at `end`: the rounds of the `active` code from `end` on, or
    /// no code.
    fn after_round(end: Millis, now: Millis, active: Option<ErrorCode>) -> Self {
        match active {
            None => Self::NoCode,
            Some(code) => {
                let elapsed = now.since(end);
                let start = end.after(elapsed - elapsed % code.duration());
                Self::Code(Round::at(start, code))
            }
        }
    }

    fn level(self, now: Millis, activity: Activity) -> LedState {
        match self {
            Self::NoCode => activity.level(now),
            Self::Code(round) => round.level(now),
        }
    }
}

/// The LED's pattern over time, owned by `fw`'s LED task.
///
/// It keeps the current pattern: no code, or the round of an error code. Code 1 follows [`UsbState`]. At boot it
/// shows no code.
///
/// ```
/// use fw_core::clocks::Millis;
/// use fw_core::bridge::{Machines, Session};
/// use fw_core::led::{Activity, LedState, LedStatus, UsbState};
///
/// let mut led = LedStatus::default();
/// let usb = UsbState::unconfigured(Millis::new(0));
/// let idle = Activity { session: Session::Closed, machines: Machines::Stopped };
/// assert_eq!(led.level(Millis::new(100), usb, idle), LedState::On, "steady on for the first 5 s");
/// assert_eq!(led.level(Millis::new(5_000), usb, idle), LedState::Off, "the pause before code 1");
/// assert_eq!(led.level(Millis::new(6_500), usb, idle), LedState::On, "code 1's blink");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LedStatus {
    pattern: Pattern,
}

impl LedStatus {
    /// The LED at `now`, with the USB link `usb` and the bridge's `activity`.
    pub fn level(&mut self, now: Millis, usb: UsbState, activity: Activity) -> LedState {
        let active = usb.lacks_host(now).then_some(ErrorCode::NoUsbHost);
        self.pattern = self.pattern.next(now, active);
        self.pattern.level(now, activity)
    }
}

#[cfg(test)]
mod tests;
