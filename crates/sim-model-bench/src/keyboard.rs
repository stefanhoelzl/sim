//! The keyboard: an external model that acts by itself, at the instants of a list of key changes.
//!
//! It is for the tests of external connections and for sigbench's K5 (specs/architecture/bench-peripherals.md); it is
//! no real part. Four rows cross six columns, with a key at each crossing. Firmware takes a row high, and a key that is
//! down passes the high on to its column. The board pulls each column down, so that it reads low otherwise.
//!
//! ```text
//!  row 0..3 ──► the keys that are down ──► column 0..5: a high, or released
//!                 ▲
//!  play ──► the list: its start at play's rise, every key up while play is low
//! ```
//!
//! The list gives each change as a time from play's rise. Firmware so starts it when it is ready, and what it reads
//! doesn't depend on the instant of the start. Play holds a level between its changes, as a GPIO does: an edge that its
//! signal has ahead starts nothing.
//!
//! The keyboard wakes at the list's next change. While a key is down, its row's next edge wakes it too, where the row's
//! signal tells one ahead, such as a clock's.

use sim::memory::View;
use sim::signal::{Input, Level, MicroVolts, Outputs, Pad, PadInput, PadOutput, Pull};
use sim::time::{Instant, SimDuration};

/// The rows, and the columns.
const ROWS: usize = 4;
const COLUMNS: usize = 6;

/// A key that goes down or up, `after` the start of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyChange {
    /// The time from play's rise.
    pub after: SimDuration,
    /// The key's row, 0 to 3; the keyboard panics at a change of another one.
    pub row: u8,
    /// The key's column, 0 to 5.
    pub column: u8,
    /// Whether it goes down, else up.
    pub down: bool,
}

/// The external model: 5 pads that read, the rows and play, and 6 that drive a high or release, the columns.
///
/// Each reaction and each wake-up works out the columns anew, from the rows, play, and the list as they are from the
/// instant on. So the order of two changes at one instant changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyboard {
    outs: Outputs<PadOutput, COLUMNS>,
    rows: [Pad; ROWS],
    play: Pad,
    keys: &'static [KeyChange],
    /// Play's last rise.
    start: Instant,
    /// The list's next change; past its end while play is low.
    next: usize,
    /// The keys that are down, by row, a bit a column.
    down: [u8; ROWS],
}

impl Keyboard {
    /// Every key up, and `keys` in the order of their times; the pads on `supply` and `threshold`.
    #[must_use]
    pub const fn new(
        supply: MicroVolts,
        threshold: MicroVolts,
        keys: &'static [KeyChange],
    ) -> Self {
        let pad = Pad::new(supply, threshold);
        Self {
            outs: Outputs::new([pad.release(Pull::None); COLUMNS]),
            rows: [pad; ROWS],
            play: pad,
            keys,
            start: Instant::from_ps(0),
            next: keys.len(),
            down: [0; ROWS],
        }
    }

    /// Its outputs, for the board's producer: what its pads do to the columns.
    #[inline]
    pub const fn outputs(&mut self) -> &mut Outputs<PadOutput, COLUMNS> {
        &mut self.outs
    }

    /// The input of the pad of row `row`, for its consumer, whose reaction is [`Keyboard::on_row`].
    ///
    /// # Panics
    ///
    /// For a `row` past 3.
    #[inline]
    pub const fn row(&mut self, row: usize) -> &mut Input<PadInput> {
        self.rows[row].input()
    }

    /// The input of play's pad, for its consumer, whose reaction is [`Keyboard::on_play`].
    #[inline]
    pub const fn play(&mut self) -> &mut Input<PadInput> {
        self.play.input()
    }

    /// The reaction to a change of a row at `at`.
    pub fn on_row(&mut self, view: &mut View<'_>, at: Instant) {
        self.go_on(view, at);
    }

    /// The reaction to a change of play at `at`: its rise starts the list, with every key up since play was low.
    pub fn on_play(&mut self, view: &mut View<'_>, at: Instant) {
        if self.play.edge() == Some(Level::High) {
            (self.start, self.next) = (at, 0);
        }
        self.go_on(view, at);
    }

    /// The wake-up at `at`, where the list changes a key, or a row with a key down has an edge.
    pub fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        self.go_on(view, at);
    }

    /// Sets the columns and the wake-up as the rows, play, and the list are from `at` on.
    fn go_on(&mut self, view: &mut View<'_>, at: Instant) {
        let change = self.follow(at);
        let (mut columns, mut edge) = (0, None);
        for (pad, &down) in self.rows.iter().zip(&self.down).filter(|row| *row.1 != 0) {
            let row = pad.signal();
            if row.level_from(at) == Level::High {
                columns |= down;
            }
            // #[gamma::skip(collection.reverse_array, reason = "the earliest of two in either order")]
            edge = [edge, row.next_edge(at).map(|edge| edge.0)]
                .into_iter()
                .flatten()
                .min();
        }
        for column in 0..COLUMNS {
            let output = if columns >> column & 1 == 1 {
                self.play.drive(Level::High.into())
            } else {
                self.play.release(Pull::None)
            };
            self.outs.set(column, output);
        }
        // #[gamma::skip(collection.reverse_array, reason = "the earliest of two in either order")]
        view.wake_at([change, edge].into_iter().flatten().min());
    }

    /// Takes the list's changes up to `at`, or lets go of every key where play is low from `at` on; the instant of the
    /// next change.
    fn follow(&mut self, at: Instant) -> Option<Instant> {
        if self.play.signal().level_from(at) == Level::Low {
            (self.next, self.down) = (self.keys.len(), [0; ROWS]);
        }
        while let Some(key) = self.keys.get(self.next) {
            let due = self.start + key.after;
            if due > at {
                return Some(due);
            }
            let row = &mut self.down[usize::from(key.row)];
            *row = *row & !(1 << key.column) | u8::from(key.down) << key.column;
            self.next += 1;
        }
        None
    }
}
