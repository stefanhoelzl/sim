# Bus interface protocols

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-periph`, `sim-periph-stm32`
Read first: [bus behavior](bus-behavior.md), [interface nets](interface-nets.md)

The design decisions behind the I2C, SPI, USB, Ethernet (with MDIO), and CAN interfaces. Each interface is a net that
follows [bus behavior](bus-behavior.md), and its definition is the signed-off spec in
`docs/reference/interfaces/`: [I2C](interfaces/i2c.md),
[SPI](interfaces/spi.md), [USB](interfaces/usb.md),
[Ethernet and MDIO](interfaces/ethernet.md), and [CAN](interfaces/can.md).
This file keeps the level, the structure, and the time points of each, and the alternatives that were rejected. The
analog interface is in [analog values](analog-waveform.md).

```text
 interface   parties   level              request / replies until / end
 I2C         any       byte step          after bit 8 / ACK sample edge / bit 9 end
 SPI         any       frame              1/4 bit / first SCK edge / frame end
 USB         2         transaction        data packet end / handshake time / transaction end
 Ethernet    2         frame (stream)     - / - / frame end
 MDIO        any       frame              after register address / turnaround end / frame end
 CAN         any       frame              after CRC / ACK slot end / after EOF
```

## Concepts
- Reply deadline: the time point until which a reply counts; see [bus behavior](bus-behavior.md) (B3).
- Pin view: the bit pattern that a bus net drives on the pin nets of its lines; see
  [interface nets](interface-nets.md#concepts).
- Tied owners: parties whose start is the same transfer as the winner's (I2C, CAN).

## How it works
### I2C
- Level: bus events (start and repeated start, address and R/W, write byte, read request, ACK or NACK, data, stop),
  timed at the sender's actual SCL timing. A target's ACK or data is its own reply event, and clock stretching means
  the reply arrives later.
- Structure: the bus is a net with `MAX_PARTIES` = any. Every party contributes events (`drive`), and the net delivers
  `request`, `lost`, `end`, and `idle`. Targets filter addresses themselves (a framework helper serves fixed
  addresses). The bus is wired-AND: any ACK wins, data is AND-ed, and more than one data sender is a conflict in the
  trace. A party has one interface, and its controller or target role changes at run time. Sniffers are taps.
- SCL is a regular Pin in the I2C bundle (open drain and pull-up). Stretching drives it `Strong(Low)`, and a held line
  resolves Low. GPIO-mode drivers on SCL are seen by the I2C parties. The SCL pin shows the full clock as a
  run-length pin view, wired-AND with holds.
- A `Step` carries `SclTiming` (the quantum t_I2CCLK, SCL low and high, and condition times, in quanta). The net
  computes the durations and the reply points, and it holds while SCL is held, observing the SCL pin net. A missing
  reply is `Sampled<u8>` with the net's idle level (0xFF by default). `Abort` gives `BusError`.
- Time points: an Address or Write step reaches the targets after bit 8, and they decide the ACK then. Replies count
  until r_9, the SCL rising edge at which the ACK is sampled, and `end` follows at t0 + 9 periods. For a Read step the
  targets are asked `sda_hold` after the byte start, and the data is due at the first sampling edge. Holds are
  checked at those SCL rising edges (r_9 and r_1), and the high phase starts at the release.
- Arbitration: only starts in the same instant compete. Resolution is bitwise (the party sending 0 wins) at the SCL
  rising edge of the first differing bit, and each loser receives `lost` at its own first differing bit (the
  controller reports ARLO). The loser may be addressed as a target. Competing steps last the longer duration. Pending
  controllers start at `idle`.
- A non-owner's Start during another controller's Start step, through its `end` instant, gets `lost` at the next
  quantum boundary without an error trace and retries at `idle`.
- A non-Start first step on an idle bus is misplaced: `BusError` one quantum later. Mixed step kinds among tied owners
  give `BusError` one quantum after t0. Ties, owners, and ARLO go by step kind and resolved data, not by timing.
- Not modeled: clock synchronization of tied controllers whose firmware supplies the next step at different times
  (the late owner gets a bus error), and an abort by one tied owner (`BusError` for both). Stuck-SDA bus recovery is
  deferred (an adapter later). TIMEOUT and speed mismatch are party behavior.

### SPI
- Level: a frame exchange. The controller's frame is a `mosi` word plus its format (4 to 32 bits, CPOL and CPHA, bit
  order, protocol `Motorola` or `Ti`, and `bit_time: BitTime`). `mosi: Option<u32>` is `None` when the controller does
  not drive the data line (half-duplex or 3-wire receive, RXONLY). Dual, Quad, and Octo are deferred with Octo and
  Quad SPI memory.
- Structure: the net delivers frames to all parties. Chip selects are regular Pins wired on the board, not part of the
  SPI bundle, so a GPIO chip select needs no special case, and chip-select edges are Pin reactions. A target replies
  only while selected. Several replies are contention: AND, and an error in the trace. The U585 as a target uses an
  NSS Pin or the internal SSI (target behavior).
- Time points: `request` at t0 plus a quarter bit, where contention among same-instant starts is decided and the chip
  select of the start instant is settled. The MISO reply is due at the first SCK edge t0 + h, for both CPHA modes,
  classified by time stamp. `end` follows at the frame end.
- MISO is `Sampled<u32>` with the board's idle level. No reply is a floating MISO, and underrun is the target's
  behavior. Later replies are ignored, with a violation in the trace. The MISO pin view runs from the reply instant.
- Two controllers give `Resolved::Contention`: in the same instant there is no `request`, and during a frame the
  frame in flight is corrupted. `Abort` gives `Resolved::Truncated` (a partial word) at the next sampling edge.
- A format mismatch is receiver behavior (a shared `decode` helper). CRC (an extra frame), inter-frame gaps, the NSS
  pulse, and MODF (NSS Pin) need no interface change.

### USB
- Level: a transaction. The host's transaction (Setup, Out, In with the host's handshake, SOF every 1 ms in
  simulated time, Reset, Suspend, Resume) reaches the device, which replies with a handshake or with data and a
  toggle for In. The resolved transaction goes to both at its end. The net computes the duration from the link speed
  (bytes times bit time plus a fixed overhead; bit stuffing is not modeled). No reply is a timeout, and the host
  retries on its own. Data carries `crc_ok`, and `Payload` is `Arc<[u8]>`. Error injection covers NAK, STALL, no
  reply, a wrong toggle, and a bad CRC.
- Structure: a 2-party bus net. A USB link is point-to-point (one host side, one device side). The role is the
  party's run-time state (OTG switches by FORCEHST and FORCEDEVMD, or by the ID pin), and two hosts or two devices
  active at once is an error in the trace. A party has one `Usb` port. Starts from a party that is not the host are
  ignored. Toggles are visible in the resolved transaction, and a toggle mismatch is party state.
- Roles and attach are a state net (`role` to `link`): connect, disconnect, and remote wakeup are state drives. The ID
  pin and VBUS are pin nets.
- Time points: the device gets token and data at the end of the data packet (for In, the token at its end), and
  replies until the handshake time after the turnaround. `end` follows at the end of the transaction. Bus states
  reach the device one bit time after their start. `BusError::Aborted` follows one bit time after an abort or a link
  change. The reply needs no timer, because it is classified by time stamp. Unplug is the endpoint's `Abort` and
  `role = Off` in the unplug instant.
- Hubs are later components (an upstream device port, downstream host ports, a status endpoint). A hub is a
  store-and-forward bridge that NAKs and answers the retry. Not included: low-speed preamble behind full-speed hubs,
  OTG HNP and SRP, and USB-C PD (deferred).

### Ethernet and MDIO
- Frames: a 2-party stream net, full duplex. A frame (destination MAC to payload, and `fcs_ok`) reaches the peer at
  its end. The duration is preamble plus frame plus FCS at the link's bit time. There is no reply and no
  back-pressure. Spacing (IFG), size limits, and drops are party behavior. `Abort` delivers the truncated frame with
  `fcs_ok: false` one bit time after the abort or a link change. Half-duplex collisions are not modeled. Switches are
  components. The media has no pin view, and PHY LEDs are regular pins.
- Link: a state net. Each side offers `Abilities`, and the link resolves the highest common mode or `Down` (no
  partner, or no common mode). Plugging and unplugging a cable is attach and detach of the partner. Frames on a `Down`
  link are dropped, and a link change aborts the frame in flight.
- MDIO: its own bundle `Mdio` in the Ethernet spec and a bus net shaped like I2C, for Clause 22 and Clause 45. The
  duration is 64 or 32 bits times the MDC period. `request` reaches the PHY after the register address bits, and
  contention among same-instant starts is decided there. The read data is `Sampled<u16>` (idle 0xFFFF), due at the
  end of the turnaround. `end` follows at the frame end. The net samples at the MDC rising edge in the middle of each
  bit. Several replies are AND-ed with an error in the trace. Several starts in one instant give
  `MdioResolved::Contention`, and `Abort` gives `MdioResolved::Aborted` at the next MDC rising edge. The pin view
  carries MDC and MDIO as full bits. PHY registers and their coupling to `offer` and `link` are PHY behavior.

### CAN, including CAN FD
- Level: a multi-party bus carrying frames with their bit timing. `BitTiming` uses `BitTime`. The duration is exact,
  including stuff bits (deterministic from the content), at the nominal rate and, with BRS, the data rate, followed
  by 3 bits of intermission. The pin view carries full bits. Error counters, bus-off, filters, FIFOs, and wrong bit
  rates are node behavior.
- Arbitration: only frames started in the same instant compete. The comparison runs over ID, then the RTR, IDE, and
  FDF bits, MSB first, dominant wins. The winner is decided at the end of the arbitration key, and each loser
  receives `lost` at its own first differing bit. Pending nodes start at `idle` (end plus the 3 bits of
  intermission). A start after the frame's start instant through the `sof` instant gets `lost` at the next bit
  boundary, without an error trace.
- Time points: `sof` at the end of the SOF bit (the bus is busy). Receivers get the frame after the CRC (`request`)
  and reply `Ack` or `ErrorFlag` until the end of the ACK slot. `end` follows after EOF, and `idle` after the
  intermission.
- An arbitration tie with different frame contents resolves as `Error` without a `request` (order-independent).
  Identical frames with different bit timings are one frame (the same transfer by content, as in I2C), delivered with
  the greatest timing, because real nodes tolerate clock differences. `Abort` gives `Error`. The `Error` is anchored
  at the end of the ACK slot, which approximates ISO 11898-1 (one bit later).

## Limits
- Reply-capable partners answer by the protocol deadline; see [time and pacing](interface-time.md#limits-of-bus-nets).
- The pin view is one direction ([interface nets](interface-nets.md#details-and-edge-cases)).

## Decisions
- I2C is a bus net with events at the sender's actual SCL timing. Why: a target's ACK and data are its own reply, and
  stretching is a late reply. Rejected: transactions (no per-byte ACK decided by the target) and wires (bit-banged
  I2C is an adapter on pin nets).
- I2C address filtering is the target's job, and the bus is point-to-multipoint. Why: targets filter addresses
  themselves; the net delivers the resolved bus to all parties. Rejected: address filtering in the bus, and
  point-to-point.
- Multi-controller I2C is supported. Why: arbitration runs in the net and each controller detects its own loss.
  Rejected: no multi-master.
- SPI is a frame exchange with chip selects as board-wired Pins. Why: a GPIO chip select needs no special case.
  Rejected: transactions, wires (bit-banged SPI is an adapter on pin nets), a select index in the interface, and
  point-to-point.
- USB is a transaction net, point-to-point, with roles as run-time state. Why: OTG parties switch role at run time.
- A hub is a store-and-forward component. Why: a net cannot pass bits it has not been delivered.
- MDIO is included in the Ethernet spec. Why: it was included instead of deferred.
- A late start into a busy bus is a lost arbitration. Why: see [bus behavior](bus-behavior.md#decisions).
- The CAN error is anchored at the end of the ACK slot. Why: the net anchors the error at the end of
  the ACK slot, an approximation; ISO 11898-1 puts it one bit later.
