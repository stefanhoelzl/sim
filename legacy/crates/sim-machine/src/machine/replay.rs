//! The host-input log of a machine and its replay (`input_log.rs`).

use sim_periph::SimDuration;

use super::Machine;
use crate::error::Exit;
use crate::input_log::{InputLog, LoggedCall, ReplayError};

impl Machine {
    /// The calls of the host so far ([`InputLog`]).
    #[must_use]
    pub const fn input_log(&self) -> &InputLog {
        &self.sys.log
    }

    /// Replays `log` on this machine: the entries from this machine's log position on, each after running to the
    /// time of its call. The machine must be in the state the log was recorded from at that position (a machine
    /// just built for a log from position 0, a machine just restored from a snapshot for the suffix from the
    /// snapshot's position); then it does what the recorded machine did. The calls are logged again.
    ///
    /// # Errors
    /// [`ReplayError`].
    pub fn replay(&mut self, log: &InputLog) -> Result<(), ReplayError> {
        let position = self.sys.log.position();
        if position < log.first() {
            return Err(ReplayError::Gap {
                first: log.first(),
                position,
            });
        }
        let positions = (log.first()..).zip(log.entries());
        for (_, entry) in positions.skip_while(|&(at, _)| at < position) {
            self.run_to(entry)?;
            entry.replay(self)?;
        }
        Ok(())
    }

    /// Runs to the time of `entry` as the recorded machine did: a run of no time if it ran since its previous
    /// call, and, if its last run stopped there ([`LoggedCall::after`]), on to that stop: that run asks for more than
    /// the time of the call (a stop takes steps beyond it).
    fn run_to(&mut self, entry: &LoggedCall) -> Result<(), ReplayError> {
        let called = entry.called;
        let stop = entry.after.filter(|&exit| exit != Exit::TimeReached);
        let now = self.now();
        let wait = called
            .checked_since(now)
            .ok_or(ReplayError::Late { now, called })?;
        let mut last = Exit::TimeReached;
        for beyond in [false, true] {
            let needed = if beyond {
                stop.is_some_and(|stop| last != stop)
            } else {
                entry.after.is_some() || wait.as_ps() > 0
            };
            if !needed {
                continue;
            }
            let wait = if beyond {
                SimDuration::from_ps(1)
            } else {
                wait
            };
            last = self.run_for(wait)?;
            if last != Exit::TimeReached && self.now() < called {
                return Err(self.stopped(last, called));
            }
        }
        match stop {
            Some(stop) if last != stop || self.now() != called => Err(self.stopped(last, called)),
            _ => Ok(()),
        }
    }

    /// A run ended with `exit` where the recorded one was at `called`.
    fn stopped(&self, exit: Exit, called: sim_periph::Instant) -> ReplayError {
        ReplayError::Stopped {
            exit,
            at: self.now(),
            called,
        }
    }
}
