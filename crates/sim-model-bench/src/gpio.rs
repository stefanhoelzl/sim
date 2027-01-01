//! The bench GPIO model: two ports of 16 pins with a mode, a pull, and a mux per pin, each pin a [`Pad`] on its net.
//!
//! It is for the tests and the measurements of pads and nets (specs/architecture/pads.md), and port A carries the lines
//! of the bench machine's UARTs; its registers are no real chip's.
//!
//! ```text
//!  registers of port A and B ──► outputs: a pad per pin ──► nets
//!  signals that leave the chip ──►  │                         │
//!                                 ▼ (a pin with no net)     ▼
//!  signals that enter the chip ◄── the pins' pads ◄──────────┘
//!  IDR ◄── levels, and the pins whose level they may not have
//! ```
//!
//! No register holds bytes: a callback reads each one from the model's state. A change of a pin only marks it for
//! `IDR`; a read at `t` samples the marked pins alone, and unmarks those that keep their level. So a clock that nobody
//! reads costs nothing.
//!
//! Function `f` of pin `p`, counted over both ports, is the chip's signal `(p + f) % 4`: 0 and 1 leave the chip, 2 and
//! 3 enter it as signals 0 and 1.

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, Width};
use sim::signal::{Digital, Input, Level, MicroVolts, Pad, PadInput, PadOutput, PinOutputs, Pull};
use sim::time::Instant;

/// The mode of each pin, two bits a pin: 0 input, 1 output, 2 its alternate function; 3 as 0.
pub const MODE: u32 = 0x00;
/// The pull of each pin that doesn't drive, two bits a pin: 0 none, 1 up, 2 down; 3 as 0.
pub const PULL: u32 = 0x04;
/// The alternate function of each pin, two bits a pin.
pub const MUX: u32 = 0x08;
/// The output data, a bit a pin in the lower half; the upper half reads 0.
pub const ODR: u32 = 0x0C;
/// A write sets the pins of its lower half, and clears those of its upper half, which wins; it reads 0.
pub const SETCLR: u32 = 0x10;
/// The input data, a bit a pin in the lower half; a write does nothing.
pub const IDR: u32 = 0x14;

/// The pins of both ports.
pub const PINS: usize = 32;
/// The chip's signals that leave it by a pin.
pub const LEAVING: usize = 2;
/// The chip's signals that enter it by a pin.
pub const ENTERING: usize = 2;

/// The signals of the mux: those that leave the chip, then those that enter it.
const SIGNALS: usize = LEAVING + ENTERING;

/// The state of a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PortState {
    mode: u32,
    pull: u32,
    mux: u32,
    odr: u32,
    /// The pins in output mode, a bit a pin.
    driven: u32,
    /// The levels of the pins that `open` lacks.
    levels: u32,
    /// The pins whose level `levels` may not have.
    open: u32,
}

impl PortState {
    /// The register of two bits a pin at `offset`.
    const fn register(&mut self, offset: u32) -> &mut u32 {
        match offset {
            MODE => &mut self.mode,
            PULL => &mut self.pull,
            _ => &mut self.mux,
        }
    }

    /// The value of the register at `offset`, a word's, but for `IDR`. Never inlined: with this match inside, the port's
    /// read is too large to inline into the bus's, and firmware polls `IDR`, which doesn't come here.
    #[inline(never)]
    const fn value(&self, offset: u32) -> u32 {
        match offset {
            MODE => self.mode,
            PULL => self.pull,
            MUX => self.mux,
            ODR => self.odr,
            _ => 0,
        }
    }
}

/// The GPIO model: the state of both ports. Each of a chip's two targets is a [`Port`] of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gpio {
    /// The signals that enter the chip, and what each pin does to its net.
    outs: PinOutputs<ENTERING, PINS>,
    /// The signals that leave the chip.
    signals: [Input<Digital>; LEAVING],
    pads: [Pad; PINS],
    ports: [PortState; 2],
    /// Per signal of the mux, the pins whose alternate function it is.
    routes: [u32; SIGNALS],
}

impl Gpio {
    /// The model at reset: every pin an input with no pull, on a pad of `supply` and `threshold`.
    #[must_use]
    pub fn new(supply: MicroVolts, threshold: MicroVolts) -> Self {
        let mut pad = Pad::new(supply, threshold);
        let released = pad.release(Pull::None);
        // A pin with no net reads what it does itself, from reset on.
        // #[gamma::skip(stmt.delete_call, literal.int_increment, reason = "a pad released with no pull is low at every instant, as a new pad is")]
        pad.reads_own(&released, Instant::from_ps(0));
        let port = PortState {
            mode: 0,
            pull: 0,
            mux: 0,
            odr: 0,
            driven: 0,
            // #[gamma::skip(literal.int_increment, reason = "every pin is marked, so its level is sampled before it is read")]
            levels: 0,
            // #[gamma::skip(literal.int_decrement, literal.int_to_one, literal.int_to_zero, reason = "a pin that no change marked yet reads low, as the levels say")]
            open: 0xFFFF,
        };
        Self {
            outs: PinOutputs::new([Digital::LOW; ENTERING], [released; PINS]),
            signals: [Input::new(Digital::LOW); LEAVING],
            pads: [pad; PINS],
            ports: [port; 2],
            routes: [0; SIGNALS],
        }
    }

    /// Its outputs, for the chip's producer: the signals that enter the chip, and a pad per pin, port A's first.
    #[inline]
    pub const fn outputs(&mut self) -> &mut PinOutputs<ENTERING, PINS> {
        &mut self.outs
    }

    /// The input of pin `pin` of both ports from its net, for the pin's consumer, whose reaction is [`Gpio::on_pin`].
    ///
    /// # Panics
    ///
    /// For a `pin` at or past [`PINS`].
    #[inline]
    pub const fn pin(&mut self, pin: usize) -> &mut Input<PadInput> {
        self.pads[pin].input()
    }

    /// The input of the signal `signal` that leaves the chip, for its consumer, whose reaction is [`Gpio::on_signal`].
    ///
    /// # Panics
    ///
    /// For a `signal` at or past [`LEAVING`].
    #[inline]
    pub const fn signal(&mut self, signal: usize) -> &mut Input<Digital> {
        &mut self.signals[signal]
    }

    /// The reaction to a change of what pin `pin` reads: `IDR` samples it at the next read, and a signal that enters
    /// the chip by it follows.
    ///
    /// # Panics
    ///
    /// For a `pin` at or past [`PINS`].
    #[inline]
    pub fn on_pin(&mut self, pin: usize) {
        self.ports[pin / 16].open |= 1 << (pin % 16);
        for signal in LEAVING..SIGNALS {
            // #[gamma::skip(cond.always_true, reason = "a signal that the pin doesn't route takes the value that it has")]
            if self.routes[signal] >> pin & 1 == 1 {
                self.enter(signal);
            }
        }
    }

    /// The reaction to a change of the signal `signal` that leaves the chip, at `at`: each of its pins drives it.
    ///
    /// # Panics
    ///
    /// For a `signal` at or past [`LEAVING`].
    pub fn on_signal(&mut self, signal: usize, at: Instant) {
        let value = *self.signals[signal].signal();
        for pin in bits(self.routes[signal]) {
            let output = self.pads[pin].drive(value);
            self.set(pin, output, at);
        }
    }

    /// Gives the signal `signal`, one that enters the chip, what its pin reads: the lowest one that the mux connects;
    /// low with none.
    fn enter(&mut self, signal: usize) {
        let pin = self.routes[signal].trailing_zeros() as usize;
        let value = self.pads.get(pin).map_or(Digital::LOW, Pad::signal);
        self.outs.set_signal(signal - LEAVING, value);
    }

    /// Sets what pin `pin` does to its net to `output` at `at`; a pin with no net reads it itself.
    #[inline]
    fn set(&mut self, pin: usize, output: PadOutput, at: Instant) {
        self.outs.set_pad(pin, output);
        if self.pads[pin].reads_own(&output, at) {
            self.on_pin(pin);
        }
    }

    /// The signal of the mux of pin `pin`'s alternate function; `None` in another mode.
    const fn function(&self, pin: usize) -> Option<usize> {
        let port = &self.ports[pin / 16];
        match field(port.mode, pin % 16) {
            2 => Some((pin + field(port.mux, pin % 16) as usize) % SIGNALS),
            _ => None,
        }
    }

    /// What pin `pin` does to its net, by its registers.
    fn output(&self, pin: usize) -> PadOutput {
        let (port, k, pad) = (&self.ports[pin / 16], pin % 16, &self.pads[pin]);
        if port.driven >> k & 1 == 1 {
            return pad.drive(level(port.odr, k));
        }
        let leaving = self.function(pin).and_then(|f| self.signals.get(f));
        leaving.map_or_else(
            || {
                pad.release(match field(port.pull, k) {
                    1 => Pull::Up,
                    2 => Pull::Down,
                    _ => Pull::None,
                })
            },
            |signal| pad.drive(*signal.signal()),
        )
    }

    /// A write of `value` into the register `offset` of port `port`, one of two bits a pin, at `at`: each pin whose
    /// bits change takes its new function and output.
    fn configure(&mut self, port: usize, offset: u32, value: u32, at: Instant) {
        let changed = *self.ports[port].register(offset) ^ value;
        // #[gamma::skip(bitwise.and_to_or, reason = "a pin whose bits stay takes the function and the output that it has")]
        let pins = bits((changed | changed >> 1) & 0x5555_5555).map(|bit| 16 * port + bit / 2);
        // The pins leave their routes by the old bits, and take their new ones by the new bits.
        for pin in pins.clone() {
            self.route(pin, false);
        }
        *self.ports[port].register(offset) = value;
        for pin in pins {
            self.route(pin, true);
            let state = &mut self.ports[port];
            let (k, mode) = (pin % 16, state.mode);
            state.driven = state.driven & !(1 << k) | u32::from(field(mode, k) == 1) << k;
            let output = self.output(pin);
            self.set(pin, output, at);
        }
        for signal in LEAVING..SIGNALS {
            self.enter(signal);
        }
    }

    /// Connects pin `pin` to the signal of its alternate function, if it has one, or takes it off.
    const fn route(&mut self, pin: usize, on: bool) {
        if let Some(signal) = self.function(pin) {
            let route = &mut self.routes[signal];
            *route = *route & !(1 << pin) | (on as u32) << pin;
        }
    }

    /// Takes `odr` as the output data of port `port` at `at`: only the pins that change.
    #[inline]
    fn put(&mut self, port: usize, odr: u32, at: Instant) {
        let state = &mut self.ports[port];
        let changed = (state.odr ^ odr) & state.driven;
        state.odr = odr;
        for k in bits(changed) {
            let pin = 16 * port + k;
            let output = self.pads[pin].drive(level(odr, k));
            self.set(pin, output, at);
        }
    }

    /// The input data of port `port` at `t`.
    #[inline]
    fn levels(&mut self, port: usize, t: impl Into<Instant>) -> u32 {
        // #[gamma::skip(cond.always_true, reason = "a shortcut: with no pin marked, nothing is sampled")]
        if self.ports[port].open != 0 {
            self.sample(port, t.into());
        }
        self.ports[port].levels
    }

    /// Samples at `t` the pins of port `port` whose level it may not have, and unmarks those that keep it.
    #[inline(never)]
    fn sample(&mut self, port: usize, t: Instant) {
        let state = &mut self.ports[port];
        for k in bits(state.open) {
            let pad = &self.pads[16 * port + k];
            let high = u32::from(pad.sample(t) == Level::High);
            state.levels = state.levels & !(1 << k) | high << k;
            // #[gamma::skip(stmt.delete_assign, shift.shl_to_shr, reason = "a pin that stays marked is sampled again, to its level")]
            state.open &= !(u32::from(pad.holds(t)) << k);
        }
    }
}

/// The two bits of pin `k` in `register`.
const fn field(register: u32, k: usize) -> u32 {
    register >> (2 * k) & 3
}

/// The level of bit `k` of `odr`.
fn level(odr: u32, k: usize) -> Digital {
    Level::from(odr >> k & 1 == 1).into()
}

/// The indices of the bits set in `word`, the lowest first.
#[inline]
fn bits(mut word: u32) -> impl Iterator<Item = usize> + Clone {
    core::iter::from_fn(move || {
        let bit = word.trailing_zeros();
        // Only 32, of no bit, has no lowest bit to clear.
        word &= word.wrapping_sub(1);
        (bit < 32).then_some(bit as usize)
    })
}

/// Port `P` of the model as a target of the chip, A 0 and B 1: one callback range over its registers, both ways, and no
/// bytes. A read takes any width, a write a word.
#[derive(Debug)]
pub struct Port<'a, const P: usize>(pub &'a mut Gpio);

impl<const P: usize> MemoryView for Port<'_, P> {
    const SIZE: u32 = IDR + 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: Self::SIZE,
        read: true,
        write: true,
    }];

    #[inline]
    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let (offset, lane) = (access.offset() & !3, access.offset() & 3);
        let word = if offset == IDR {
            self.0.levels(P, access.instant())
        } else {
            self.0.ports[P].value(offset)
        };
        Ok(word >> (8 * lane) & (u32::MAX >> (32 - 8 * access.width().bytes())))
    }

    #[inline]
    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if access.width() != Width::W32 {
            return Err(BusFault::new());
        }
        let (gpio, at) = (&mut *self.0, Instant::from(access.instant()));
        let odr = match access.offset() {
            SETCLR => (gpio.ports[P].odr | value & 0xFFFF) & !(value >> 16),
            ODR => value & 0xFFFF,
            IDR => return Ok(()),
            offset => {
                gpio.configure(P, offset, value, at);
                return Ok(());
            }
        };
        gpio.put(P, odr, at);
        Ok(())
    }
}
