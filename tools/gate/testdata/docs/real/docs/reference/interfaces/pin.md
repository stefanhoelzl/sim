# Interface: Pin (signed off by the human 2026-10-18; analog and waveform drives added with human approval 2026-10-19; revision 1 signed off by the human 2026-10-20; implementation in v2)

Protected spec data: changes need human approval (specs/architecture/external-interfaces.md, sign-off rule).

Purpose: one electrical pin and all parties connected to it (a net): the MCU pin (GPIO mode or a peripheral via
alternate function), other chips' pins, external parts, observers.

## Definition
The pin net is a state net (`Net`, specs/architecture/external-interfaces.md §1b), `MAX_PARTIES` = any:
`Contribution` = `Drive` (each party's current drive, plus the drives of bus nets on their lines, `drive_pin`),
`Delivery` = `Resolved` (the same value to every party). The pin net is a wire: it has no protocol time;
`contribute` receives each changed drive in the commit phase of its instant (a `drive_pin` made during a commit
phase, e.g. by the UART flow-control net, in that same commit phase; external-interfaces.md §1b guarantee 4), and
the net resolves (resolution table below) and delivers at once, as net change of that instant (no glitches). Its timers deliver pattern edges
and waveform crossings to parties with an active `level` reaction ("Usage").
```rust
pub enum Level { Low, High }

pub enum Drive {
    Strong(Level),        // actively driven (push-pull, or open-drain pulling low)
    Weak(Level),          // pull resistor (internal or external)
    Waveform(Waveform),   // a voltage over time: analog source (sensor, DAC output, plant);
                          // Waveform: specs/architecture/external-interfaces.md §10
    Pattern(PinPattern),  // a bus net's bit pattern on one of its lines (pin view, below)
    Released,             // not driving (input, open-drain "1", high impedance)
}

/// One line of a bus net's pin view: a `Copy` handle, no heap data. The levels are run-length runs
/// (level, quanta of an exact `BitTime`) that the driving bus net keeps for its transfer in a buffer it reuses
/// (e.g. the library's `PinPatterns`, external-interfaces.md §1b "Helper library"); the framework evaluates the level at a time and the next edge
/// from the runs (binary search, exact positions via `BitTime::at`); the last run's level holds until replaced.
/// Valid while its generation is the line's current or previous one (the net keeps two buffers per line); a tap
/// or recorder keeping it longer copies the runs when it receives it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PinPattern {
    pub source: PatternSource,             // opaque ids (serde): bus net, line, transfer generation
    pub open_drain: bool,                  // Low = Strong(Low), High = Released (wired-AND); else push-pull
}
impl From<bool> for Drive { /* true → Strong(High), false → Strong(Low) */ }

pub enum DigitalLevel {
    Clean(Level),
    Contention { last: Level },   // conflicting drives: short circuit
    Undefined  { last: Level },   // only weak drives, High and Low at once
    Floating   { last: Level },   // nobody drives
}
impl DigitalLevel {
    pub fn read(&self) -> Level;  // clean level, else the last clean one (initially Low)
    pub fn is_high(&self) -> bool;
}

/// The net's voltage over time, a lazy view computed from the drives: no allocation per transfer.
pub enum Analog {
    Constant(MicroVolts),                          // static drives: VDD / 0 V; non-clean: the last value
    Waveform(Waveform),                            // the one waveform drive (`Arc` clone of its table)
    Pattern { pattern: PinPattern, other: DigitalLevel }, // a bus line: 0 V / VDD holds of the runs (open drain:
                                                   // where the runs release, as the other drives resolve, incl.
                                                   // Floating/Undefined → last value + warning, resolution table)
}
impl Analog {   // same queries as `Waveform` (analog.md); `to_waveform()` builds a table on demand
    pub fn value_at(&self, t: SimTime) -> MicroVolts;
    pub fn next_crossing(&self, threshold: MicroVolts, dir: Direction, from: SimTime) -> Option<SimTime>;
    pub fn next_crossing_between(&self, lo: MicroVolts, hi: MicroVolts, from: SimTime) -> Option<SimTime>;
}

pub struct Resolved {
    pub digital: DigitalLevel,    // the level at delivery, for digital readers (GPIO input, EXTI, peripherals)
    pub analog: Analog,           // for analog readers (ADC, comparator)
}
impl Resolved {
    pub fn level_at(&self, t: SimTime) -> DigitalLevel;   // = `digital` for static drives; pattern / waveform
}                                                          // drives evaluated at `t` (GPIO IDR reads)

#[interface]
pub struct Pin {
    #[out(State)] drive: Drive,      // what this party contributes
    #[in(State)]  level: Resolved,   // what the net resolved, delivered to every party
}
```

## Resolution
| Drives on the net | `digital` | `analog` |
|---|---|---|
| strong values all equal (weak ignored) | `Clean(level)` | constant: High → VDD, Low → 0 V |
| strong High and strong Low | `Contention`, error in the trace | last value, error in the trace |
| no strong drive, weak values all equal | `Clean(level)` | constant VDD / 0 V |
| no strong drive, weak High and weak Low | `Undefined`, warning when read | last value, warning when read |
| one `Waveform` (weak ignored: high impedance) | level from the voltage through VIL/VIH with hysteresis | the waveform |
| `Waveform` + strong, or several `Waveform`s | `Contention`, error in the trace | last value, error in the trace |
| one push-pull `Pattern` (weak ignored) | `Clean(bit at t)` | 0 V / VDD holds of the bits |
| one open-drain `Pattern` + strong Low drives | wired-AND: Low where the bit is 0 or a strong Low exists, else as the other drives without the pattern | likewise |
| push-pull `Pattern` + strong, `Pattern` + strong High or `Waveform`, several `Pattern`s | `Contention`, error in the trace | last value, error in the trace |
| no drive | `Floating`, warning when read | last value, warning when read |

Reading a non-clean level returns the last clean level (initially Low) plus a trace warning (deterministic
instead of random). VDD and the input thresholds VIL/VIH are board parameters (datasheet values). For a
`Waveform` drive the digital level changes at the threshold crossings (`next_crossing` of VIH rising / VIL
falling; between the thresholds the level holds: Schmitt trigger); the framework computes crossings only while a
party's `level` reaction is active ("Usage"), otherwise digital reads evaluate the waveform at the read time
(`level_at`).
Not modeled: voltage dividers between drivers (a divider on the board is one source), source impedance, leakage,
the ADC sampling capacitor.

## Usage
- Syntax follows the model API (builder-and-ports.md "Models are plain structs"): a party's `drive` is a state
  output, provided by an `#[output]` method computed from its state (returning `Drive`, or `bool` for push-pull);
  `level` is a state input, held in an `Input<Resolved>` field (`get()`), with an optional
  `#[on(self.level)]` reaction
  that runs when the resolved level changes. Exact bundle syntax is settled with the v2 interface mechanism.
- A model switches its `level` reaction on and off with `#[input(when = Self::method)]` (builder-and-ports.md
  "Conditional reactions"). While a reaction is inactive (or absent) the net generates nothing derived for that
  party: no edges from pin patterns, no threshold crossings from waveforms; its `Input` still tracks the value.
  Pattern edges and waveform crossings are scheduled only while at least one party's reaction is active. GPIO
  input logic has no reaction: IDR reads are `level.get().level_at(now)`. EXTI: `when = Self::edge_detect`
  (line selected and its RTSR/FTSR bit set).
- Driving parties set their own `drive` and receive `level`; observers (taps) receive `level` plus the current
  drives of all parties (diagnostics). A bus net observing a pin net (I2C: SCL) reads the resolved value and the
  parties' drives.

## Time
- Changes at simulated instants; net change per instant (no glitch pulses), delivered in the instant of the
  change (a wire, external-interfaces.md §1b "Instants and time points"). Edges (external interrupts) arise from
  changes of the resolved level. Real input delays (GPIO synchronizer, EXTI edge detection, I2C filters) are
  receiver behavior.

## Not modeled
Rise/fall times, output speed, drive current, 5 V tolerance.

## Open for v2 (not part of this sign-off)
How host input enters (e.g. `HostIn` fields vs a special attribute); terms for non-chip parts (component,
device, bridge).

## Pin view of bus interfaces (human-approved 2026-10-19; revised in revision 1 draft 2026-10-20)
A bus net (UART line, I2C, SPI, MDIO, CAN; USB line states) drives the `Pin` nets of its lines as one driver per
line (the net itself, `NetCx::drive_pin`, external-interfaces.md §1b):
1. When: from the transfer's start instant, with the pattern of the starts collected so far (only the
   instant's final pattern is seen: net change per instant); bits that depend on replies (I2C ACK and read data,
   SPI MISO, MDIO read data, CAN ACK slot) from the instant the reply is collected (external-interfaces.md §1b
   B2, B5); so EXTI on a start bit and GPIO reads during the transfer see the bits at their exact times. I2C
   stretch: the pattern is cut at the hold point while SCL is held and its remainder is driven at the release.
   `Abort`: the pattern is cut in the abort instant; from then the net drives the line's idle level (push-pull lines:
   `Strong(idle level)`, e.g. UART TX High; open-drain lines: `Released`) while the line stays routed; the
   resolved level then follows the pin net (pulls, other drivers, a sender whose pin left its alternate function).
2. How: `Drive::Pattern(PinPattern)`, run-length runs (level, quanta) at exact `BitTime` quanta (CAN FD: nominal
   and data quanta; I2C: t_I2CCLK; SPI/MDIO clock lines: half bits); no allocation per transfer. Open-drain lines
   (I2C SDA/SCL) use `open_drain` and resolve wired-AND with parties' strong Low drives (an I2C target holding
   SCL is no contention).
3. Lazy expansion: only the runs are stored; a digital read evaluates the level at the read time (`level_at`);
   edges are expanded (scheduled) only while a party on the pin has an active `level` reaction (EXTI, observer;
   "Usage"); the analog view (`Analog::Pattern`) answers 0 V / VDD holds from the runs, nothing is built.
4. One direction only: partners communicate through the bus interface; a party bit-banging pins does not drive a
   bus peripheral (adapter on pin nets, later). Limit: contention on a bus line's pin (a GPIO-mode driver or
   another pattern against the net's pattern) is resolved and traced on the pin net (table above) but does not
   change the transfer, whose result comes from the bus net alone; the only feedback is I2C SCL holds
   (i2c.md rule 4).
Detail per interface: UART, I2C (SDA and the SCL clock), SPI, MDIO, CAN full bits; USB line states only (idle,
SE0/reset, K resume/remote wakeup, attach pull-up) as plain `Strong`/`Weak` drives changing at line-state changes;
Ethernet media none (analog differential signaling; a PHY component's LEDs are regular pins).

## Changes in revision 1 (signed off by the human 2026-10-20)
1. `Drive::Pattern(PinPattern)` added (`Copy` handle onto run-length runs at exact `BitTime` quanta kept by the
   bus net, `open_drain`; no allocation per transfer); bus nets no longer drive their bit patterns as
   `Waveform`s. Resolution rows for patterns added (open-drain pattern =
   wired-AND with strong Low drives, fixing the contention an I2C SCL hold caused with a waveform drive).
2. Pin view driven when the pattern is known (start instant after resolution) instead of per resolved transfer
   (EXTI on a UART start bit fired late); I2C stretch and `Abort` cut the pattern (after an abort the net drives
   the line's idle level); expansion only for readers and parties whose reaction is switched on.
3. The pin net is a state net in the framework's net family (external-interfaces.md §1 "Wiring", §1b "State
   nets"), `MAX_PARTIES` = any; semantics of the resolution unchanged.
4. Models switch their `level` reaction with `#[input(when = ..)]` (builder-and-ports.md "Conditional
   reactions"); while inactive no pattern edges or waveform crossings are generated for them ("Usage"). GPIO IDR
   reads are `level_at(now)`; EXTI uses `when` (RTSR/FTSR).
5. `Resolved::analog` is a lazy `Analog` view computed from the drives (constant, the waveform, or the pattern's
   runs) instead of a `Waveform` built per change (no allocation per transfer); `Resolved::level_at` added.
6. `PinPattern`/`PatternSource` are serde values; handle validity stated (current or previous generation;
   taps/recorders copy the runs). Pin-view contention limit documented ("Pin view" 4).
7. Fourth pass: the pin net is described as a `Net` implementation (`Contribution` = `Drive`, `Delivery` =
   `Resolved`; bus nets drive their lines with `drive_pin`); framework hook machine (`Resolve`,
   `Protocol::pin_patterns`) removed; the run-length buffer is a helper-library part. Semantics unchanged.
8. Fifth pass (human decision 2026-10-20, "Nets at their own time points"): the pin net is a wire, delivering in
   the instant of a drive change (no resolve step, no commit-phase order before bus nets); input delays are
   receiver behavior ("Time"). Pin view from the start instant with the pattern of the starts collected so far,
   reply-dependent bits from the reply's instant, I2C cut at the hold point ("Pin view" 1). Resolution unchanged.
9. Sixth pass (review of the fifth pass): a `drive_pin` made during a commit phase (a state net's `contribute`)
   reaches the pin net in that same commit phase ("Definition"); a detaching party releases its drives in its
   unplug instant (external-interfaces.md §1b guarantee 9). UART RX: the falling start-bit edge is on the pin at
   the character's start, half a bit before the partner's `start` delivery (uart.md). Resolution unchanged.

## Decisions 2026-10-21 (human, implementation of the pin types)
- Nets in the machine description: `a.to(b)` between two pin ports joins both into one net (transitive); an explicit
  `PinNet` with `port.join(&net)` when the net carries a name, a pull-up or an observer
  (specs/architecture/machine-description.md §3).
- Observation: pin taps on a net (build time on a `PinNet`, run time by port name through the machine API) receive
  the time, the resolved level and the drives per change; they change nothing; a tap enables derived edges for its
  net only. A standard `PinRecorder` records edges for tests. VCD export: designed-for.
- One `Level` type for signals and lines: `enum Level { Low, High }` in sim-types (replaces `sim_periph::Level(bool)`).
- Scope: the digital part now (`Drive` is `#[non_exhaustive]`); `Drive::Waveform` and `Resolved::analog` come with the
  first analog model (ADC, comparator). The definition above stays the target.
- Host input ("Open for v2" above): a leaf component (e.g. `HostPin`) joined like any party, driven through the machine
  API by name — `set_at(t, drive)` scheduled (v1, tests) and `set(drive)` immediate at the next slice boundary (later,
  with real-time pacing); every host input is logged with its simulated time for exact replay. The same principle
  applies to the host side of UART, CAN and Ethernet ports.
