//! The link: a bench protocol between a chip and an external model, by a peripheral or by writes of GPIO's registers.
//!
//! It is for the tests of external connections (specs/architecture/pads.md); it is no real protocol. Its models are
//! the peripheral, [`Sender`], and the external model, [`Responder`]; both read their lines with the one decoder,
//! [`Reader`]. The external model can't tell the peripheral's frame from one that firmware makes by toggling pins.
//!
//! ```text
//!  select  ___/------------------------ ..   the chip's, a GPIO: high for a frame of any number of words
//!  clock   ______/--\__/--\__/--\__/--\ ..   the chip's: idles low; a word is 8 periods
//!  data    ______X  0  X  1  X  2  X  3 ..   the chip's: bit i, the lowest first, starts at rise i
//!  answer  ___X     0  X  1  X  2  X  3 ..   the external model's: bit 0 from select's rise on, then as data
//!                   ^     ^     ^     ^      each side samples just before the fall
//! ```
//!
//! The external model answers the first word of a frame with 0xA5, and each further one with the complement of the word
//! it received before. While select is low it releases the answer line, which the board pulls down, so that the line's
//! level then depends on nothing before it. An edge counts where select is high just before it, so that the order of
//! two lines' changes at one instant changes no word. Select holds a level between its changes, as a GPIO does.

use core::iter::successors;
use core::num::{NonZeroU32, NonZeroU64};

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, Width};
use sim::signal::{
    Digital, Input, Level, MicroVolts, Outputs, Pad, PadInput, PadOutput, Pull, Rises, Word,
};
use sim::time::{Clock, CycleAt, CycleCount, Instant, SimDuration};

use crate::cpu_only::CLOCK;

/// A write sends its lowest byte, and does nothing while busy; a read gives the last byte received.
pub const DATA: u32 = 0x0;
/// 1 while a byte is on its way, else 0; a write does nothing.
pub const STATUS: u32 = 0x4;
/// A write takes the clock low, holds the data line at its level, and ends the byte: `DATA` keeps the one before it.
pub const STOP: u32 = 0x8;

/// The bits of a word.
const BITS: u8 = 8;

/// The external model's answer to the first word of a frame.
const OPENING: u8 = 0xA5;

/// The words that the external model keeps.
const KEPT: usize = 8;

/// The cycles of the chip's 160 MHz in half a bit of the peripheral: 1 MHz.
const HALF_BIT: NonZeroU64 = NonZeroU64::MIN.saturating_add(79);

/// One tick of the peripheral's half bits, and two.
const ONE: NonZeroU32 = NonZeroU32::MIN;
const TWO: NonZeroU32 = ONE.saturating_add(1);

/// Bit `k` of `word`.
fn bit(word: u8, k: u8) -> Level {
    Level::from(word >> k & 1 == 1)
}

/// The level `now`, then the lowest `count` bits of `word` from tick 0 of `ticks` on, `per_bit` ticks each; the last
/// one holds.
fn shifted(ticks: Clock, per_bit: NonZeroU32, (word, count): (u8, u8), now: Level) -> Digital {
    Word::new(word.into(), count).map_or(Digital::hold(now), |bits| {
        Digital::bits(ticks, per_bit, bits, now, bit(word, count - 1))
    })
}

/// The edges that `clock` has itself after `t`.
fn edges(clock: Digital, t: Instant) -> impl Iterator<Item = (Instant, Level)> {
    successors(clock.next_edge(t), move |edge| clock.next_edge(edge.0))
}

/// The decoder: the words of a data line on the falls of a clock, the lowest bit first.
///
/// Each end of the link owns one and tells it of every change of the clock. It keeps the clock's signal, since an
/// input keeps no signal from before its last change; it asks for the data line's levels as it needs them. Its owner
/// stops at each word's end, which [`Reader::completes`] tells ahead, so a call completes one word at most.
///
/// ```
/// use sim::signal::{Digital, Level};
/// use sim::time::Instant;
/// use sim_model_bench::link::Reader;
///
/// // A clock that its owner toggles, on a data line that is high for the first four falls.
/// let ps = Instant::from_ps;
/// let data = |t| if t <= ps(40) { Level::High } else { Level::Low };
/// let mut reader = Reader::new();
/// let mut word = None;
/// for fall in (10..=80).step_by(10) {
///     assert_eq!(word, None);
///     reader.on_clock(Digital::HIGH, ps(fall - 5), data);
///     word = reader.on_clock(Digital::LOW, ps(fall), data);
/// }
/// assert_eq!(word, Some(0x0F));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reader {
    clock: Digital,
    /// The instant up to which the clock's own falls are taken.
    since: Instant,
    /// The start of the word: a fall that a change at it makes doesn't count.
    start: Instant,
    /// The bits of the word so far, the last one the highest.
    bits: u8,
    /// How many.
    taken: u8,
}

impl Reader {
    /// The decoder of a clock that is low, with no bit taken.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            clock: Digital::LOW,
            since: Instant::from_ps(0),
            start: Instant::from_ps(0),
            bits: 0,
            taken: 0,
        }
    }

    /// A word starts after `t`: no fall at or before `t` counts, nor one that a change at `t` makes.
    pub const fn restart(&mut self, t: Instant) {
        self.since = t;
        self.start = t;
        self.taken = 0;
    }

    /// The bits of the word so far.
    #[must_use]
    pub const fn taken(&self) -> u8 {
        self.taken
    }

    /// Takes the clock's falls up to `t`, each with the level that `data` gives just before it; the word that one
    /// completes.
    pub fn advance(&mut self, t: Instant, data: impl Fn(Instant) -> Level) -> Option<u8> {
        let mut word = None;
        for (at, level) in edges(self.clock, self.since).take_while(|edge| edge.0 <= t) {
            if level == Level::Low {
                word = word.or(self.take(data(at)));
            }
        }
        self.since = t;
        word
    }

    /// The same up to a change of the clock to `clock` at `t`, then the fall that the change itself makes.
    pub fn on_clock(
        &mut self,
        clock: Digital,
        t: Instant,
        data: impl Fn(Instant) -> Level,
    ) -> Option<u8> {
        let word = self.advance(t, &data);
        let falls = self.clock.level_from(t) == Level::High && clock.level_from(t) == Level::Low;
        self.clock = clock;
        if falls && t > self.start {
            word.or(self.take(data(t)))
        } else {
            word
        }
    }

    /// The instant of the word's last fall, where the clock tells it: a clock that its owner toggles doesn't.
    #[must_use]
    pub fn completes(&self) -> Option<Instant> {
        let left = BITS - 1 - self.taken;
        let fall = match self.last_rise(left) {
            Some(rise) => self.clock.next_edge(rise),
            None => edges(self.clock, self.since)
                .filter(|edge| edge.1 == Level::Low)
                .nth(left.into()),
        };
        fall.map(|edge| edge.0)
    }

    /// The rise before the fall that `left` falls precede, by its number on the clock's rises, without a step per edge.
    /// Past the clock's last period it is an instant that no edge follows. `None` where the walk tells the fall: no
    /// clock has the rises, the fall comes before the rise after the next one, or the rises lie so close that a rise
    /// and a fall may share an instant, an edge that `next_edge` leaves out.
    // #[gamma::skip(fn_value.none, parameter.default_shadow, reason = "a shortcut left out: the walk gives the same fall")]
    fn last_rise(&self, left: u8) -> Option<Instant> {
        let Rises::Clock { clock, .. } = self.clock.rises() else {
            return None;
        };
        let first = clock.first_at_or_after(self.since + SimDuration::from_ps(1));
        // From a high, the next fall comes before the next rise.
        let high = self.clock.level_from(self.since) == Level::High;
        let steps = u64::from(left).checked_sub(high.into())?;
        let rises = clock
            .edge(first)
            .zip(clock.edge(first + CycleCount::new(steps)));
        // An instant is rounded up by less than 1 ps, so a longer span than 2 ps per period is no shorter period's.
        // #[gamma::skip(literal.int_increment, reason = "a shortcut left out: the walk gives the same fall")]
        let apart = rises.filter(|&(next, last)| (last - next).as_ps() > 2 * steps);
        apart.map(|rises| rises.1)
    }

    /// Takes a bit; the word that it completes.
    fn take(&mut self, level: Level) -> Option<u8> {
        self.bits = self.bits >> 1 | u8::from(level == Level::High) << 7;
        self.taken = (self.taken + 1) % BITS;
        (self.taken == 0).then_some(self.bits)
    }
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

/// The peripheral, with the registers [`DATA`], [`STATUS`], and [`STOP`]: it sends a byte at 1 MHz and receives one on
/// the same clock.
///
/// A byte written at `t` has its first rise half a bit after `t`, and its last fall 8 bits after `t`: from there on the
/// peripheral isn't busy, and [`DATA`] reads the byte received. It wakes once per byte, at that fall. Select is no line
/// of its own: firmware drives it as a GPIO.
#[derive(Clone, Debug, PartialEq)]
pub struct Sender {
    /// The clock line, and the data line.
    outs: Outputs<Digital, 2>,
    answer: Input<Digital>,
    /// The decoder of the answer line; its clock is the clock line's signal.
    reader: Reader,
}

impl Sender {
    /// The peripheral at reset, both lines low.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            outs: Outputs::new([Digital::LOW; 2]),
            answer: Input::new(Digital::LOW),
            reader: Reader::new(),
        }
    }

    /// Its outputs, for the chip's producer: the clock line, and the data line.
    #[inline]
    pub const fn outputs(&mut self) -> &mut Outputs<Digital, 2> {
        &mut self.outs
    }

    /// The input of the answer line, for its consumer, whose reaction is [`Sender::on_answer`].
    #[inline]
    pub const fn answer(&mut self) -> &mut Input<Digital> {
        &mut self.answer
    }

    /// The reaction to a change of the answer line at `at`: the falls up to it take the line's levels before it.
    pub fn on_answer(&mut self, at: Instant) {
        self.reader.advance(at, |t| self.answer.sample(t));
    }

    /// The wake-up at the byte's last fall, `at`: the registers show the byte received.
    pub fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        if let Some(byte) = self.reader.advance(at, |t| self.answer.sample(t)) {
            let _ = view.store(DATA, Width::W32, byte.into());
            // #[gamma::skip(expr.decrement, reason = "the word one byte lower: that byte is the top one of DATA, which the store before it made 0")]
            let _ = view.store(STATUS, Width::W32, 0);
        }
    }

    /// Sends `byte` from `at` on.
    fn send(&mut self, view: &mut View<'_>, byte: u8, at: Instant) {
        // The ticks are the half bits, the first one half a bit after the write.
        let ticks = Clock::new(CLOCK, at).divided(HALF_BIT, CycleAt::new(HALF_BIT.get()));
        let clock = Digital::periodic(ticks, ONE, ONE, NonZeroU32::new(BITS.into()), Level::Low);
        let data = shifted(ticks, TWO, (byte, BITS), self.held(at));
        self.lines(clock, data, at);
        let _ = view.store(STATUS, Width::W32, 1);
        view.wake_at(self.reader.completes());
    }

    /// The level of the data line from `at` on.
    fn held(&self, at: Instant) -> Level {
        self.outs.values()[1].level_from(at)
    }

    /// Sets both lines at `at`, where a byte starts anew: the restart drops the bits taken, the change's own fall too.
    fn lines(&mut self, clock: Digital, data: Digital, at: Instant) {
        self.outs.set(0, clock);
        self.outs.set(1, data);
        self.reader.on_clock(clock, at, |t| self.answer.sample(t));
        self.reader.restart(at);
    }
}

impl Default for Sender {
    fn default() -> Self {
        Self::new()
    }
}

/// The registers hold plain bytes, which the peripheral stores and a load reads.
impl MemoryView for Sender {
    const SIZE: u32 = STOP + 4;
    const BACKED: u32 = Self::SIZE;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: Self::SIZE,
        read: false,
        write: true,
    }];

    /// Its bytes, as a read outside every callback range: the range runs no read callback.
    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.load(access.offset(), access.width())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if access.width() != Width::W32 {
            return Err(BusFault::new());
        }
        let at = Instant::from(access.instant());
        match access.offset() {
            DATA if view.load(STATUS, Width::W32) == Ok(0) => {
                self.send(view, value.to_le_bytes()[0], at);
            }
            STOP => {
                self.lines(Digital::LOW, self.held(at).into(), at);
                let _ = view.store(STATUS, Width::W32, 0);
                view.wake_at(None);
            }
            _ => {}
        }
        Ok(())
    }
}

/// The external model: three pads that read select, the clock, and the data line, one that answers, and the last 8
/// words, each with its last fall's instant.
///
/// It wakes at each word's last fall, where the clock tells it ahead: once per word on a clock of regular periods. On one
/// of irregular rises, such as the bits of a word, it wakes at each rise too, to set the answer's next bit. On a clock
/// that firmware toggles it never wakes, since each edge is a change. While select is low it doesn't wake, and walks no
/// edges of the clock.
#[derive(Clone, Debug, PartialEq)]
pub struct Responder {
    select: Pad,
    clock: Pad,
    data: Pad,
    answer: Pad,
    outs: Outputs<PadOutput, 1>,
    reader: Reader,
    /// The word it answers with.
    word: u8,
    /// What it drives while select is high.
    shown: Digital,
    /// The words heard: word `n` at `n % KEPT`, and how many.
    heard: [(u8, Instant); KEPT],
    count: usize,
}

impl Responder {
    /// The model with its four pads on `supply` and `threshold`, and no word heard.
    #[must_use]
    pub const fn new(supply: MicroVolts, threshold: MicroVolts) -> Self {
        let pad = Pad::new(supply, threshold);
        Self {
            select: pad,
            clock: pad,
            data: pad,
            answer: pad,
            outs: Outputs::new([pad.release(Pull::None)]),
            reader: Reader::new(),
            word: OPENING,
            shown: Digital::LOW,
            heard: [(0, Instant::from_ps(0)); KEPT],
            count: 0,
        }
    }

    /// Its output, for the board's producer: what its pad does to the answer line.
    #[inline]
    pub const fn outputs(&mut self) -> &mut Outputs<PadOutput, 1> {
        &mut self.outs
    }

    /// The input of select's pad, for its consumer, whose reaction is [`Responder::on_select`].
    #[inline]
    pub const fn select(&mut self) -> &mut Input<PadInput> {
        self.select.input()
    }

    /// The input of the clock's pad, for its consumer, whose reaction is [`Responder::on_clock`].
    #[inline]
    pub const fn clock(&mut self) -> &mut Input<PadInput> {
        self.clock.input()
    }

    /// The input of the data line's pad, for its consumer, whose reaction is [`Responder::on_data`].
    #[inline]
    pub const fn data(&mut self) -> &mut Input<PadInput> {
        self.data.input()
    }

    /// The last 8 words heard, the oldest first, each with the instant of its last fall.
    pub fn words(&self) -> impl Iterator<Item = (u8, Instant)> {
        (self.count.saturating_sub(KEPT)..self.count).map(|n| self.heard[n % KEPT])
    }

    /// The reaction to a change of select at `at`.
    pub fn on_select(&mut self, view: &mut View<'_>, at: Instant) {
        self.on_data(at);
        self.go_on(view, at);
    }

    /// The reaction to a change of the clock at `at`.
    pub fn on_clock(&mut self, view: &mut View<'_>, at: Instant) {
        self.begin(at);
        let clock = self.clock.signal();
        let word = self.reader.on_clock(clock, at, |t| self.data.sample(t));
        self.hear(word, at);
        self.go_on(view, at);
    }

    /// The reaction to a change of the data line at `at`: the falls up to it take the line's levels before it.
    pub fn on_data(&mut self, at: Instant) {
        self.begin(at);
        let word = self.reader.advance(at, |t| self.data.sample(t));
        self.hear(word, at);
    }

    /// The wake-up at `at`, at a word's last fall or at a rise of an irregular clock.
    pub fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        self.on_select(view, at);
    }

    /// A frame starts after `at` where select is low just before it.
    fn begin(&mut self, at: Instant) {
        if self.select.sample(at) == Level::Low {
            self.reader.restart(at);
            self.word = OPENING;
        }
    }

    /// Keeps `word`, whose last fall is at `at`, and answers the next one with its complement.
    fn hear(&mut self, word: Option<u8>, at: Instant) {
        if let Some(word) = word {
            self.heard[self.count % KEPT] = (word, at);
            self.count += 1;
            self.word = !word;
        }
    }

    /// Sets the answer line and the wake-up as select and the clock are from `at` on.
    fn go_on(&mut self, view: &mut View<'_>, at: Instant) {
        if self.select.signal().level_from(at) == Level::Low {
            self.outs.set(0, self.answer.release(Pull::None));
            view.wake_at(None);
            return;
        }
        if self.select.sample(at) == Level::Low {
            self.shown = bit(OPENING, 0).into();
        }
        let clock = self.clock.signal();
        // The bit that the next fall takes shows from the clock's rise on; until then the level stays.
        let taken = self.reader.taken();
        let (now, next) = match clock.level_from(at) {
            Level::High => (bit(self.word, taken), taken + 1),
            Level::Low => (self.shown.level_from(at), taken),
        };
        self.shown = self.ahead(&clock, at, now, next);
        self.outs.set(0, self.answer.drive(self.shown));
        let rise = match clock.rises() {
            Rises::Irregular => edges(clock, at).find(|edge| edge.1 == Level::High),
            _ => None,
        };
        let rise = rise.map(|edge| edge.0);
        // #[gamma::skip(collection.reverse_array, reason = "the earliest of two in either order")]
        view.wake_at([self.reader.completes(), rise].into_iter().flatten().min());
    }

    /// The answer line's level `now` at `at`, then the word's bits from `next` on at the rises of `clock` after `at`,
    /// as far as a clock has them.
    fn ahead(&self, clock: &Digital, at: Instant, now: Level, next: u8) -> Digital {
        let Rises::Clock { clock, count } = clock.rises() else {
            return now.into();
        };
        let first = clock.first_at_or_after(at + SimDuration::from_ps(1));
        // #[gamma::skip(expr.decrement, reason = "either is past 8 bits")]
        let left = count.map_or(u64::MAX, |count| {
            u64::from(count.get()).saturating_sub(first.get())
        });
        // #[gamma::skip(expr.increment, reason = "the bits left of the word are 8 at most")]
        let left = u8::try_from(left).unwrap_or(BITS);
        let bits = left.min(BITS - next);
        // #[gamma::skip(literal.int_increment, reason = "past the word, the signal has no bit to take it from")]
        let word = self.word.checked_shr(next.into()).unwrap_or(0);
        shifted(clock.renumbered(first), ONE, (word, bits), now)
    }
}
