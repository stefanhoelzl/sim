# I2C interface

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`
Read first: [interface nets](../interface-nets.md), [bus behavior](../bus-behavior.md)

The I2C (inter-integrated circuit) bus, which also covers SMBus, is shared by any number of parties: the
microcontroller's I2C peripherals (controller, target, or a role that changes at run time), external chips
(EEPROM, sensors, a second microcontroller), test partners, and observers. This page is the contract for model
authors who write an I2C party. No crate implements the I2C net yet; this page defines its behavior.

## Before you start
- [Bus behavior](../bus-behavior.md): the common bus behavior (B1 to B10) that the rules below refer to.
- [Interface nets](../interface-nets.md#instants-and-time-points): net models and the time points.
- [Pin interface](../../../docs/reference/interfaces/pin.md): the `scl` pin of the bundle and the pin view.

## Types
The I2C net (`I2cNet`) is a bus net that follows the common bus behavior, with any number of parties
(`MAX_PARTIES` = any). The bundle also holds the party's `scl` pin, its own pin net, which the I2C net observes
with notification.
```rust
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct SclTiming {            // the sending controller's actual timing, in quanta of its kernel clock
    pub quantum: BitTime,         // t_I2CCLK (exact); U585: the i2c_ker_ck period
    pub low: u32, pub high: u32,  // SCL low / high per bit incl. the controller's sync delays: one SCL period =
                                  // low + high; U585: low = (SCLL+1)(PRESC+1) + t_SYNC1, high = (SCLH+1)(PRESC+1)
                                  // + t_SYNC2 (t_SYNC: 2-3 t_I2CCLK + DNF, the controller's own model)
    pub sda_hold: u32,            // SDA changes this long after SCL falls; 1 <= sda_hold < low (U585: t_SDADEL =
                                  // SDADEL x t_PRESC + t_I2CCLK, that is SDADEL(PRESC+1) + 1 quanta [RM0456 r7
                                  // §65.4.5 p.2695])
    pub start: u32,               // duration of a (repeated) start condition
    pub stop: u32,                // duration of a stop condition
}

pub enum StepKind {               // a controller's step (carried by `BusDrive::Start`: controllers only)
    Start,                        // also repeated start
    Address { byte: u8 },         // raw wire byte: addr << 1 | R/W
    Write   { byte: u8 },         // 8 data bits + ACK slot
    Read    { ack: bool },        // controller clocks in a byte; its ACK/NACK travels with the request
    Stop,
}
pub struct Step { pub kind: StepKind, pub timing: SclTiming }

pub enum Request {                                // what the parties are asked, at the step's request time point
    Address { byte: u8 },                         // after bit 8: the received address byte (reply: Ack)
    Write   { byte: u8 },                         // after bit 8: the received data byte (reply: Ack)
    Read,                                         // at the byte's start: supply the byte (reply: Data)
}

pub enum Reply { Ack(bool), Data(u8) }            // a target's reply to Address/Write resp. Read

pub enum Resolved {                               // what the bus did, delivered to all parties at the step's end
    Start,
    Address { byte: u8, ack: bool },
    Write   { byte: u8, ack: bool },
    Read    { byte: Sampled<u8>, ack: bool },     // byte from the target(s), else the net's idle level (0xFF);
                                                  // ack as requested by the controller
    Stop,
    BusError,                                     // misplaced step (injected or a violation), steps of different
                                                  // kinds among tied owners, or Abort
}

pub type I2cDrive = BusDrive<Step, Reply>;        // I2cNet::Contribution
pub enum I2cDelivery { Request(Request), Lost, End(Resolved), Idle }   // I2cNet::Delivery
pub struct I2cNet { /* idle data level (board, default 0xFF), observed `scl` pin net, bus state, collected
                       starts, step in flight (owners, timing, replies, hold state, time points), pin-view runs */ }

// the party's end of the I2C connector (illustration; the connector types come with the v2 mechanism):
//   out: Stream<I2cDrive>             Start(Step) | Reply(Reply) | Abort
//   in:  Sampled<Stream<I2cDelivery>> one item per delivery, in order:
//     Request(r)    to all parties at the step's request time point (targets reply)
//     Lost          to a controller whose step lost arbitration (or came late, rule 5)
//     End(resolved) the resolved step at its END, to all parties
//     Idle          bus free: after a Stop or BusError
//   scl: Pin<Sampled<Level>> and `pub fn scl(&self) -> Drive`: a regular pin pair (see the Pin interface), open
//     drain + pull-up
```
Two helpers are library functions, not part of the interface: `Address::decode` (7-bit, 10-bit header, general
call `0x00`) and `TargetFilter` (address matching for targets with fixed addresses).

## Time points
A step starts in the instant its `Start` is contributed (t0) and follows its timing; for competing steps the
timing is the one chosen in rule 5. Bit k (1 to 8 are data, 9 is the ACK) occupies [t0 + (k − 1) × P, t0 + k × P)
with P = low + high quanta. SCL (the clock line) is low for `low`, then high. Its rising edge
r_k = t0 + (k − 1) × P + low is the sampling edge of bit k. A hold (rule 4) shifts all later time points by its
length.

```text
 bit 1               ...    bit 8             bit 9 (ACK)
 ├─ low ─┬─ high ─┤   ...   ├─ low ─┬─ high ─┤├─ low ─┬─ high ─┤
 t0      r_1                                  r_9              t0 + 9P
 │       │                  │                  │                │
 │       │                  │                  │                └ `end`
 │       │                  │                  └ Address, Write: hold point, reply deadline
 │       │                  └ t0 + 8P: `request` (Address, Write)
 │       └ Read: hold point, latest data supply
 └ t0 + sda_hold: `request` (Read)
```

| Step | Decision (competing steps, rule 5) | `request` | Reply deadline / hold point | `end` |
|---|---|---|---|---|
| Start, Stop | none (equal steps are one) | none | none | t0 + `start` / `stop` quanta |
| Address, Write | per loser: r_k of its first byte bit differing from the winner's | t0 + 8 × P (bit 8 complete): the byte | r_9, the ACK sampling SCL rising edge: hold point and reply deadline | end of bit 9 (t0 + 9 × P) |
| Read | r_9 if the controllers' `ack` differ | t0 + `sda_hold` (the target drives bit 1) | hold point and latest data supply r_1 (first sampling edge) | end of bit 9 (t0 + 9 × P) |
| Different kinds among tied owners; a misplaced first step (rule 5) | none | none | none | `BusError` one quantum after t0 (greatest quantum among the steps' timings), then `idle` |

The hold points are the only reply deadlines with a timer (they check SCL). Every reply is classified by its time
stamp when contributed (common bus behavior B3).

## Rules
1. A bus step runs at the sender's actual timing: t_SCL = t_SYNC1 + t_SYNC2 + [(SCLH+1) + (SCLL+1)] × (PRESC+1)
   × t_I2CCLK [RM0456 r7 §65.4.9 p.2709], so the quantum is t_I2CCLK, not t_PRESC. A target's ACK or data is its
   own `Reply`. Addresses are raw wire bytes (10-bit addressing is the header byte as `Address` plus the low byte
   as `Write`), so arbitration stays bitwise.
2. The I2C net delivers every `request` and `end` to every party, the sender included. Targets filter addresses
   themselves.
   - Address and Write: the targets get the received byte after bit 8 and decide ACK or NACK with their state at
     that time. Replies count until r_9, the SCL rising edge of the ACK bit where the controller samples the ACK
     (common bus behavior B3); while SCL is held there, they count until the release notification (rule 4).
     `end` follows at the end of bit 9.
   - Read: the targets are asked at the start of the byte (`sda_hold` after SCL fell: a target must drive bit 1).
     The data is sampled bit by bit on the pin view, so the latest time a target can supply the byte is the first
     sampling edge r_1. Later data replies are ignored and written to the trace as a violation.
   - Over a step's replies: no ACK reply is a NACK; no target data gives `Sampled { driven: None, idle }`; several
     targets sending data give the bytes AND-ed and a conflict in the trace; any ACK wins.
3. The net computes the duration from `timing`: Start `start`, Stop `stop`, byte steps 9 × (low + high) quanta,
   plus holds.
4. Stretching (common bus behavior B6): a party holds SCL by driving it `Strong(Low)` on the `scl` pin. SCL is
   held when it resolves Low over the parties' drives; drivers in GPIO mode count, and the net's own pattern does
   not. The I2C net observes the `scl` pin net and checks it at the hold points, the SCL rising edges at which a
   target can stretch: r_9 for Address and Write (the ACK bit), r_1 for Read (the first sampling edge).
   - If SCL is held there, the net pauses (SCL stays low) until it is notified of the release. Replies emitted up
     to that notification count: a target supplies its data and releases SCL in one reaction.
   - The high phase of the bit starts at the release, and `end` follows `high` quanta after it (Address and
     Write) or `high` quanta plus 8 SCL periods after it (Read).
   - A target that holds SCL at another time is seen at the next hold point. Stretching is modeled at the hold
     points; the total duration is equal, and the position within the byte is not visible to firmware.
5. Arbitration and ownership (common bus behavior B2 and B4). Only the starts collected in the same instant
   compete.
   - Equal steps are the same transfer (timing excluded). Among them the step carries the timing of the longest
     step (remaining ties: the greatest `SclTiming`), never depending on party order. The step lasts the longest
     duration of the competing timings (clock synchronization).
   - Steps of the same kind with different bits are decided bitwise at the first differing bit, at its SCL rising
     edge (Address and Write: the byte, MSB first; Read: the controllers' ACK bit 9). The party sending 0 wins:
     a controller detects an arbitration loss when it sends High on SDA and samples Low on the SCL rising edge
     [RM0456 r7 §65.4.17 p.2735].
   - Each loser receives `lost` at that time point (ARLO, a controller behavior) and is no owner any more. A
     controller model that receives `lost` for its Start step treats it as bus busy, not as an arbitration loss:
     on STM32, START stays pending until `idle` and ARLO is not set (RM0456 I2C_CR2.START p.2743). Parties not
     involved in a transfer do not flag BERR on a `BusError` `end` (RM0456 §65.4.17 p.2735). A loser can be
     addressed as a target: it receives the `request` like every party. With several losers, each receives `lost`
     at the SCL rising edge of its own first bit that differs from the winner's (where it sends High and samples
     Low).
   - Steps of different kinds in one instant (possible only among tied owners) are not modeled (rule 7). The
     step resolves as `BusError` one quantum (the greatest quantum among their timings) after the start instant,
     then `idle`, with an error in the trace.
   - On an idle bus only `Start` steps compete; a step of another kind made there is misplaced. If no `Start` was
     collected in that instant, the bus resolves as `BusError` one quantum (the greatest among them) after it,
     then `idle`, and is busy without a step in flight until then (common bus behavior B4). Otherwise the
     misplaced steps do not compete: they are ignored, with a bus error in the trace.
   - Controllers with equal steps stay owners (a tie) and emit their next steps in one instant, so they compete
     again. An owner whose step comes in a later instant than another owner's finds the shared step in flight:
     the net ignores it, with a bus error in the trace.
   - A non-owner's `Start` step from the instant after another controller's Start step started, through the
     instant of that step's `end`, loses arbitration, because the starter cannot yet see the bus busy: `lost` at
     the next quantum boundary of the Start step's timing after the start instant (t0 + n × quantum), with no error
     trace. It retries at `idle`.
   - Any other step by a non-owner while a step is in flight (from its start instant), on an owned bus between
     steps, or in the abort tail is ignored, with a bus error in the trace.
   - The bus stays owned between steps. At the `end` of a Stop or `BusError` the net delivers `idle` at once (no
     gap), and controllers that want the bus start in reaction to `idle`.
6. Abort (common bus behavior B8): a controller that is reset, disabled, or powered off while it owns the bus
   emits `Abort`. The net cuts the pattern in the abort instant. The step in flight, or the owned bus between
   steps, resolves as `BusError` at the step's next SCL rising edge after the abort instant, then `idle`. An SCL
   rising edge in the abort instant counts as sampled. For condition steps, paused steps, and an owned bus
   between steps, the `BusError` comes one quantum after the abort. `end` is an event of that instant after its
   timers, and the parties apply it in that instant (their value outputs commit at its end).
7. The interface does not model two cases for tied controllers. First, clock synchronization when their firmware
   supplies the next step at different times: on silicon the bus waits for the slower one, here the late owner
   gets a bus error (rule 5). Second, an abort by one tied owner: on silicon the other continues, here the step
   becomes `BusError` for both. Ties need identical steps from several controllers, which is rare outside tests.
8. A store-and-forward bridge (an I2C mux or buffer component) receives the `request` at its request time point
   and runs the step on the bus behind it only then. It holds SCL on the front bus at the hold point until the
   back bus's `end`.
9. The following are party behavior, not interface: TIMEOUT and SMBus timeouts (measured while SCL is held),
   speed mismatch, bus free time before a new Start, NOSTRETCH under- and overrun, 10-bit address decoding, PEC
   (packet error checking), and input filters (analog and digital).
10. Partners can inject errors: NACKs, wrong data, long stretches, misplaced Start and Stop (resolved as
    `BusError`), and competing Starts.

## Pin view
The I2C net drives the pin nets of SDA and SCL (start and stop conditions, data and ACK bits, the SCL clock) with
open-drain `PinPattern`s in the step's quantum from the start instant. The pattern covers the steps collected so
far; the ACK bit and the read data start at the instant their reply is collected. While a step is held, the
pattern is cut at the hold point (SCL low; the holding party's own drive keeps it low) and continues at the
release. An abort cuts it. See [Pin interface](../../../docs/reference/interfaces/pin.md) for "Pin view of bus interfaces". GPIO input reads, EXTI
(external interrupt), analog readers, and observers on those pins see the real bits. The pin view is one
direction: partners still communicate through this interface.

## Example
The sketch shows the shape of a controller and a target; it is not compiled.
```rust
// U585 I2C as controller
self.i2c_drive.push(BusDrive::Start(Step { kind: StepKind::Write { byte }, timing: self.scl_timing() }));  // TIMINGR
#[on(i2c)]
fn i2c_delivered(&mut self, fx: &mut Effects, items: &[I2cDelivery]) {
    for item in items {
        match item {
            I2cDelivery::Lost => { /* ARLO, switch to target mode */ }
            I2cDelivery::End(r) => { /* NACKF, TXIS, next step */ }
            _ => {}
        }
    }
}
// EEPROM as target
#[on(i2c)]
fn i2c_delivered(&mut self, fx: &mut Effects, items: &[I2cDelivery]) {
    for item in items {
        match item {
            I2cDelivery::Request(Request::Address { byte }) if self.filter.matches(*byte) => {
                self.i2c_drive.push(BusDrive::Reply(Reply::Ack(!*self.busy)))
            }
            I2cDelivery::Request(Request::Read) if *self.addressed => {
                self.i2c_drive.push(BusDrive::Reply(Reply::Data(self.next_byte())))
            }
            _ => {}
        }
    }
}
```

## Limits
The interface has no stuck-SDA bus recovery (an adapter), no SMBus alert (a regular pin wired on the board), no
bit-level view (an adapter on pin nets), and no High-speed mode at 3.4 MHz (the U585 does not have it).

## Next steps
- [Pin interface](../../../docs/reference/interfaces/pin.md): the `scl` pin and the pin view.
- [Interface reference](README.md): the other interfaces.
