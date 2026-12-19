//! `BenchCounter` (specs/architecture/bench-board.md, "`BenchCounter` (+0x2000)"): a down-counter that reloads, with
//! a wrap flag, and a free-running up counter.

use super::AccessCount;

const CTRL: u32 = 0x00;
const RELOAD: u32 = 0x04;
const VALUE: u32 = 0x08;
const STATUS: u32 = 0x0C;
const UP: u32 = 0x10;

/// `CTRL`'s bit 0, `EN`.
const EN: u32 = 1;
/// `CTRL`'s bit 1, `IE`, stored without an effect: the counter has no interrupt line.
const IE: u32 = 1 << 1;

/// The counting: held while `EN` is clear, running from a restart while it is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Counting {
    /// `VALUE` held, and whether a reload happened that no `STATUS` read returned.
    Held { value: u32, wrap: bool },
    /// Restarted at the count `since`; the first `seen` reloads since then were returned by a `STATUS` read.
    Running { since: AccessCount, seen: u64 },
}

/// `BenchCounter`'s registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BenchCounter {
    ie: u32,
    reload: u32,
    counting: Counting,
}

impl Default for BenchCounter {
    fn default() -> Self {
        Self {
            ie: 0,
            reload: 0,
            counting: Counting::Held {
                value: 0,
                wrap: false,
            },
        }
    }
}

impl BenchCounter {
    /// The steps of one count from `RELOAD` down to 0.
    fn period(&self) -> u64 {
        u64::from(self.reload) + 1
    }

    /// `VALUE` at the count `t`: `RELOAD` - (n mod (`RELOAD` + 1)) after n steps since the restart.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "n mod (RELOAD + 1) is at most RELOAD, a u32"
    )]
    fn value(&self, t: AccessCount) -> u32 {
        match self.counting {
            Counting::Held { value, .. } => value,
            Counting::Running { since, .. } => {
                self.reload - (t.since(since) % self.period()) as u32
            }
        }
    }

    /// The reloads since the restart at `since` up to the count `t`: one at each step that is a multiple of
    /// `RELOAD` + 1 above 0.
    fn reloads(&self, since: AccessCount, t: AccessCount) -> u64 {
        t.since(since) / self.period()
    }

    /// Whether a reload happened since the restart or the last `STATUS` read that returned `WRAP`, up to `t`.
    fn wrapped(&self, t: AccessCount) -> bool {
        match self.counting {
            Counting::Held { wrap, .. } => wrap,
            Counting::Running { since, seen } => self.reloads(since, t) > seen,
        }
    }

    /// A restart at the count `t`: `VALUE` is `RELOAD` and `WRAP` clear.
    fn restart(&mut self, t: AccessCount) {
        self.counting = match self.counting {
            Counting::Held { .. } => Counting::Held {
                value: self.reload,
                wrap: false,
            },
            Counting::Running { .. } => Counting::Running { since: t, seen: 0 },
        };
    }

    /// `STATUS` read at `t`: `WRAP`, which the read that returns it set clears.
    fn read_status(&mut self, t: AccessCount) -> u32 {
        if !self.wrapped(t) {
            return 0;
        }
        self.counting = match self.counting {
            Counting::Held { value, .. } => Counting::Held { value, wrap: false },
            Counting::Running { since, .. } => Counting::Running {
                since,
                seen: self.reloads(since, t),
            },
        };
        1
    }

    /// The register at `register` read at the count `t`; an offset that names none reads 0.
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: with BlockView::read's, built into the word reads, whose three pushes go on every path (callgrind, membench-registers-timebase -15.23 host instructions per access; called, the pushes stay)"
    )]
    pub(super) fn read(&mut self, register: u32, t: AccessCount) -> u32 {
        match register {
            CTRL => self.ie | u32::from(matches!(self.counting, Counting::Running { .. })),
            RELOAD => self.reload,
            VALUE => self.value(t),
            STATUS => self.read_status(t),
            UP => t.low_word(),
            _ => 0,
        }
    }

    /// `value` written to `register` at the count `t`. A `RELOAD` write restarts; a `CTRL` write that sets `EN` while
    /// it was clear restarts, one that clears it holds `VALUE` and `WRAP`, and any other leaves the counting alone.
    pub(super) fn write(&mut self, register: u32, value: u32, t: AccessCount) {
        match register {
            CTRL => {
                self.ie = value & IE;
                match (self.counting, value & EN != 0) {
                    (Counting::Running { .. }, false) => {
                        self.counting = Counting::Held {
                            value: self.value(t),
                            wrap: self.wrapped(t),
                        };
                    }
                    (Counting::Held { .. }, true) => {
                        self.counting = Counting::Running { since: t, seen: 0 };
                    }
                    _ => {}
                }
            }
            RELOAD => {
                self.reload = value;
                self.restart(t);
            }
            _ => {}
        }
    }
}
