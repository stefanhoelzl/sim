//! Generic product models that belong to no single chip (power-and-reset.md): a board
//! [`Supply`] (a `Power` output, switchable through its `enable` input), the v1 [`ResetController`] (a
//! system reset request holds the reset line asserted for a duration), a [`FixedClock`] source (a `Clock`
//! output at a fixed frequency, for example a crystal or a test clock).
//!
//! They are `#[model]` models on the peripheral API, wired with `.to` like any other. They have no registers: a
//! machine description holds them as parts, and a test adds them to a harness with `.join(d)`.
//!
//! The inputs and how each is sampled (no RM0456 text covers these board models, so each sampled input is the
//! model decision "asynchronous in hardware: root clock, `k = 1`" of `promises.md` "Inputs and streams"):
//!
//! | Model | Input | Sampling | Decision |
//! |---|---|---|---|
//! | `Supply` | `enable` (`Level`) | framework-sampled, root clock, `k = 1` | a board regulator's enable has no clock |
//! | `ResetController` | `request` (the core's `sysresetreq` stream) | framework-sampled, root clock, `k = 1` | RM0456 r7 §11.3.2 Fig. 37 p.484 draws the system reset path without a clock |
//! | `FixedClock` | none | - | - |
//!
//! No model here implements `Timeline`: [`ResetController`]'s `sys_rst` composes the framework's `Step`, `then_at`
//! and `Either`, whose contract the property tests of `sim-periph` check, so it needs no `check_timeline` of its
//! own (specs/architecture/timelines.md "Invariants not enforced by types").
#![forbid(unsafe_code)]

pub use fixed_clock::FixedClock;
pub use reset_controller::ResetController;
pub use supply::Supply;

/// A board supply: its `power` output is on or off. It starts at its `initial` parameter and follows its `enable`
/// input at each change (for example driven by a GPIO: high = on); unconnected, it keeps its state.
#[sim_regs_macro::model]
pub mod supply {
    use sim_periph::time::Change;
    use sim_periph::{Level, Power, Sampled, State};

    /// A board supply (module documentation).
    pub struct Supply {
        /// The power it starts with.
        initial: Power,
    }

    struct Model {
        #[default(self.initial.is_on())]
        on: State<bool>,
        /// Switches the supply: high = on.
        pub enable: Sampled<Level>,
    }

    impl Model {
        /// The supplied power.
        #[must_use]
        pub fn power(&self) -> Power {
            Power::from(*self.on)
        }

        #[on(enable)]
        fn enable(&mut self, change: &Change<Level>) {
            *self.on = change.to().is_high();
        }
    }

    #[cfg(test)]
    mod tests;
}

/// The v1 reset controller (power-and-reset.md "The core").
///
/// A system reset request (Arm `SYSRESETREQ`, an item of its `request` stream) asserts its `sys_rst` output for the
/// hold time; every model on the line goes into reset and leaves it at the release. A request while the line is
/// asserted restarts the hold time. It starts released.
#[sim_regs_macro::model]
pub mod reset_controller {
    use sim_periph::time::{Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{Reset, Sampled, SimDuration, Stream};

    /// The v1 reset controller (module documentation).
    pub struct ResetController {
        /// How long a request holds the reset line asserted.
        hold: SimDuration,
    }

    struct Model {
        /// The system reset requests.
        pub request: Sampled<Stream<()>>,
        /// The release of the reset line after the last request (in root time); `None` before the first request.
        release_at: Stamp,
    }

    impl Model {
        /// The reset line: asserted from a request until its release, released before the first request. A hold
        /// of zero releases it at the request's own instant, so the line doesn't change.
        #[must_use]
        pub fn sys_rst(&self) -> impl Timeline<Value = Reset> {
            match *self.release_at {
                Some(at) => Step::now(Reset::Asserted)
                    .then_at(at, Reset::Released)
                    .left(),
                None => Step::now(Reset::Released).right(),
            }
        }

        #[on(request)]
        fn request(&mut self) {
            self.release_at.record_after(*self.hold);
        }
    }

    #[cfg(test)]
    mod tests;
}

/// A clock source at a fixed frequency (a crystal oscillator, or the processor clock of a test machine): its
/// `clock` output runs from the start.
#[sim_regs_macro::model]
pub mod fixed_clock {
    use sim_periph::{Clock, Freq};

    /// Picoseconds per second: one second of the root clock.
    const PS_PER_S: u64 = 1_000_000_000_000;

    /// A clock source at a fixed frequency (module documentation).
    pub struct FixedClock {
        /// The frequency it runs at.
        freq: Freq,
    }

    struct Model {}

    impl Model {
        /// The clock: `freq` edges per second of the root clock, `num` edges for every `den · 10^12` root edges
        /// (two ratios fold into one exact fraction).
        #[continuous]
        pub fn clock(&self) -> Clock {
            Clock::root()
                .ratio(self.freq.num(), self.freq.den())
                .ratio(1, PS_PER_S)
        }
    }

    #[cfg(test)]
    mod tests;
}
