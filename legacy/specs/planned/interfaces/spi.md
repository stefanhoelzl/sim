# SPI interface

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`
Read first: [interface nets](../interface-nets.md), [bus behavior](../bus-behavior.md)

The SPI (serial peripheral interface) bus has one data line per direction and is shared by a controller and any
number of targets. The parties are the microcontroller's SPI peripherals (controller or target), external chips
(flash, sensors, Ethernet controllers, displays), test partners, and observers. This page is the contract for
model authors who write an SPI party. No crate implements the SPI net yet; this page defines its behavior.

## Before you start
- [Bus behavior](../bus-behavior.md): the common bus behavior (B1 to B10) that the rules below refer to.
- [Interface nets](../interface-nets.md#instants-and-time-points): net models and the time points.
- [Pin interface](../../../docs/reference/interfaces/pin.md): chip selects are regular pins, and the net drives the pin view.

## Types
The SPI net (`SpiNet`) is a bus net that follows the common bus behavior, with any number of parties
(`MAX_PARTIES` = any).
```rust
pub enum FrameProtocol { Motorola, Ti }

pub struct FrameFormat {
    pub bits: u8,                 // 4..=32
    pub mode: SpiMode,            // CPOL/CPHA (Motorola; fixed in TI mode)
    pub lsb_first: bool,
    pub protocol: FrameProtocol,
    pub bit_time: BitTime,        // actual SCK period, exact (controller clock / prescaler)
}
impl FrameFormat { pub fn duration(&self) -> SimDuration; }   // bit_time.span(bits)

pub struct Frame { pub mosi: Option<u32>, pub format: FrameFormat }   // carried by `BusDrive::Start` (controller);
                                                                      // None: it does not drive the data line
pub struct Reply { pub miso: u32 }                                    // a target

pub enum Resolved {               // to all parties at the frame END (start + duration)
    Frame     { mosi: Option<u32>, miso: Sampled<u32>, format: FrameFormat },
    Truncated { bits: u8, mosi: Option<u32>, miso: Sampled<u32>, format: FrameFormat },  // Abort: `bits` sampled
    Contention,                                  // two controllers started in one instant / overlapping frames
}

pub type SpiDrive = BusDrive<Frame, Reply>;          // SpiNet::Contribution
pub enum SpiDelivery { Request(Frame), End(Resolved) } // SpiNet::Delivery
pub struct SpiNet { /* MISO idle level (board pull, default all ones), collected starts, frame in flight
                       (time points, replies), pin-view runs */ }

#[interface(net = SpiNet)]
pub struct Spi {
    drive:   Stream<SpiDrive>,      // Start(Frame) | Reply(Reply) | Abort
    request: Sampled<Stream<Frame>>,         // the controller's frame at t0 + 1/4 bit, to all parties (targets reply)
    end:     Sampled<Stream<Resolved>>,      // the resolved frame at its END, to all parties
}
```
The library function `decode` is a helper, not part of the interface: it returns what a receiver with its own
format samples from a frame sent with another format.

## Time points
A frame starts in the instant its `Start` is contributed (t0: the frame start as the net sees it, with chip select
already asserted by the controller) and lasts `format.duration()` = bits × `bit_time`. With h = half a bit time,
SCK (the serial clock) has its edges at t0 + j × h for j = 1 to 2 × bits. CPHA 0 samples on the odd edges, so
the data of bit 1 is valid from t0. CPHA 1 shifts on the odd edges and samples on the even edges.

```text
 t0    t0 + 1/4 bit     t0 + h (first SCK edge)                               t0 + bits x bit_time
 │         │                  │                                                      │
 start     request            reply deadline                                         end
 (CS low)  (all parties;      (replies are classified by time stamp;                 (all parties)
           contention         no timer)
           decided)
```

- **Request** at t0 + 1/4 × `bit_time` (= h/2, rounded once like `BitTime::span`): the net decides over the starts
  collected in t0 (contention, rule 4) and delivers `request` (the frame) to all parties.
- **Reply deadline** at the first SCK edge t0 + h, for both CPHA modes: MISO must be ready before the first
  edge. A CPHA 0 target presents bit 1 before the first edge, which samples it; a CPHA 1 target shifts bit 1 out
  at it. There is no timer: replies are classified by their time stamp and resolved at `end`.
- **End** at t0 + bits × `bit_time`: `end` to all parties.
- **Abort** at the next sampling edge after the abort instant (rule 7).

## Rules
1. One frame exchange per transfer, with the controller's format and actual timing. The SPI net delivers
   `request` a quarter bit after the frame start and `end` at its end. There is no ownership beyond a frame and no
   `idle`: the bus is free again right after `end`.
2. A target's `Reply` counts only between the `request` and the reply deadline. SPI has no stretching and no hold
   point. A target with nothing ready does not reply (underrun is target behavior). A later reply is ignored and
   written to the trace as a violation.
3. Frames go to all parties. Chip selects are regular pins wired on the board and are not part of the bundle; a
   target replies only while it is selected (CS edges are pin reactions). A CS change in the start instant is
   settled before `request`: the pin net delivers in that instant, and `request` comes a quarter bit later.
4. Several replies give the AND of the words and an error in the trace. SPI has no arbitration.
   - Several frames started in one instant are contention, decided at the request time point: no `request`, and
     `end` with `Contention` after the longest of their durations, with an error in the trace. Until that `end`
     the bus is busy without a frame in flight, and further starts are ignored with a trace.
   - A frame started by another party in a later instant while one is in flight corrupts the frame in flight:
     it resolves as `Contention` at its end, and both controllers see it in `end`. The second frame gets no
     `request` or `end` of its own.
   - A controller's own start while its frame is in flight is a sender violation.
5. A floating MISO has `miso.driven: None`. The controller reads `miso.read()`, the net's idle level (the pull
   declared on the board, default all ones), plus a trace warning, as for a floating pin.
6. Half-duplex and 3-wire receive, and receive-only mode, use `mosi: None`. Which pin carries the data line is
   pin routing.
7. Abort: a controller that is reset, disabled, or powered off mid-frame emits `Abort`. The net cuts the pattern
   in the abort instant and delivers `Truncated` at the next sampling edge after the abort instant. `bits` counts
   the bits whose sampling edge lies at or before the abort instant; a sampling edge in the abort instant counts
   as sampled. The partial word comes from the start and the replies; what the targets keep is target behavior.
   `end` is an event of that instant after its timers, and the parties apply it in that instant (their state
   outputs commit at its end).
   - An abort before the first sampling edge gives `bits: 0`.
   - An abort in an instant before the request's gives an `end` without `request`: the net cancels the request
     timer.
   - An abort in the start's own instant withdraws the frame: no `request` and no `end`.
8. The following are party behavior, not interface: format mismatch (`decode`), CRC (an extra frame on the wire,
   checked by the receiver), inter-frame gaps and NSS pulses, MODF (NSS is a pin), underrun and overrun, and NSS
   management of a microcontroller target (hardware pin or internal SSI).
9. Partners can inject errors: reply with wrong data or not at all, use other formats, and send overlapping
   frames.

## Pin view
The SPI net drives the pin nets of SCK, MOSI, and MISO, bit by bit with the frame's mode and bit order, with
run-length `PinPattern`s in half-bit quanta of `bit_time` from the start instant. SCK and MOSI carry the starts
collected so far, and an abort cuts them. GPIO input reads, EXTI (external interrupt), analog readers, and
observers on those pins see the real bits. See [Pin interface](../../../docs/reference/interfaces/pin.md) for "Pin view of bus interfaces".
- MISO is driven from the instant a counting reply is collected, which is between `request` and the first SCK
  edge and so before every sampling edge. With CPHA 0, bit 1 appears from that instant instead of from chip
  select. The value is the AND of the replies collected so far.
- Without a counting reply, the net leaves MISO `Released`. The pin's pulls decide, and the board declares the
  net's MISO idle level to match them.
- At every sampling edge the pin view shows the bits of `Resolved::miso`; a late reply changes neither.

The pin view is one direction: partners still communicate through this interface.

## Example
The sketch shows the shape of a controller and a target; it is not compiled.
```rust
// U585 SPI as controller
self.spi_drive.push(BusDrive::Start(Frame { mosi: Some(word), format: self.format() }));
#[on(spi)]
fn spi_delivered(&mut self, fx: &mut Effects, items: &[SpiDelivery]) {
    for item in items { if let SpiDelivery::End(r) = item { /* RXP: push miso.read(), next frame */ } }
}
// SPI flash as target (CS is its own pin pair)
#[on(spi)]
fn spi_delivered(&mut self, fx: &mut Effects, items: &[SpiDelivery]) {
    for item in items {
        if let SpiDelivery::Request(f) = item {
            if self.selected() { self.spi_drive.push(BusDrive::Reply(Reply { miso: self.next_out() })) }
        }
    }
}
```

## Limits
The interface has no Dual, Quad, or Octo SPI (a separate interface for Octo/Quad SPI memory), no bit-level view
(an adapter on pin nets), and no chip selects (pins).

## Next steps
- [Pin interface](../../../docs/reference/interfaces/pin.md): chip selects and the pin view.
- [Interface reference](README.md): the other interfaces.
