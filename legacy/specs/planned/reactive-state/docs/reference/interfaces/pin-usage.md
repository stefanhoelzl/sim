Replaces the sections "Usage" and "Time" of docs/reference/interfaces/pin.md in phase 3 of the planned design
`A-reactive-state`; the publishing phase rewrites the links to their published location and drops this line.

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
struct Model {                                // an EEPROM on the board's I2C bus
    pub sda: Pin<Sampled<Level>>,             // level input: the resolved level, synchronized
    pub scl: Pin<Sampled<Level>>,
    // ...
}

impl Model {
    pub fn sda(&self) -> Drive {              // drive output: a view of the model's state
        if self.holds_sda_low() { Drive::Strong(Level::Low) } else { Drive::Released }
    }
}
```
The drive is an output like any other: a view, memoized, delivered at the commit of the instant it changes. A
push-pull pin returns a strong drive of its level, `Drive::from(level)`. A drive that depends on time returns a
timeline of `Drive` ("Drives over time").

### React to the level
A reaction is an action that runs when the level changes:
```rust
#[on(sda, when = self.watching_start())]
fn sda_changed(&mut self, fx: &mut Effects, change: &Change<Level>) {
    if change.is_falling() && *self.scl == Level::High {
        self.start_condition(fx);
    }
}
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
#[on(line[n], when = self.edge_selected(n, change))]
fn edge(&mut self, n: Line, change: &Change<Level>) {
    if change.is_rising() { *self.rpr1.rpif[n] = true } else { *self.fpr1.fpif[n] = true }
}

fn edge_selected(&self, n: Line, change: &Change<Level>) -> bool {
    (*self.rtsr1.rt[n] && change.is_rising()) || (*self.ftsr1.ft[n] && change.is_falling())
}
```
A line with neither `RT` nor `FT` set never reads `change`, so the framework schedules nothing for it. A line with
only `FT` set lets only falling edges through: the framework never schedules the rising edges of a pattern on that
pin. The EXTI spec
decides its synchronizer (`#[sampled(..)]` on `line`).

### GPIO input: a polled read
The input data register (`IDR`) of the general-purpose input/output (GPIO) port has no reaction. Its pins have polled
input halves, and the `IDR` read is a view over them:
```rust
pub type PinNumber = PortNumber<0, 15>;      // pins 0 to 15, numbered as in the manual

struct Model {
    pub pin: Each<PinNumber, Pin<Polled<Level>>>,
    // ...
}

impl Model {
    pub fn pin(&self, n: PinNumber) -> impl Timeline<Value = Drive> {
        /* from MODER, OTYPER, PUPDR, ODR, and the alternate function input, a timeline */
    }

    #[read(IDR.ID[n])]
    fn input(&self, fx: &mut Effects, n: PinNumber) -> Level {
        if *self.gpio_moder.mode[n] == GpioModerMode::B0x3 { return Level::Low; }   // GPIO-046: analog
        let r = self.pin[n].resolved();
        if !matches!(r.digital, DigitalLevel::Clean(_)) { fx.warn(GpioWarning::of(n, r.digital)); }
        *self.pin[n]                          // the bus reads it at the access instant
    }
}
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
gpioc.pin(13).to(button.pin());               // the board's push button on PC13
gpioc.pin(13).to(probe.level());              // an observer on the same wire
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
// I2C1: the drive out, the pad level in
#[sampled(clock = self.kernel_clock(), edges = 2)]
pub sda: Sampled<Level>,
pub fn sda_drive(&self) -> Drive {
    if self.holds_sda_low() { Drive::Strong(Level::Low) } else { Drive::Released }
}

// GPIOB: the mux
pub type AfInput = PortNumber<0, 255>;        // 16 * pin + AF number, as AFRL and AFRH select it
pub af: Each<AfInput, Polled<Drive>>,         // the peripherals' drives
pub pin: Each<PinNumber, Pin<Polled<Level>>>, // the pads
pub fn pin(&self, n: PinNumber) -> impl Timeline<Value = Drive> {
    /* MODER, OTYPER, AFR, the AF input */
}
pub fn af_level(&self, n: PinNumber) -> Level {
    *self.pin[n]                              // the pad level, for the peripherals' inputs
}
```

```rust
i2c1.sda_drive().to(gpiob.af(16 * 7 + 4));    // PB7, AF4: I2C1_SDA
gpiob.af_level(7).to(i2c1.sda());             // the pad level back to I2C1
gpiob.pin(7).to(eeprom.sda());                // the pad wire: GPIOB, the EEPROM,
gpiob.pin(7).to(pull_up.pin());               // and the bus pull-up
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
