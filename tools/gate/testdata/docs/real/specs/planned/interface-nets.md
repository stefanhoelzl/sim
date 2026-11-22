# Interface nets

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`, `sim-periph`
Read first: [external interfaces](external-interfaces.md),
[builder and ports](../architecture/builder-and-ports.md) (the sections on instant semantics, nets at their own time
points, and conditional reactions)

Every framework interface is a net: a framework object that implements one small trait, `Net`. Parties only emit
contributions and receive deliveries. The net collects the contributions, keeps its own state and timers, decides at
the time points that its behavior defines, and drives the pin view of its lines. This file defines the trait, the
parties, the shared types, the helper library, and the guarantees that the framework enforces. The behavior of bus
nets is in [bus-behavior.md](bus-behavior.md).

```text
 instant t:
 ┌─ repeat ───────────────────────────────────────────────────────────────────────────────┐
 │  event rounds, until no events:                                                        │
 │      timers due at t (models' and nets') fire in the first round                       │
 │      an event contribution reaches the net's `contribute` as it is emitted             │
 │      a net's event deliveries are events of the next round                             │
 │  commit phase:                                                                         │
 │      changed state contributions reach their nets' `contribute`, until none is pending │
 │      state deliveries commit as net change of the instant                              │
 │      nets that observe a changed net are notified (next round)                         │
 └─ until no events and no state change, or the round limit: error "oscillation" ─────────┘
```

## Concepts
- Net: implements `Net`. The framework knows no kinds of nets. "Bus net" (UART line, I2C, SPI, USB transactions,
  Ethernet frames, MDIO, CAN) and "state net" (Pin, Ethernet link, USB roles, UART flow control) name behavior, not
  framework categories. Users implement their own nets (LIN, 1-Wire, and so on) the same way.
- Contribution: what a party emits or drives into a net.
- Delivery: what a net sends to a party.
- Party: a participant of a net, identified by a `PartyId` (its index in wiring order, stable).
- Time point: a moment of a protocol, at which a bus net decides, computed from the transfer's exact `BitTime`.
- Instant: all processing at one simulated time. A net delivers at the times its behavior defines, never in the
  instant of the contribution it answers.
- Pin view: the bit pattern that a bus net drives on the pin nets of its lines.

## How it works
### Instants and time points
- A bus net decides only at the time points of its protocol (bit positions computed from the transfer's exact
  `BitTime`), through its own timers, which are always later than now. A contribution is never answered in the instant
  it is made. Starts made in the same instant are collected and arbitrated at the next protocol time point. Each bus
  spec lists its time points: request, reply deadline, hold points, end, idle, and abort.
- The pin net is a wire. It has no protocol time and delivers immediately, in the commit phase of the same instant, as
  a net change without glitches. Real input delays (GPIO synchronizer, EXTI edge detection, I2C filters) are receiver
  behavior.
- A net value is created at wiring by the net's own constructor, with the board parameters that the net declares:
  idle levels (I2C data, SPI MISO, MDIO) and pin VDD, VIL, and VIH. The constructor form is settled with the v2
  interface mechanism.

### The `Net` trait
```rust,ignore
pub trait Net: Serialize + DeserializeOwned + Send + 'static {
    type Contribution: Clone + PartialEq + Serialize + DeserializeOwned;   // what a party emits / drives
    type Delivery: Clone + PartialEq + Serialize + DeserializeOwned;       // what a party receives
    const MAX_PARTIES: usize;                                               // checked at wiring; usize::MAX = any
    fn contribute(&mut self, cx: &mut NetCx<'_, Self>, from: PartyId, c: Self::Contribution);
    fn on_timer(&mut self, cx: &mut NetCx<'_, Self>, id: TimerId);
}

impl<N: Net> NetCx<'_, N> {
    pub fn now(&self) -> SimTime;
    pub fn parties(&self) -> &[PartyId];                        // wiring order; taps are not parties
    pub fn deliver(&mut self, to: PartyId, d: N::Delivery);
    pub fn deliver_all(&mut self, d: N::Delivery);              // every party, in PartyId order
    pub fn timer_at(&mut self, id: TimerId, t: SimTime);        // several timers by id; re-arming an id replaces
                                                                // it; t > now (else error)
    pub fn cancel(&mut self, id: TimerId);                      // disarms timer `id`; no-op if it is not armed
    pub fn drive_pin(&mut self, line: LineId, drive: pin::Drive); // the net's own driver on a line's pin net
    pub fn observe<O: Net>(&self, net: Observed<O>) -> &O;      // read-only; bound at wiring with the TimerId
                                                                // that notifies this net of its changes
    pub fn reacting(&self, party: PartyId) -> bool;             // the party's reaction to this net's input is
                                                                // active (`when`); pin nets schedule pattern edges
                                                                // and waveform crossings only for such parties
    pub fn trace(&mut self) -> &mut Trace;
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct PartyId(u16);                                        // a party's index in its net (wiring order, stable)
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct TimerId(pub u16);                                    // chosen by the net
```

### Parties
A party offers the interface's bundle: an output of the net's `Contribution` and inputs for its `Delivery`.
```rust,ignore
#[interface(net = I2cNet)]                // illustration; the exact syntax is settled with the v2 mechanism
pub struct I2c {
    #[out(Event)] drive:   I2cDrive,      // I2cNet::Contribution
    #[in(Event)]  request: Request,       // I2cDelivery::Request(Request)
    #[in(Event)]  lost:    Strobe,        // I2cDelivery::Lost
    #[in(Event)]  end:     Resolved,      // I2cDelivery::End(Resolved)
    #[in(Event)]  idle:    Strobe,        // I2cDelivery::Idle
    scl: Pin,                             // the bundle's part of another net (a Pin net)
}
```
- A net with one kind of delivery has one input. A net that delivers several kinds has an enum `Delivery` whose
  variants map to inputs of the same (snake_case) name, and a unit variant maps to a `Strobe` input.
- State nets: the contribution is a state output (`drive`, `rts`, `offer`, `role`), and the delivery is a state input
  (`level`, `cts`, `link`) that holds the value the net delivered to this party.
- A bundle may hold parts of several nets: UART has line and flow control, USB and Ethernet have transfers and link,
  and I2C has bus and SCL pin. `connect(a, b)` joins each of them. Every party of a framework net has the same bundle.
- Parties hold no drive state on a bus. Their only bus output is an event output.

### Shared types
`BusDrive` and `BitTime` are built (see [external interfaces as built](../architecture/external-interfaces.md)).
`Payload` and `Sampled` are not built:
```rust,ignore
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
  classification by time stamp; late starts treated as lost; the abort tail and the abort time point; and the timers
  of a transfer's time points (decision, request, hold points, end, idle) by `TimerId`.
- Time points: `BitTime::at` positions of a transfer's bits from its start instant (I2C: SCL low and high quanta per
  bit; SPI: half bits; CAN: with stuff bits and the data-phase switch), shifted by holds.
- Pin-view generation: UART character, I2C step (SDA and SCL clock, cut and continuation for holds), SPI frame (SCK,
  MOSI, and MISO in half-bit quanta), MDIO frame, and CAN frame (with stuff bits), all into `PinPatterns`.

## Details and edge cases
- The pin view is one direction. Contention on a bus line's pin (a GPIO-mode driver against the pattern) is resolved
  and traced on the pin net but does not change the transfer. The only feedback is that I2C reads SCL holds.

## Guarantees
The framework enforces only these rules. Everything else is net behavior.
1. `contribute`: the framework passes an event contribution at once, in the event round in which it is emitted, in a
   deterministic order (rounds in order; within a round, the order of the emitting handlers; each party's
   contributions in emission order). It passes a state contribution (a state output, or the `drive_pin` of a bus net)
   in the commit phase of an instant in which it changed (net change: one call per changed party with its value of
   the instant).
2. `on_timer(id)`: for a timer, the framework calls it in the first event round of its instant (machine queue order,
   deterministic). For a notification, it calls it in the event round after the commit phase in which an observed net
   delivered a change. Timers are always later than now (`timer_at` with `t ≤ now` is an error), so a timer of the
   same instant never decides anything that a net receives in that instant.
3. Deliveries take part in the instant semantics. Event deliveries are events of the next event round, and an
   inactive reaction drops them (see conditional reactions in
   [builder and ports](../architecture/builder-and-ports.md)). State deliveries are state values: a party sees a
   change only when the value delivered last in the instant differs from its last committed one (net change per
   instant). A net's event deliveries to one party arrive in call order.
4. `drive_pin` makes the net one more driver on the line's pin net (a state contribution, guarantee 1). A
   `drive_pin` made in an event round (`on_timer`, an event `contribute`) reaches the pin net in the next commit phase
   of the instant. A `drive_pin` made during a commit phase (in a state net's `contribute`, for example the UART
   flow-control net driving the RTS pin) reaches the pin net in that same commit phase, so the pin follows in the
   instant of the change. This terminates, because pin nets receive `drive_pin` and never call it.
5. Taps (`tap(net, observer)`, any number) receive every contribution (with its party) and every delivery. They drive
   nothing.
6. Snapshots: the net's value (`Serialize`: collected contributions, transfer in flight, pin-view runs) and its armed
   timers are part of the snapshot, which is taken between instants.
7. The framework checks `MAX_PARTIES` at wiring (build error).
8. The round limit of the instant loop applies to nets too: a net that delivers in every round is an oscillation.
9. Detach (a host input, see [attach and detach](external-interfaces.md#attach-and-detach-while-running)): the
   detaching endpoint reacts to its unplug input like a reset. It emits `Abort` on each bus net it owns or sends on
   and releases its state drives in that instant (contributed in that instant's commit phase). The framework removes
   the party from its nets after that instant: the nets have processed its last contributions, `parties()` no longer
   lists it, the other parties keep their `PartyId`s, and deliveries addressed to it from then on (for example the
   `end` of its aborted transfer) are dropped. Taps still see them.

## Decisions
- One small `Net` trait (`contribute` and `on_timer`) instead of a framework transaction phase machine with
  per-protocol hooks. Why: the phase machine grows with every protocol, and users implement their own nets the same
  way.
- Nets decide at their own time points, and the pin net is a wire. Why: a bus contribution is never answered in its
  own instant, which removes the window rule, quiet points, and the commit-order dependencies between state and bus
  nets.
- Bus nets decide through their own timers, not in a closing commit phase of the contribution's instant. Why: time
  points replace the closing commit phase and the window rule.
- The framework has no kinds of nets. Why: bus and state nets differ in behavior only.
