# Interface nets

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`, `sim-periph`
Read first: [external interfaces](external-interfaces.md),
[instants and nets](../architecture/instants.md) (instant semantics and nets), [ports](../architecture/ports.md)
(reactions, connectors, and the pin pair)

Every framework interface is a net: a model of its own, a `#[model]` module like any peripheral's, that its parties
reach through the interface's connectors. Parties only contribute and receive deliveries. The net model collects the
contributions in its cells, decides at the time points that its behavior defines through triggers on its own
timelines, and drives the pin view of its lines through pin pairs. The framework has no net mechanism: a net is
wired with `.to`, runs in the single pass of an instant, and is snapshotted, like every model. This file defines the
parties, the connectors, the shared types, the helper library, and the guarantees. The behavior of bus nets is in
[bus-behavior.md](bus-behavior.md).

```text
 instant t (one pass, as for every model):
   a party's contribution: an item of its stream output, or the change of a value output
     ──► commits at the end of t
   the net model samples it at its next sampling (a stream input on the root clock: t + 1 ps)
     ──► records the next time point of its protocol in a Stamp
   at the time point: the net's trigger runs, decides, appends deliveries, sets its pin drives
     ──► the parties sample the deliveries one instant later at the earliest
```

The picture shows one round trip: a contribution commits in its own instant, the net model takes it at its sampling,
and it answers only at the next time point of its protocol, so no contribution is ever answered in its own instant.

## Concepts
- Net: a model that implements an interface's behavior. The framework knows no kinds of nets. "Bus net" (UART line,
  I2C, SPI, USB transactions, Ethernet frames, MDIO, CAN) and "state net" (Pin, Ethernet link, USB roles, UART flow
  control) name behavior, not framework categories. Users write their own nets (LIN, 1-Wire, and so on) the same way.
- Contribution: what a party sends into a net: an item of a stream output (`Stream<BusDrive<S, R>>`) for a bus, a
  value output for a state net.
- Delivery: what a net sends to a party: an item of the net's stream output, which the party takes through a sampled
  stream input, or a value output, which the party reads through a sampled or polled input.
- Party: a model with the interface's connector, wired to the net model with `.to`; its index is its position in
  the net's port array (`Each<I, ..>`, wiring order, stable).
- Time point: a moment of a protocol, at which a bus net decides, computed from the transfer's exact `BitTime`.
- Instant: all processing at one simulated time, in one pass. A net delivers at the times its behavior defines,
  never in the instant of the contribution it answers.
- Pin view: the bit pattern that a bus net drives on the pin nets of its lines, through its own pin pairs.

## How it works
### Instants and time points
- A bus net decides only at the time points of its protocol (bit positions computed from the transfer's exact
  `BitTime`), through triggers on timelines over its stamps (`Step::events(&self.next)`), which always come after
  now. A contribution is never answered in the instant it's made. Starts made in the same instant are collected and
  arbitrated at the next protocol time point. Each bus spec lists its time points: request, reply deadline, hold
  points, end, idle, and abort.
- The pin net is a wire. It has no protocol time and resolves at the commit of the same instant, as a net change
  without glitches. Real input delays (GPIO synchronizer, EXTI edge detection, I2C filters) are receiver behavior.
- A net is a description with parameters, built with its builder: the board parameters that the net declares, idle
  levels (I2C data, SPI MISO, MDIO) and pin VDD, VIL, and VIH.

### A net model
A net model is an ordinary `#[model]` module. Its ports are the mirror ends of the interface's connectors, one per
party, its cells hold the collected contributions, the transfer in flight, and the pin-view runs, and its triggers
are its time points:
```rust
#[model]                                   // illustration; the exact connector types come with the v2 mechanism
mod i2c_net {
    pub struct I2cNet {                    // parameters: the board's idle level and pin thresholds
        #[default(0xFF)]
        idle: u8,
    }

    struct Model {
        pub party: Each<Party, I2cBus>,    // the net's end of each party's connector: drives in, deliveries out
        pub sda: Pin<Polled<Level>>,       // the net's own driver on the SDA pin net (the pin view)
        next: Stamp,                       // the next time point of the transfer in flight
        // the collected starts, the transfer in flight, the pin-view runs: cells
    }

    impl Model {
        #[on(party[p])]
        fn drive(&mut self, fx: &mut Effects, p: Party, items: &[I2cDrive]) { /* collect; record_after(next) */ }

        #[on(Step::events(&self.next))]
        fn time_point(&mut self, fx: &mut Effects) { /* decide, deliver, move the pin view, record the next */ }

        pub fn sda(&self) -> impl Timeline<Value = Drive> { /* the pin view: a Pattern over the runs */ }
    }
}
```
- A net reads another net through a polled input of that net's value output (the I2C bus reads its SCL pin's
  level), so it reads a change where it needs it and needs no notification.
- A party's reaction and its `when` guard decide what the net computes for it: a pin net schedules pattern edges
  and waveform crossings only for parties that watch them.

### Parties
A party offers the interface's connector: the output half carries its contributions, and the input half takes the
net's deliveries.
```rust
struct Model {                                     // an I2C controller or target: one party of the bus
    pub i2c: I2cParty,                             // illustration: the party's end of the I2C connector
    pub scl: Pin<Sampled<Level>>,                  // the connector's part of another net (a pin net)
}

#[on(i2c)]                                         // the deliveries since the last sampling
fn delivered(&mut self, fx: &mut Effects, items: &[I2cDelivery]) {
    for item in items { match item { I2cDelivery::Request(r) => { /* .. */ } _ => { /* lost, end, idle */ } } }
}
```
- A net with one kind of delivery delivers one item type. A net that delivers several kinds delivers an enum, which
  the party's one reaction matches, so the order of the deliveries holds.
- State nets: the contribution is a value output (`drive`, `rts`, `offer`, `role`), and the delivery is an input
  (`level`, `cts`, `link`) that holds the value the net delivered to this party.
- A bundle may hold parts of several nets: UART has line and flow control, USB and Ethernet have transfers and link,
  and I2C has bus and SCL pin. `.to` joins each of them. Every party of a framework net has the same bundle.
- Parties hold no drive state on a bus. Their only bus output is a stream.

### Shared types
`BusDrive` and `BitTime` are built (see [external interfaces as built](../architecture/external-interfaces.md)).
`Payload` and `Sampled` are not built:
```rust
/// Bytes on a bus (USB data, Ethernet frames, CAN payloads): cheap to clone, snapshot-able.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Payload(Arc<[u8]>);
impl PartialEq for Payload { /* Arc::ptr_eq fast path, else byte comparison */ }

/// A value read from a line that may be undriven: `driven: None` = nobody drove it, the reader gets the net's
/// declared idle level (board parameter with a default per net: I2C 0xFF, MDIO 0xFFFF, SPI MISO all ones).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Sampled<T> { pub driven: Option<T>, pub idle: T }
impl<T: Copy> Sampled<T> { pub fn read(&self) -> T; }   // driven value, else idle
```

### Helper library
The helpers are reusable parts for net authors, framework nets and user nets alike. A net may use them or not; the
specs state only behavior.
- Arbitration: same-instant grouping of starts (one per party, duplicates traced, withdrawals applied) and bitwise
  arbitration over a key, MSB first, 0 wins (I2C step bytes, CAN arbitration key). The result is the tie group and,
  per loser, its first bit that differs from the winner's (its time point for `lost`).
- Reply combination: wired-AND of data words (with the conflict trace) and any-ack.
- `BitTime`, `Payload`, and `Sampled<T>`.
- Pin patterns: `PinPatterns`, a run-length buffer per line (level, quanta of an exact `BitTime`; a `quantum` switch
  for CAN FD data phases). It is double-buffered per line and reused for every transfer, so there is no allocation
  once it has grown to the largest transfer (an I2C byte is about 20 runs per line). `PinPattern` (see the
  [pin interface](../../docs/reference/interfaces/pin.md)) is a `Copy` handle onto it. It is valid while its
  generation is the line's current or previous one, so a `Resolved` held by a party stays readable until the pin net
  delivers the new one. Every cut, continuation, or idle switch gives a new generation, so the pin net sees a change
  and reschedules edges. Taps and recorders that keep a pattern longer copy its runs. The in-flight runs of both
  generations are net state.
- Bus state: a helper for idle, owned, in flight, and busy without transfer until idle; withdrawal; the reply
  classification by time stamp; late starts treated as lost; the abort tail and the abort time point; and the stamps
  of a transfer's time points (decision, request, hold points, end, idle), each the source of a trigger.
- Time points: `BitTime::at` positions of a transfer's bits from its start instant (I2C: SCL low and high quanta per
  bit; SPI: half bits; CAN: with stuff bits and the data-phase switch), shifted by holds.
- Pin-view generation: UART character, I2C step (SDA and SCL clock, cut and continuation for holds), SPI frame (SCK,
  MOSI, and MISO in half-bit quanta), MDIO frame, and CAN frame (with stuff bits), all into `PinPatterns`.

## Details and edge cases
- The pin view is one direction. Contention on a bus line's pin (a GPIO-mode driver against the pattern) is resolved
  and traced on the pin net but doesn't change the transfer. The only feedback is that I2C reads SCL holds.

## Guarantees
The framework enforces only the rules of every model; everything else is net behavior.
1. Contributions: a party's stream items reach the net in push order, every one, at the net's sampling; a value
   contribution reaches it as the net change of its instant.
2. Time points: a trigger on a stamp runs at the recorded instant, which `record_after` puts after now, so a time
   point never decides anything that the net receives in the same instant.
3. Deliveries take part in the instant semantics: a party takes the net's stream items at its sampling, and a
   party whose `when` guard is false sees only the count; a value delivery is a net change per instant. A net's
   deliveries to one party arrive in push order.
4. The pin view is the net's own drive on each line's pin net, a pin pair like every party's, committed at the end
   of its instant. A loop of drives that a guest write closes is cut at one drive with a warning
   ([instants and nets](../architecture/instants.md#pin-nets)).
5. Taps (`tap(net, observer)`, any number) receive every contribution (with its party) and every delivery. They drive
   nothing.
6. Snapshots: the net's cells (collected contributions, transfer in flight, pin-view runs), its stamps, and the
   stream items it keeps are part of the snapshot, like every model's.
7. The port array's index type bounds the number of parties; a party number outside it is a build error.
8. Detach (a host input, see [attach and detach](external-interfaces.md#attach-and-detach-while-running)): the
   detaching endpoint reacts to its unplug input like a reset. It pushes `Abort` on each bus net it owns or sends on
   and releases its drives in that instant. The net then drops the party: it no longer counts it, the other parties
   keep their indices, and deliveries addressed to it from then on (for example the `end` of its aborted transfer)
   go nowhere. Taps still see them.

## Decisions
- A net is a model, with no framework net mechanism. Why: a net needs what every model has (cells, triggers on
  timelines, streams, pin pairs, snapshots), and users write their own nets the same way.
- Nets decide at their own time points, and the pin net is a wire. Why: a bus contribution is never answered in its
  own instant, which removes the window rule, quiet points, and the commit-order dependencies between state and bus
  nets.
- Bus nets decide through triggers on their stamps, not in a closing phase of the contribution's instant. Why: time
  points replace the closing phase and the window rule.
- The framework has no kinds of nets. Why: bus and state nets differ in behavior only.
