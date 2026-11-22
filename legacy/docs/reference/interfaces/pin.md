# Pin interface (signed off by the human; analog and waveform drives added with human approval; revision 1 signed off by the human; implementation in v2)

Changes need human approval (specs/architecture/external-interfaces.md, sign-off rule).

Purpose: one electrical pin and all parties connected to it (a net): the MCU pin (GPIO mode or a peripheral via
alternate function), other chips' pins, external parts, observers.

## Definition
The pin net is a wire of the model interface, the pin pair ([ports](../model/ports.md#the-pin-pair)), with any
number of parties: each party contributes its current drive (`Drive`), and every party receives the same resolved
value (`Resolved`). The wire has no protocol time: it resolves the drives (resolution table below) at the commit of
the instant of a drive change and delivers at once, as net change of that instant (no glitches). Pattern edges and
waveform crossings reach only the parties that watch them ("Usage").
```rust
use sim_iface::{DigitalLevel, Drive, Level, Resolved};
use sim_types::Instant;

let levels = [Level::Low, Level::High];   // enum Level { Low, High }, one type for signals and lines

let drives = [
    Drive::Strong(Level::Low),   // actively driven (push-pull, or open-drain pulling low)
    Drive::Weak(Level::High),    // pull resistor (internal or external)
    Drive::Released,             // not driving (input, open-drain "1", high impedance)
];
assert_eq!([Drive::from(true), Drive::from(false)], [Drive::Strong(Level::High), Drive::Strong(Level::Low)]);

let resolved = [
    DigitalLevel::Clean(Level::High),
    DigitalLevel::Contention { last: Level::Low },   // conflicting drives: short circuit
    DigitalLevel::Undefined { last: Level::Low },    // only weak drives, High and Low at once
    DigitalLevel::Floating { last: Level::Low },     // nobody drives
];
let read: fn(&DigitalLevel) -> Level = DigitalLevel::read;  // clean level, else the last clean one (initially Low)
let is_high: fn(&DigitalLevel) -> bool = DigitalLevel::is_high;
assert_eq!(resolved.map(|d| read(&d)), [Level::High, Level::Low, Level::Low, Level::Low]);
assert!(is_high(&resolved[0]));

let delivered = Resolved::new(DigitalLevel::Clean(Level::High));
let digital: DigitalLevel = delivered.digital;  // the level at delivery, for digital readers (GPIO input, EXTI,
                                                // peripherals)
let level_at: fn(&Resolved, Instant) -> DigitalLevel = Resolved::level_at;   // = `digital` for static drives
assert_eq!(level_at(&delivered, Instant::ZERO), digital);                     // (GPIO IDR reads)
# let _ = (levels, drives);
```
The drives `Waveform` (a voltage over time) and `Pattern` (a bus net's bit pattern) and the analog view `Analog`
of `Resolved` aren't built; they're in the [planned pin types](../../../specs/planned/interfaces/pin.md).

## Resolution
| Drives on the net | `digital` | `analog` |
|---|---|---|
| strong values all equal (weak ignored) | `Clean(level)` | constant: `High` → VDD, `Low` → 0 V |
| strong High and strong Low | `Contention`, error in the trace | last value, error in the trace |
| no strong drive, weak values all equal | `Clean(level)` | constant VDD / 0 V |
| no strong drive, weak High and weak Low | `Undefined`, warning when read | last value, warning when read |
| one `Waveform` (weak ignored: high impedance) | level from the voltage through VIL/VIH with hysteresis | the waveform |
| `Waveform` + strong, or several `Waveform`s | `Contention`, error in the trace | last value, error in the trace |
| one push-pull `Pattern` (weak ignored) | `Clean(bit at t)` | 0 V / VDD holds of the bits |
| one open-drain `Pattern` + strong Low drives | `wired-AND`: `Low` where the bit is 0 or a strong Low exists, else as the other drives without the pattern | likewise |
| push-pull `Pattern` + strong, `Pattern` + strong High or `Waveform`, several `Pattern`s | `Contention`, error in the trace | last value, error in the trace |
| no drive | `Floating`, warning when read | last value, warning when read |

Reading a non-clean level returns the last clean level (initially Low) plus a trace warning (deterministic
instead of random). VDD and the input thresholds VIL/VIH are board parameters (datasheet values). For a
`Waveform` drive the digital level changes at the threshold crossings (`next_crossing` of VIH rising / VIL
falling; between the thresholds the level holds, a Schmitt trigger); the net computes crossings only while a
party's `level` reaction is active ("Usage"), otherwise digital reads evaluate the waveform at the read time
(`level_at`).
Not modeled: voltage dividers between drivers (a divider on the board is one source), source impedance, leakage,
the ADC sampling capacitor.

## Usage
A party on a pin has two ports joined into one wire, the pin pair: its drive, an output, and the resolved level, an
input. The pin pair is the one built-in bundle of the model interface. Every party on the wire contributes its
drive; the wire resolves all drives through the resolution table ("Resolution") at the commit of the instant of a
change, and each party sees the resolved level as its input kind says: a sampled pin at the `k`-th edge of its
sampling clock, a polled pin at its read instant.

```text
 party A: drive ──┐                        ┌──► party A: level
 party B: drive ──┼──► resolution ──► wire ┼──► party B: level
 pull-up: drive ──┘    (Drive table)       └──► observer: level
```

The picture shows one pad wire: every party's drive, including a pull-up's weak drive, goes into the resolution, and
the resolved level goes back to every party and to observers.

### Declare a pin
A pin is a `pub` field of the pin type on `Model`, with a `pub fn` of the same name that returns the drive: the
connector rule, on one shared wire ([ports](../model/ports.md#the-pin-pair)). The field's input kind says how the
model reads the level:
- `Pin<Sampled<Level>>`: a synchronizer. With `#[sampled(clock = <expr>, edges = k)]`, the model sees each change of the
  resolved level at the k-th edge of that clock, as its reader circuit does; `*self.pin` is the last sampled level.
  Without the attribute, the clock is the root clock and `edges` is 1.
- `Pin<Polled<Level>>`: no synchronizer. `*self.pin` is the source's timeline itself: the value now and its next change.
  The model reads it where it needs it, at the read instant.

```rust
# #[sim_regs_macro::model]
# mod eeprom {
#     use sim_iface::Drive;
#     use sim_periph::{Level, Pin, Sampled, State};
#     pub struct Eeprom {}
struct Model {                                // an EEPROM on the board's I2C bus
    pub sda: Pin<Sampled<Level>>,             // level input: the resolved level, synchronized
    pub scl: Pin<Sampled<Level>>,
    // ...
#   acknowledging: State<bool>,
}

impl Model {
#   fn holds_sda_low(&self) -> bool { *self.acknowledging }
#   pub fn scl(&self) -> Drive { Drive::Released }
    pub fn sda(&self) -> Drive {              // drive output: a view of the model's state
        if self.holds_sda_low() { Drive::Strong(Level::Low) } else { Drive::Released }
    }
}
# }
# fn main() {}
```
The drive is an output like any other: a view, memoized, delivered at the commit of the instant it changes. A
push-pull pin returns a strong drive of its level, `Drive::from(level)`. A drive that depends on time returns a
timeline of `Drive` ("Drives over time").

### React to the level
A reaction is an action that runs when the level changes:
```rust
# #[sim_regs_macro::model]
# mod eeprom {
#     use sim_iface::Drive;
#     use sim_periph::Effects;
#     use sim_periph::{Change, Level, LevelChange, Pin, Sampled, State};
#     pub struct Eeprom {}
#     struct Model {
#         pub sda: Pin<Sampled<Level>>,
#         pub scl: Pin<Sampled<Level>>,
#         idle: State<bool>,
#         started: State<u32>,
#     }
#     impl Model {
#         pub fn sda(&self) -> Drive { Drive::Released }
#         pub fn scl(&self) -> Drive { Drive::Released }
#         fn watching_start(&self) -> bool { *self.idle }
#         fn start_condition(&mut self, _fx: &mut Effects) { *self.started += 1 }
#[on(sda, when = self.watching_start())]
fn sda_changed(&mut self, fx: &mut Effects, change: &Change<Level>) {
    if change.is_falling() && *self.scl == Level::High {
        self.start_condition(fx);
    }
}
#     }
# }
# fn main() {}
```
- `change` is the change of the sampled value: `change.from()`, `change.to()`, and for `Level` the helpers
  `change.is_rising()` and `change.is_falling()`.
- `when = <expr>` is a guard over the model's state, and optionally over `change`. While it's false without
  reading `change`, the framework doesn't watch the pin for this party and generates nothing for it. When the
  guard reads `change`, it filters each change, and for a source that's a timeline (a waveform or a pattern) the
  framework schedules only the changes that pass.
- Without `when`, every change runs the reaction. Without `#[on]`, the pin is never watched; the field still reads
  the current level.

### EXTI: edge detection
The extended interrupt and event controller (EXTI) reacts to an edge only where its edge-detection cells select
it. Its guard reads the rising and falling trigger selection cells and the change:
```rust
# macro_rules! exti_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             RTSR1 @ 0x00 reset 0x0 { RT[16] @ 0:1 rw index Line; }
#             FTSR1 @ 0x04 reset 0x0 { FT[16] @ 0:1 rw index Line; }
#             RPR1 @ 0x0C reset 0x0 { RPIF[16] @ 0:1 rw index Line; }
#             FPR1 @ 0x10 reset 0x0 { FPIF[16] @ 0:1 rw index Line; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = exti_regs)]
# mod exti {
#     use sim_periph::{Change, Each, Level, LevelChange, PortNumber, Sampled};
#     pub type Line = PortNumber<0, 15>;
#     pub struct Exti {}
#     struct Model {
#         pub line: Each<Line, Sampled<Level>>,
#     }
#     impl Model {
#[on(line[n], when = self.edge_selected(n, change))]
fn edge(&mut self, n: Line, change: &Change<Level>) {
    if change.is_rising() { *self.rpr1.rpif[n] = true } else { *self.fpr1.fpif[n] = true }
}

fn edge_selected(&self, n: Line, change: &Change<Level>) -> bool {
    (*self.rtsr1.rt[n] && change.is_rising()) || (*self.ftsr1.ft[n] && change.is_falling())
}
#     }
# }
# fn main() {}
```
A line with neither `RT` nor `FT` set never reads `change`, so the framework schedules nothing for it. A line with
only `FT` set lets only falling edges through: the framework never schedules the rising edges of a pattern on that
pin. The EXTI spec
decides its synchronizer (`#[sampled(..)]` on `line`).

### GPIO input: a polled read
The input data register (`IDR`) of the general-purpose input/output (GPIO) port has no reaction. Its pins have polled
input halves, and the `IDR` read is a view over them:
```rust
# macro_rules! gpio_regs {
#     (@model { $($args:tt)* } { $($module:tt)* }) => {
#         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
#             GPIO_MODER @ 0x00 reset 0x0 {
#                 MODE[16] @ 0:2 rw index PinNumber values { B0x0 = 0, B0x1 = 1, B0x2 = 2, B0x3 = 3 };
#             }
#             IDR @ 0x10 reset 0x0 { ID[16] @ 0:1 ro index PinNumber; }
#         } }
#     };
# }
# #[sim_regs_macro::model(regs = gpio_regs)]
# mod gpio {
#     use sim_periph::Effects;
#     use sim_periph::time::{Step, Timeline};
#     use sim_periph::{DigitalLevel, Drive, Each, Level, Pin, Polled, PortNumber};
#     use sim_regs_macro::ModelWarning;
#     #[derive(ModelWarning)]
#     enum GpioWarning { NotClean }
#     impl GpioWarning {
#         fn of(_n: PinNumber, _digital: DigitalLevel) -> Self { Self::NotClean }
#     }
#     pub struct Gpio {}
pub type PinNumber = PortNumber<0, 15>;      // pins 0 to 15, numbered as in the manual

struct Model {
    pub pin: Each<PinNumber, Pin<Polled<Level>>>,
    // ...
}

impl Model {
    pub fn pin(&self, n: PinNumber) -> impl Timeline<Value = Drive> {
        /* from MODER, OTYPER, PUPDR, ODR, and the alternate function input, a timeline */
#       let _ = n;
#       Step::now(Drive::Released)
    }

    #[read(IDR.ID[n])]
    fn input(&self, fx: &mut Effects, n: PinNumber) -> Level {
        if *self.gpio_moder.mode[n] == GpioModerMode::B0x3 { return Level::Low; }   // GPIO-046: analog
        let r = self.pin[n].resolved();
        if !matches!(r.digital, DigitalLevel::Clean(_)) { fx.warn(GpioWarning::of(n, r.digital)); }
        *self.pin[n]                          // the bus reads it at the access instant
    }
}
# }
# fn main() {}
```
A polled pin costs nothing between reads: no change of the wire runs anything in GPIO, and the framework evaluates
a pattern or a waveform on the pin only at the read instant. The read is a view that takes `fx` only to warn: a pin
in analog mode reads `Low`, and a pin whose resolved level isn't clean warns. The framework keeps the warning with
the read's memoized result, so every read of that pin warns, also a read the memo serves
([model](../model/model.md#effects)).

### Drives over time
A drive whose value depends on time is a timeline of `Drive`, returned by the drive output:
- a `Waveform`: a voltage over time; the wire turns it into a digital level through VIL and VIH with hysteresis
  ("Resolution");
- a `Pattern`: a bus net's bits on one of its lines, at exact bit-time quanta ("Pin view of bus interfaces").

The resolved level is then a timeline too. The wire computes its changes (threshold crossings, pattern edges) only
for a party that watches them: a reaction whose guard passes them, or a sampled input. A polled reader evaluates
the timeline at its read instant, and nothing else runs.

### Connect pins
In the machine description, `.to` between two pins joins them into one wire; several `.to` calls join more parties.
`.to` from a pin to a plain `Sampled<Level>` or `Polled<Level>` input, such as a probe's `level`, adds an observer
([ports](../model/ports.md#the-pin-pair)). `.to` also joins a pin to a named pin net or to a host pin of the machine
description: `pin.to(&net)`, `pin.to(&host)`. Several drivers on one wire resolve through the `Drive` table; a pin of
a type without a resolution can't have two drivers (`BuildError::MultipleDrivers`). `Machine::unconnected()` lists a
pin with no other party.
```rust
# use sim_periph_stm32::gpio::{Gpio, Port};
# #[sim_regs_macro::model]
# mod button {
#     use sim_periph::{Drive, Level, Pin, Polled, State};
#     pub struct Button {}
#     struct Model {
#         pub pin: Pin<Polled<Level>>,
#         pressed: State<bool>,
#     }
#     impl Model {
#         pub fn pin(&self) -> Drive { if *self.pressed { Drive::Strong(Level::Low) } else { Drive::Released } }
#     }
# }
# #[sim_regs_macro::model]
# mod probe {
#     use sim_periph::{Level, Sampled};
#     pub struct Probe {}
#     struct Model {
#         pub level: Sampled<Level>,
#     }
# }
# fn main() {
# let (gpioc, button, probe) = (Gpio::of(Port::C).build(), button::Button::default(), probe::Probe::default());
gpioc.pin(13).to(button.pin());               // the board's push button on PC13
gpioc.pin(13).to(probe.level());              // an observer on the same wire
# }
```
The GPIO alternate function isn't a pin connection: it's a multiplexer inside the GPIO model, with polled inputs
from the peripherals and the pin's drive as its output.

A pin in no net, a lone pin, resolves its own drive, its pull or its output, like a wire with one party: the `IDR`
of an unconnected GPIO pin reads its pull, and joining the pin to a net changes nothing its model reads. A lone pin
with a polled input half and no tap resolves its level only at four points: a read of its level, a tap added to it,
the start, and a reset of its model. A floating lone pin, one that a party drove and then released with no pull,
reads the level of its last resolution. A driven or pulled lone pin reads as a wire with one party.

### Alternate functions, I2C through GPIO
A peripheral of the chip reaches a pad only through the GPIO port's alternate function (AF) mux. For the serial data
line (SDA) of the inter-integrated circuit interface I2C1 on pin PB7:
- I2C1 has two plain ports: its SDA drive, a value output, and the pad level, a sampled input. It has no pin pair.
- GPIOB has a polled input per pin and alternate function for the peripherals' drives, a pin pair per pad, and a
  value output per pin that hands the pad level back to the peripherals.
- In alternate function mode, GPIOB's pad drive is the drive of the selected AF input; with the output type open
  drain (`OTYPER`), a high drive becomes `Drive::Released`. Every party on the pad wire, the board's electrically
  erasable programmable read-only memory (EEPROM) and the bus pull-up included, resolves through the `Drive` table,
  where a strong low drive wins.

```rust
# #[sim_regs_macro::model]
# mod i2c {
#     use sim_periph::{Anchored, Clock, Drive, Level, Polled, Sampled, State};
#     pub struct I2c {}
#     struct Model {
#         pub ker_ck: Polled<Clock>,
#         acknowledging: State<bool>,
// I2C1: the drive out, the pad level in
#[sampled(clock = self.kernel_clock(), edges = 2)]
pub sda: Sampled<Level>,
#     }
#     impl Model {
#         fn kernel_clock(&self) -> Anchored<Clock> { *self.ker_ck }
#         fn holds_sda_low(&self) -> bool { *self.acknowledging }
pub fn sda_drive(&self) -> Drive {
    if self.holds_sda_low() { Drive::Strong(Level::Low) } else { Drive::Released }
}
#     }
# }
# #[sim_regs_macro::model]
# mod gpio {
#     use sim_periph::time::{Step, Timeline};
#     use sim_periph::{Drive, Each, Level, Pin, Polled, PortNumber};
#     pub type PinNumber = PortNumber<0, 15>;

// GPIOB: the mux
pub type AfInput = PortNumber<0, 255>;        // 16 * pin + AF number, as AFRL and AFRH select it
#     pub struct Gpio {}
#     struct Model {
pub af: Each<AfInput, Polled<Drive>>,         // the peripherals' drives
pub pin: Each<PinNumber, Pin<Polled<Level>>>, // the pads
#     }
#     impl Model {
pub fn pin(&self, n: PinNumber) -> impl Timeline<Value = Drive> {
    /* MODER, OTYPER, AFR, the AF input */
#   let _ = n;
#   Step::now(Drive::Released)
}
pub fn af_level(&self, n: PinNumber) -> Level {
    *self.pin[n]                              // the pad level, for the peripherals' inputs
}
#     }
# }
# fn main() {}
```

```rust
# #[sim_regs_macro::model]
# mod i2c {
#     use sim_periph::{Drive, Level, Sampled};
#     pub struct I2c {}
#     struct Model {
#         pub sda: Sampled<Level>,
#     }
#     impl Model {
#         pub fn sda_drive(&self) -> Drive { Drive::Released }
#     }
# }
# #[sim_regs_macro::model]
# mod gpio {
#     use sim_periph::{Drive, Each, Level, Pin, Polled, PortNumber};
#     pub type PinNumber = PortNumber<0, 15>;
#     pub type AfInput = PortNumber<0, 255>;
#     pub struct Gpio {}
#     struct Model {
#         pub af: Each<AfInput, Polled<Drive>>,
#         pub pin: Each<PinNumber, Pin<Polled<Level>>>,
#     }
#     impl Model {
#         pub fn pin(&self, n: PinNumber) -> Drive { *self.af[AfInput::try_from(16 * n.number() + 4).unwrap()] }
#         pub fn af_level(&self, n: PinNumber) -> Level { *self.pin[n] }
#     }
# }
# #[sim_regs_macro::model]
# mod party {
#     use sim_periph::{Drive, Level, Pin, Sampled};
#     pub struct Party { pub(crate) drive: Drive }
#     struct Model {
#         pub sda: Pin<Sampled<Level>>,
#     }
#     impl Model {
#         pub fn sda(&self) -> Drive { *self.drive }
#     }
# }
# #[sim_regs_macro::model]
# mod pull {
#     use sim_periph::{Drive, Level, Pin, Polled};
#     pub struct Pull {}
#     struct Model {
#         pub pin: Pin<Polled<Level>>,
#     }
#     impl Model {
#         pub fn pin(&self) -> Drive { Drive::Weak(Level::High) }
#     }
# }
# fn main() {
# let (i2c1, gpiob) = (i2c::I2c::default(), gpio::Gpio::default());
# let (eeprom, pull_up) = (party::Party::builder().drive(sim_periph::Drive::Released).build(), pull::Pull::default());
i2c1.sda_drive().to(gpiob.af(16 * 7 + 4));    // PB7, AF4: I2C1_SDA
gpiob.af_level(7).to(i2c1.sda());             // the pad level back to I2C1
gpiob.pin(7).to(eeprom.sda());                // the pad wire: GPIOB, the EEPROM,
gpiob.pin(7).to(pull_up.pin());               // and the bus pull-up
# }
```
The mux adds no delay: it has polled inputs only, so a change of I2C1's drive reaches the pad wire at the commit of its
instant. I2C1 sees the pad level through its own synchronizer, `edges = 2` of its kernel clock.

### Parties and observers
- A driving party has both halves: it sets its drive and reads the resolved level, which includes its own drive.
- An observer has only a level input: it never drives. A probe, a recorder, or another model's input pin is an
  observer, wired with `.to` like a party. Its reaction and `when` guard decide what the wire computes for it, as for
  any party.
- A pin tap observes a pin by its path, the part's path, the field, and the index, such as `soc.gpioa.pin[3]`:
  `Machine::add_pin_tap(path, recorder)` takes a pin in a net and a lone pin alike, and a lone pin without a tap costs
  nothing for it.
- A test drives a pin with `h.drive(&pin, drive)` and reads its resolved level with `h.output(&pin)`; exact change
  instants come from a pin tap ([testing](../model/testing.md#ports-of-the-test-core)).

## Time
- The wire changes at simulated instants: its value is the net change per instant (no glitch pulses), resolved at
  the commit of the instant of a drive change.
- A sampled party sees a change at the `k`-th edge of its sampling clock after the change; a polled party sees the
  wire's timeline at its read instant. Edges (external interrupts) arise from changes of the resolved level.
- Real input delays (GPIO synchronizer, EXTI edge detection, I2C filters) are the receiver's `#[sampled(..)]`
  settings and behavior.

## Not modeled
Rise/fall times, output speed, drive current, 5 V tolerance.

## Open for v2 (not part of this sign-off)
How host input enters (for example, `HostIn` fields vs a special attribute); terms for non-chip parts (component,
device, bridge).

## Pin view of bus interfaces (human-approved; revised in revision 1 draft)
A bus net (UART line, I2C, SPI, MDIO, CAN; USB line states) drives the pin nets of its lines as one driver per
line: the net model is a party of each line's pin net through its own pin pair, joined with `.to(&net)`
(interface-nets.md):
1. When: from the transfer's start instant, with the pattern of the starts collected so far (only the
   instant's final pattern reaches readers: net change per instant); bits that depend on replies (I2C ACK and read data,
   SPI MISO, MDIO read data, CAN ACK slot) from the instant the net collects the reply (bus-behavior.md
   B2, B5); so EXTI on a start bit and GPIO reads during the transfer see the bits at their exact times. I2C
   stretch: the net cuts the pattern at the hold point while the stretch holds SCL, and drives its remainder at the release.
   `Abort`: the net cuts the pattern in the `Abort` instant; from then the net drives the line's idle level (push-pull lines:
   `Strong(idle level)`, for example, UART TX High; open-drain lines: `Released`) while the line stays routed; the
   resolved level then follows the pin net (pulls, other drivers, a sender whose pin left its alternate function).
2. How: `Drive::Pattern(PinPattern)`, run-length runs (level, quanta) at exact `BitTime` quanta (CAN FD: nominal
   and data quanta; I2C: t_I2CCLK; SPI/MDIO clock lines: half bits); no allocation per transfer. Open-drain lines
   (I2C SDA/SCL) use `open_drain` and resolve `wired-AND` with parties' strong Low drives (an I2C target holding
   SCL is no contention).
3. Lazy expansion: the net stores only the runs; a digital read evaluates the level at the read time (`level_at`);
   the net expands edges (schedules them) only while a party on the pin has an active `level` reaction (EXTI, observer;
   "Usage"); the analog view (`Analog::Pattern`) answers 0 V / VDD holds from the runs, and the net builds nothing.
4. One direction only: partners communicate through the bus interface; a party bit-banging pins doesn't drive a
   bus peripheral (adapter on pin nets, later). Limit: contention on a bus line's pin (a GPIO-mode driver or
   another pattern against the net's pattern) resolves and shows in the trace of the pin net (preceding table) but doesn't
   change the transfer, whose result comes from the bus net alone; the only feedback is I2C SCL holds
   (i2c.md rule 4).
Detail per interface: the UART, I2C (SDA and the SCL clock), SPI, MDIO, CAN full bits; USB line states only (idle,
SE0/reset, K resume/remote wakeup, attach pull-up) as plain `Strong`/`Weak` drives changing at line-state changes;
Ethernet media none (analog differential signaling; a PHY component's LEDs are regular pins).

## Changes in revision 1 (signed off by the human)
1. `Drive::Pattern(PinPattern)` added (`Copy` handle onto run-length runs at exact `BitTime` quanta kept by the
   bus net, `open_drain`; no allocation per transfer); bus nets no longer drive their bit patterns as
   `Waveform`s. Resolution rows for patterns added (open-drain pattern =
   `wired-AND` with strong Low drives, fixing the contention an I2C SCL hold caused with a waveform drive).
2. Pin view driven when the net knows the pattern (start instant after resolution) instead of per resolved transfer
   (EXTI on a UART start bit fired late); I2C stretch and `Abort` cut the pattern (after an `Abort` the net drives
   the line's idle level); expansion only for readers and parties whose reaction is on.
3. Superseded by the wire and the pin pair of the model interface. The pin net is a state net in the framework's
   net family (interface-nets.md "Concepts"), `MAX_PARTIES` = any; semantics of the resolution unchanged.
4. Superseded by the wire and the pin pair of the model interface, with `when` guards. Models switch their `level`
   reaction with `#[input(when = ..)]`; while inactive the net generates no pattern edges or waveform crossings for
   them. GPIO IDR reads are `level_at(now)`; EXTI uses `when` (RTSR/FTSR).
5. `Resolved::analog` is a lazy `Analog` view computed from the drives (constant, the waveform, or the pattern's
   runs) instead of a `Waveform` built per change (no allocation per transfer); `Resolved::level_at` added.
6. `PinPattern`/`PatternSource` are serde values; handle validity stated (current or previous generation;
   taps/recorders copy the runs). Pin-view contention limit documented ("Pin view" 4).
7. Superseded by the wire and the pin pair of the model interface. Fourth pass: this revision describes the pin net
   as a `Net` implementation (`Contribution` = `Drive`, `Delivery` = `Resolved`; bus nets drive their lines with
   `drive_pin`); framework hook machine (`Resolve`, `Protocol::pin_patterns`) removed; the run-length buffer is a
   helper-library part. Semantics unchanged.
8. Superseded by the wire and the pin pair of the model interface. Fifth pass (human decision, "Nets at their own
   time points"): the pin net is a wire, delivering in the instant of a drive change (no resolve step, no
   commit-phase order before bus nets); input delays are receiver behavior. Pin view from the start instant with
   the pattern of the starts collected so far, reply-dependent bits from the reply's instant, I2C cut at the hold
   point ("Pin view" 1). Resolution unchanged.
9. Superseded by the wire and the pin pair of the model interface. Sixth pass (review of the fifth pass): a
   `drive_pin` made during a commit phase (a state net's `contribute`) reaches the pin net in that same commit
   phase; a detaching party releases its drives in its unplug instant (interface-nets.md "Guarantees"). UART RX:
   the falling start-bit edge is on the pin at the character's start, half a bit before the partner's `start`
   delivery (uart.md). Resolution unchanged.

## Decisions (human, implementation of the pin types)
- Nets in the machine description: `a.to(b)` between two pin ports joins both into one net (transitive); an explicit
  `PinNet` with `pin.to(&net)` when the net carries a name, a pull-up or an observer
  (specs/architecture/machine-description.md "Pin nets").
- Observation: pin taps on a net (build time on a `PinNet`, run time by port name through the machine API) receive
  the time, the resolved level and the drives per change; they change nothing; a tap enables derived edges for its
  net only. A standard `PinRecorder` records edges for tests. VCD export: designed-for.
- One `Level` type for signals and lines: `enum Level { Low, High }` in sim-types (replaces `sim_periph::Level(bool)`).
- Scope: the digital part now (`Drive` is `#[non_exhaustive]`); `Drive::Waveform` and `Resolved::analog` come with the
  first analog model (ADC, comparator). The preceding definition stays the target.
- Host input ("Open for v2"): a leaf component (for example, `HostPin`) joined like any party, driven through the machine
  API by name: `set_at(t, drive)` scheduled (v1, tests) and `set(drive)` immediate at the next slice boundary (later,
  with real-time pacing); the log holds every host input with its simulated time for exact replay. The same principle
  applies to the host side of UART, CAN and Ethernet ports.
