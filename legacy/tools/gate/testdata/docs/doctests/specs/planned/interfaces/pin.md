# Pin interface: the planned types

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`
Read first: [Pin interface](../../../docs/reference/interfaces/pin.md)

The [pin interface](../../../docs/reference/interfaces/pin.md) defines the pin net, its resolution, and the
digital types that `sim-iface` builds. This page holds the part of its definition that is not built (pin.md
"Decisions 2026-10-21": `Drive::Waveform` and `Resolved::analog` come with the first analog model,
`Drive::Pattern` with the bus nets): the drives `Waveform` and `Pattern`, the pattern handle `PinPattern`, the
analog view `Analog`, and the bundle `Pin`. `Drive` and `Resolved` are shown whole, as the target. The text is
the signed-off definition of pin.md, moved here (human 2026-11-04); only the reference to the pin view names pin.md.

## Definition
```rust
pub enum Drive {
    Strong(Level),        // actively driven (push-pull, or open-drain pulling low)
    Weak(Level),          // pull resistor (internal or external)
    Waveform(Waveform),   // a voltage over time: analog source (sensor, DAC output, plant);
                          // Waveform: specs/planned/analog-waveform.md
    Pattern(PinPattern),  // a bus net's bit pattern on one of its lines (pin view: pin.md "Pin view of bus interfaces")
    Released,             // not driving (input, open-drain "1", high impedance)
}

/// One line of a bus net's pin view: a `Copy` handle, no heap data. The levels are run-length runs
/// (level, quanta of an exact `BitTime`) that the driving bus net keeps for its transfer in a buffer it reuses
/// (e.g. the library's `PinPatterns`, interface-nets.md "Helper library"); the framework evaluates the level at a time and the next edge
/// from the runs (binary search, exact positions via `BitTime::at`); the last run's level holds until replaced.
/// Valid while its generation is the line's current or previous one (the net keeps two buffers per line); a tap
/// or recorder keeping it longer copies the runs when it receives it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PinPattern {
    pub source: PatternSource,             // opaque ids (serde): bus net, line, transfer generation
    pub open_drain: bool,                  // Low = Strong(Low), High = Released (wired-AND); else push-pull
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
