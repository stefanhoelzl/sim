//! `BenchCounter` (specs/architecture/bench-peripherals.md, "`BenchCounter`"; `counter.c`): a down-counter that
//! reloads, with a wrap flag, and a free-running up counter.
//!
//! Each reload is a pulse of its request line while a channel of `BenchDma` listens, which another line tells; without
//! a listener the reloads are no events.

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};
use sim::signal::{Digital, Edges, Input, Outputs};
use sim::time::{AccessInstant, Instant};

use super::{BENCH, BenchCycle, SLOT, WHOLE_SLOT, register};

const CTRL: u32 = 0x00;
const RELOAD: u32 = 0x04;
const VALUE: u32 = 0x08;
const STATUS: u32 = 0x0C;
const UP: u32 = 0x10;

/// The output: the request line, a pulse per reload while a channel listens.
pub(crate) const WRAP: usize = 0;

/// `CTRL`'s bit 0, `EN`.
const EN: u32 = 1;
/// `CTRL`'s bit 1, `IE`, stored without an effect: the counter has no interrupt line.
const IE: u32 = 1 << 1;

/// The counting: held while `EN` is clear, running from a restart while it is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Counting {
    /// `VALUE` held, and whether a reload happened that no `STATUS` read returned.
    Held { value: u32, wrap: bool },
    /// Restarted at the bench cycle `since`; the first `seen` reloads since then were returned by a `STATUS` read.
    Running { since: BenchCycle, seen: u64 },
}

/// `BenchCounter`'s registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BenchCounter {
    ie: u32,
    reload: u32,
    counting: Counting,
    /// The bench clock's edges from reset: the cycle of an access.
    edges: Edges,
    /// Its output, [`WRAP`].
    pub(crate) outs: Outputs<Digital, 1>,
    /// Whether a channel of `BenchDma` that is on has this counter as its request.
    pub(crate) listened: Input<Digital>,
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
            edges: Edges::new(Digital::clock(BENCH), Instant::from_ps(0)),
            outs: Outputs::new([Digital::LOW]),
            listened: Input::new(Digital::LOW),
        }
    }
}

/// The steps of the counting from `since` to `t`.
const fn steps(since: BenchCycle, t: BenchCycle) -> u64 {
    t.get() - since.get()
}

impl BenchCounter {
    /// The count that the callbacks ask at an access.
    pub(crate) const fn edges(&mut self) -> &mut Edges {
        &mut self.edges
    }

    /// The bench cycle of an access at `at`.
    fn cycle(&self, at: AccessInstant<'_>) -> BenchCycle {
        BenchCycle::new(self.edges.count(at))
    }

    /// The steps of one count from `RELOAD` down to 0.
    fn period(&self) -> u64 {
        u64::from(self.reload) + 1
    }

    /// `VALUE` at the cycle `t`: `RELOAD` - (n mod (`RELOAD` + 1)) after n steps since the restart.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "n mod (RELOAD + 1) is at most RELOAD, a u32"
    )]
    fn value(&self, t: BenchCycle) -> u32 {
        match self.counting {
            Counting::Held { value, .. } => value,
            Counting::Running { since, .. } => {
                self.reload - (steps(since, t) % self.period()) as u32
            }
        }
    }

    /// The reloads since the restart at `since` up to the cycle `t`: one at each step that is a multiple of
    /// `RELOAD` + 1 above 0.
    fn reloads(&self, since: BenchCycle, t: BenchCycle) -> u64 {
        steps(since, t) / self.period()
    }

    /// Sets the slot after `t`: the next reload while a channel listens, else none.
    fn plan(&self, view: &mut View<'_>, t: BenchCycle) {
        let next = match self.counting {
            Counting::Running { since, .. } if *self.listened.signal() == Digital::HIGH => {
                let reloads = self.reloads(since, t) + 1;
                since.after(reloads * self.period()).slot()
            }
            _ => None,
        };
        if view.wake() != next {
            view.wake_at(next);
        }
    }

    /// The reload at `at` that a channel listens for.
    pub(crate) fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        let t = BenchCycle::of(at);
        self.outs.set(WRAP, t.trigger());
        view.wake_at(t.after(self.period()).slot());
    }

    /// A channel listens from `at` on, or none does any more: a reload at `at` itself came before.
    pub(crate) fn on_listened(&self, view: &mut View<'_>, at: Instant) {
        self.plan(view, BenchCycle::of(at));
    }

    /// Whether a reload happened since the restart or the last `STATUS` read that returned `WRAP`, up to `t`.
    fn wrapped(&self, t: BenchCycle) -> bool {
        match self.counting {
            Counting::Held { wrap, .. } => wrap,
            Counting::Running { since, seen } => self.reloads(since, t) > seen,
        }
    }

    /// A restart at the cycle `t`: `VALUE` is `RELOAD` and `WRAP` clear.
    fn restart(&mut self, t: BenchCycle) {
        self.counting = match self.counting {
            Counting::Held { .. } => Counting::Held {
                value: self.reload,
                wrap: false,
            },
            Counting::Running { .. } => Counting::Running { since: t, seen: 0 },
        };
    }

    /// `STATUS` read at `t`: `WRAP`, which the read that returns it set clears.
    fn read_status(&mut self, t: BenchCycle) -> u32 {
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

    /// The register at `register` read at the cycle `t`; `UP` is `t` modulo 2^32; an offset that names none reads 0.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the low 32 bits are UP's value: the cycle modulo 2^32"
    )]
    fn read(&mut self, register: u32, t: BenchCycle) -> u32 {
        match register {
            CTRL => self.ie | u32::from(matches!(self.counting, Counting::Running { .. })),
            RELOAD => self.reload,
            VALUE => self.value(t),
            STATUS => self.read_status(t),
            UP => t.get() as u32,
            _ => 0,
        }
    }

    /// `value` written to `register` at the cycle `t`. A `RELOAD` write restarts; a `CTRL` write that sets `EN` while
    /// it was clear restarts, one that clears it holds `VALUE` and `WRAP`, and any other leaves the counting alone.
    fn write(&mut self, register: u32, value: u32, t: BenchCycle) {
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

/// `BenchCounter` as the bus sees it: one callback range over its slot, both ways, and no bytes.
impl MemoryView for BenchCounter {
    const SIZE: u32 = SLOT;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WHOLE_SLOT;

    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: called, it brings a frame into the word reads (membench-registers-timebase +28.6 %, ./x bench)"
    )]
    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let reg = register(&access)?;
        let t = self.cycle(access.instant());
        Ok(Self::read(self, reg, t))
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let reg = register(&access)?;
        let t = self.cycle(access.instant());
        Self::write(self, reg, value, t);
        self.plan(view, t);
        Ok(())
    }
}
