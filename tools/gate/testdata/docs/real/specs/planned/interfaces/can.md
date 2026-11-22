# CAN interface

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`
Read first: [interface nets](../interface-nets.md), [bus behavior](../bus-behavior.md)

The CAN (controller area network) interface, including CAN FD (flexible data rate), is a bus shared by any number
of nodes: the U585 FDCAN1 (through a transceiver component), other ECUs (electronic control units) and devices,
a host bridge (for example SocketCAN), test partners, and observers. This page is the contract for model authors
who write a CAN node. No crate implements the CAN net yet; this page defines its behavior.

## Before you start
- [Bus behavior](../bus-behavior.md): the common bus behavior (B1 to B10) that the rules below refer to.
- [Interface nets](../interface-nets.md#instants-and-time-points): the `Net` trait and the time points.
- [Pin interface](../../../docs/reference/interfaces/pin.md): the TX and RX pin nets that the CAN net drives.

## Types
The CAN net (`CanNet`) is a bus net that follows the common bus behavior, with any number of parties
(`MAX_PARTIES` = any).
```rust
pub enum CanId { Standard(u16), Extended(u32) }          // 11 / 29 bits
pub enum Body { Data(Payload), Remote { dlc: u8 } }       // framework Payload: 0..8 bytes classic, up to 64 FD (FD has no Remote)
pub struct Fd { pub brs: bool, pub esi: bool }            // bit rate switch, error state indicator
pub struct CanFrame { pub id: CanId, pub body: Body, pub fd: Option<Fd> }
pub struct BitTiming { pub nominal: BitTime, pub data: BitTime }   // the sender's exact bit times (data: FD with BRS)

pub struct CanStart { pub frame: CanFrame, pub timing: BitTiming } // carried by `BusDrive::Start`: a node starts a frame (SOF)
pub enum CanReply {
    Ack,                                            // a receiver acknowledges
    ErrorFlag,                                      // a node destroys the frame
}

pub enum Resolved {
    Frame { frame: CanFrame, timing: BitTiming, acked: bool },   // the arbitration winner's frame at its end
    Error,                                                       // error frame: no node takes the frame
}                                                                // (also after a tie of different contents, rule 2)

pub type CanDrive = BusDrive<CanStart, CanReply>;                // CanNet::Contribution
pub enum CanDelivery { Sof, Lost, Request(CanStart), End(Resolved), Idle }   // CanNet::Delivery
pub struct CanNet { /* bus state, collected starts, frame in flight (owners, time points, replies),
                       pin-view runs */ }

#[interface(net = CanNet)]
pub struct Can {
    #[out(Event)] drive:   CanDrive,      // Start(CanStart) | Reply(CanReply) | Abort
    #[in(Event)]  sof:     Strobe,        // end of the SOF bit, to all nodes: the bus is busy
    #[in(Event)]  lost:    Strobe,        // to each sender that lost, at its first differing bit (or late, rule 2)
    #[in(Event)]  request: CanStart,      // the winning frame after its CRC, once, to all nodes (receivers ACK)
    #[in(Event)]  end:     Resolved,      // the resolved frame (or error) after its EOF, to all nodes
    #[in(Event)]  idle:    Strobe,        // bus idle: end + 3 bits intermission
}
```

## Time points
A frame starts in the instant its `Start` is contributed (t0, SOF, start of frame). Its bit positions follow the
frame bits with stuff bits, computed from the winner's frame and timing. The arbitration and control phase run at
`nominal`, the data phase runs at `data` when `brs` is set, and the CRC delimiter, ACK, and EOF run at `nominal`.

```text
 t0        +1 bit      key end        CRC end        ACK slot end         EOF end        +3 bits
 │ SOF │ arbitration key │ control, data │ CRC │ ACK │ EOF (ack delim + 7) │ intermission │
 │     │                 │               │     │     │                     │              │
 start │ lost (per loser)                request       reply deadline       end            idle
       sof                (winner fixed)  (frame)      (no timer)           (Frame/Error)
```

- t0 + 1 nominal bit (end of SOF): `sof` to all nodes.
- At the end of each loser's first arbitration-key bit that differs from the winner's (where it sends recessive
  and sees dominant): `lost` to that loser.
- End of the arbitration key (the identifier with the RTR, IDE, and FDF bits, rule 2): the winner's position is
  fixed here. The net computes the arbitration over the starts collected in t0 at its first timer (`sof`), and
  each loser gets `lost` at its own first differing bit.
- End of the CRC sequence: `request` (the frame) to all nodes; receivers reply `Ack` or `ErrorFlag`.
- End of the ACK slot (CRC delimiter plus ACK slot after the CRC): the reply deadline. The frame is acknowledged
  or becomes `Error`. There is no timer: the net classifies replies by their time stamp (common bus behavior
  B3), and the first counting `ErrorFlag` re-arms the `end` timer to the error time.
- End of EOF (ACK delimiter plus 7 bits): `end` with `Frame`. For `Error`, `end` comes after the error flag plus
  delimiter from the end of the ACK slot (rule 3; this is an approximation: per ISO 11898-1 the error flag after
  a CRC error starts at the bit after the ACK delimiter, one bit later). Then `idle` follows after 3 nominal
  bits of intermission.
- A start into the busy bus that the starter cannot yet see (rule 2): `lost` at the frame's first bit boundary
  after the start instant (`sof` for a start during the SOF bit).

## Rules
1. The interface carries frames. The CAN net delivers the bus-busy notice at the end of SOF (`sof`), the
   arbitration loss at the loser's first differing bit (`lost`), the winning frame after its CRC (`request`,
   once), and the result after its EOF (`end`), to all nodes including the sender (`lost` goes to the losers
   only).
2. Arbitration (common bus behavior B2 and B4): only frames started in the same instant compete, and there is no
   joining after another node's SOF. Nodes with pending frames start in reaction to `idle` (in the same instant
   they compete) or at once on an idle bus.
   - The net arbitrates bitwise over the arbitration key (the identifier with the RTR, IDE, and FDF bits), MSB
     first. Dominant (0) wins; the values decide, not the party order. The net computes the arbitration at its
     first timer after t0 (`sof`, over the starts collected in t0). Only the `lost` deliveries go to each loser's
     own first differing bit, and the winner's `request` follows the decided time point (after its CRC).
   - Each loser receives `lost` at the end of its own first key bit that differs from the winner's (as in I2C and
     the arbitration helper), becomes a receiver (it gets `request` and `end` like every node), and retries at the
     next `idle` (node behavior).
   - Frames with identical content are the same transfer (timing excluded): one frame with several senders
     (owners), delivered with the greatest `BitTiming` (`nominal`, then `data`; as in I2C). Real nodes tolerate
     clock differences within the bit-timing tolerance; a receiver outside it sends `ErrorFlag` (rule 4).
   - A tie with different contents (same arbitration bits, different control or data bits) is contention, decided
     at the first differing bit (time point): no `request`, and `end` with `Error` after that bit plus error flag
     plus delimiter, then intermission and `idle`. On silicon this is a bit error of a sender. The net computes it
     from the contents only. Until `idle`, starts are ignored (common bus behavior B4).
   - A start in a later instant than the frame's start, up to and including the `sof` instant, cannot yet see
     the bus busy (B4). It loses arbitration: `lost` at the frame's first bit boundary after its start instant
     (`sof` for a start during the SOF bit), with no error trace, and the node retries at `idle`.
   - A start after the `sof` instant while a frame is in flight is ignored, with an error in the trace.
3. Acknowledge and errors: receivers get the frame after the CRC (`request`). `Ack` and `ErrorFlag` count from
   then until the end of the ACK slot (common bus behavior B3). `acked` means at least one `Ack` from a node
   other than the sender or senders. One `ErrorFlag` resolves the frame as `Error` after error flag plus
   delimiter from the end of the ACK slot (an approximation of ISO 11898-1, where the error flag starts one bit
   later, after the ACK delimiter). The sender retransmits on its own (node behavior).
4. The net computes the duration exactly from the frame bits, including stuff bits, so it is deterministic from
   the content. The arbitration and control phase run at `nominal`, and the data phase runs at `data` when `brs`
   is set (exact `BitTime`). `idle` follows `end` after 3 nominal bits of intermission. Different bit timings
   between sender and receiver are the receiver's behavior: it sends `ErrorFlag`.
5. Abort (common bus behavior B8): a sending node that is reset, disabled, or powered off mid-frame emits
   `Abort`. (Bus-off by its own error counters is node behavior and takes effect only after the frame.) The
   frame resolves as `Error` after error flag plus delimiter from the abort instant, before or after the
   `request` alike, then intermission and `idle`. An `Abort` in the start's own instant withdraws the frame
   (B2).
6. The following are node behavior, not interface: TEC and REC error counters, error passive (ESI), bus-off and
   recovery, acceptance filters, FIFOs and transmit priority, automatic retransmission settings, and timestamps.
7. Pin view: the CAN net drives TX and RX as full bits in run-length `PinPattern`s (quanta `nominal` and `data`)
   from the SOF instant. The pattern is the arbitration of the starts collected so far, and the ACK slot starts at
   the instant an `Ack` is collected. See [Pin interface](../../../docs/reference/interfaces/pin.md) for "Pin view". The transceiver (CAN_H, CAN_L,
   standby pin) is a board component between the FDCAN pins and the bus.
8. Partners can inject errors: a missing ACK, error flags, frames with wrong timing, and frames during a busy bus.

## Example
The sketch shows the shape of a node; it is not compiled.
```rust,ignore
// U585 FDCAN as node
self.can_drive.emit(BusDrive::Start(CanStart { frame: self.next_tx(), timing: self.bit_timing() }));  // at idle
#[on(self.can_sof)] fn can_sof(&mut self, _req: &InputRequest<()>) { /* bus busy: hold pending frames until idle */ }
#[on(self.can_lost)] fn can_lost(&mut self, _req: &InputRequest<()>) { /* arbitration lost: receive, retry at idle */ }
#[on(self.can_request)] fn can_request(&mut self, req: &InputRequest<CanStart>) { let s = req.value();
    if !self.sending && self.receiving(&s.timing) { self.can_drive.emit(BusDrive::Reply(CanReply::Ack)) }
}
#[on(self.can_end)] fn can_end(&mut self, req: &InputRequest<Resolved>) {
    let r = req.value(); /* TX complete / RX FIFO / error counters */
}
#[on(self.can_idle)] fn can_idle(&mut self, _req: &InputRequest<()>) {
    if self.pending_tx().is_some() { /* start the next frame now */ }
}
```

## Limits
The interface has no time-triggered CAN (the U585 FDCAN does not have it), no CAN XL, no bit-level
synchronization or sample points (the bit timing is a bit time), no physical layer (the transceiver is a board
component), and no bit-banged CAN that drives a CAN node (an adapter).

## Next steps
- [Pin interface](../../../docs/reference/interfaces/pin.md): the TX and RX pin nets.
- [I2C interface](i2c.md): the arbitration model that CAN shares.
- [Interface reference](README.md): the other interfaces.
