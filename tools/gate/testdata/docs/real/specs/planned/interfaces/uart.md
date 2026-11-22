# UART interface

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`
Read first: [bus behavior](../bus-behavior.md), [interface nets](../interface-nets.md),
[UART value types](../../../docs/reference/interfaces/uart.md)

The UART (universal asynchronous receiver-transmitter) interface connects two parties with a serial line at
character level. This page defines the nets and the bundle that carry the value types, and the time points and
rules of the nets. The value types (`Format`, `Symbol`, `Truncated`, `UartDrive`, `Ready`, and `decode`) are
built in `sim-iface` and described in [UART value types](../../../docs/reference/interfaces/uart.md). The nets
(`UartLineNet`, `UartFlowNet`) and the `Uart` bundle are not in the code.

## Before you start
- [Bus behavior](../bus-behavior.md): the common bus behavior (B1 to B10) that the rules below refer to.
- [Interface nets](../interface-nets.md#instants-and-time-points): the `Net` trait and the time points.
- [Pin interface](../../../docs/reference/interfaces/pin.md): the pin view that the nets drive.

## Nets and bundle
Two nets carry the interface, both with at most two parties (`MAX_PARTIES` = 2):
- The **line net** (`UartLineNet`) is a stream bus net. The characters of each party form that party's own
  direction, so the line is full duplex. Per direction it holds the character in flight (its start and duration),
  the abort state and its time point, and the runs of the pin view; it also holds the line pin nets it observes.
- The **flow-control net** (`UartFlowNet`) is a crossed state net: each party's `cts` is the other party's `rts`.

```text
  party A                                                                    party B
 ┌───────────────┐   drive ───────────► ┌──────────────────┐ ───► start, end ┌───────────────┐
 │ bundle Uart   │ ◄── start, end ───── │ line net         │ ◄─── drive ──── │ bundle Uart   │
 │               │                      └──────────────────┘                 │               │
 │               │   rts ─────────────► ┌──────────────────┐ ───► cts        │               │
 │               │ ◄───────── cts ───── │ flow-control net │ ◄─── rts ────── │               │
 └───────────────┘                      └──────────────────┘                 └───────────────┘
```

```rust
pub enum UartDelivery { Start(Symbol), End(Truncated) }            // UartLineNet::Delivery
pub struct UartLineNet { /* per channel: the character in flight (start, duration), abort state and time
                            point, pin-view runs; observed line pin nets */ }
pub struct UartFlowNet;      // state net: Contribution = Ready (`rts`), Delivery = Ready (`cts`)

#[interface(nets = (UartLineNet, UartFlowNet))]
pub struct Uart {                    // the same bundle on both parties
    #[out(Event)] drive: UartDrive,  // Start(Symbol): a character starts now; Abort: sender reset or disabled
    #[in(Event)]  start: Symbol,     // the partner's character at its start-bit middle (t0 + half a bit)
    #[in(Event)]  end:   Truncated,  // only after the partner aborted the character in flight
    #[out(State)] rts: Ready,        // "I am ready to receive" (logical meaning)
    #[in(State)]  cts: Ready,        // the partner's `rts`; Ready(false) while no partner is connected
}
```

## Time points
Per channel, a character starts in the instant its `Start` is contributed (t0). Bit k (0 is the start bit, then
the data bits, the parity bit, and the stop bits) has its middle, the sampling point of a receiver with the
sender's settings, at t0 + (k + 1/2) × `bit_time`.

```text
 t0        t0 + 1/2 bit               t0 + duration
 │ start bit │ d0 │ d1 │ ... │ parity │ stop │
 ▼           ▼                                ▼
 sender      `start` to the partner           the character is complete:
 contributes (receiver validates              the net delivers nothing here
 `Start`     the start bit)
```

- `start` is delivered at the start-bit middle t0 + 1/2 × `bit_time`. Silicon validates the start bit there: the
  falling edge only arms the receiver, and a start bit that is no longer Low at its middle is rejected as noise.
  The receiver computes its sampling points from t0 = now − 1/2 × `bit_time` and completes at the end of the
  character. The half bit is half of the symbol's bit time, that is, of the sender's. GPIO and EXTI (external
  interrupt) readers on the receive pin see the falling edge at t0 through the pin view. After an abort before the
  start-bit middle, `start` is also delivered when the line is Low there (rule 3).
- The abort time point is the first bit middle after the abort instant (rule 3).
- No timer runs at the end of a complete character; the net delivers nothing there.

## Rules
1. The line net delivers a character to the partner, not to the sender, through `start` at its start-bit middle
   (see [common bus behavior](../bus-behavior.md) B1 and [Stream nets](../bus-behavior.md#stream-nets)). The duration
   follows from its settings (`Symbol::duration`). Receivers model the course of reception themselves from
   t0 = now − 1/2 bit: the busy flag, the wake-up on the start bit, the data at their sampling points, the
   completion at the end, and the abort when disabled or reconfigured mid-character. A receiver that reacts to
   the falling edge itself (EXTI, wake-up from Stop mode on the receive pin) sees it at t0 through the pin view.
2. Flow control uses RTS (request to send) and CTS (clear to send) as logical ready states. The flow-control net
   delivers each side's `cts` as the other side's `rts`; the pins carry the electrical polarity. Without a
   partner, `cts` is `Ready(false)`: not clear to send. RM0456 r7 §66.5.21 p.2800 transmits with CTSE = 1 only
   while the CTS input is deasserted (tied low) and gives no unconnected value. An open active-low input with a
   pull-up, the common board convention, reads as not clear. A partner without flow control drives
   `rts = Ready(true)`.
3. Abort: a sender that is reset, disabled, or powered off mid-character emits `Abort`. The net ignores an abort
   without a character in flight, without a trace. Otherwise it cuts the pattern in the abort instant (the pin net
   resolves the cut and the line's idle drive in that instant) and delivers `end` with
   `Truncated { bits_sent, line }` to the partner at the abort time point:
   - `bits_sent` is the number of bits whose middle lies at or before the abort instant. A middle in the abort
     instant counts as sampled.
   - `line` is the resolved level of the line's pin at that time point, so pulls and other drivers count. With no
     routed pin it is High (idle).
   - `end` is an event of that instant after its timers, so the receiver's own sampling timer of that middle has
     already fired. The receiver applies `end` in that instant, before its state outputs commit, so a bit sampled
     from the cut part is never visible.
   - An abort at or after the middle of the first stop bit truncates nothing: the character is complete and no
     `end` follows.
   - An abort in a later instant than the start but before the start-bit middle: at the start-bit middle the net
     samples the line. If it is Low, the net delivers `start` and then `end` with
     `Truncated { bits_sent: 0, line: Low }`, both in that instant, and the receiver reports a framing error or a
     break through `decode`. If it is High, the net delivers neither, because silicon rejects the start bit. The
     pin view shows the cut start bit.
   - The receiver completes a truncated character with `decode`: a wrong byte, a parity or framing error, or a
     break, depending on the board (a pull-up gives High; a line pulled Low gives a framing error or a break).
4. A second `Start` before the end of the sender's own character in flight (start plus duration; a start exactly
   at the end is accepted), or in the instant of the sender's own `Abort`, is a sender violation: the net
   ignores it and writes an error to the trace. An `Abort` after the sender's own `Start` in the same instant
   withdraws the start: no `start`, no `end`, no trace (see
   [common bus behavior](../bus-behavior.md) B2 and [Stream nets](../bus-behavior.md#stream-nets)).

## Pin view
The line net drives the pin nets of the transmit and receive lines (start bit, data bits, parity bit, stop bits,
and breaks) with a `PinPattern` at the character's start instant t0 (`drive_pin`). The runs have the sender's
`bit_time`. The flow-control net drives the RTS and CTS pins with the `rts` levels. GPIO input reads, EXTI (also
on the start bit), analog readers, and observers on those pins see the real bits. The pin view is one direction:
partners still communicate through this interface. See [Pin interface](../../../docs/reference/interfaces/pin.md) for "Pin view of bus
interfaces".

## Example
The sketch shows the shape of a UART party; it is not compiled.
```rust,ignore
self.line_drive.emit(BusDrive::Start(Symbol::char(byte, self.actual_format())));   // character starts now
#[on(self.line_start)] fn line_start(&mut self, req: &InputRequest<Symbol>) {
    /* s = req.value(); t0 = now - 1/2 bit: busy, rx_done timer at t0 + s.duration() */ }
#[on(self.line_end)] fn line_end(&mut self, req: &InputRequest<Truncated>) {
    /* t = req.value(); receiving: decode(&sym, &fmt, Some(t)) */ }
#[output] fn line_rts(&self) -> Ready { Ready(self.rx_fifo.has_space()) }     // state output computed from state
// cts: state input held in an `Input<Ready>` field, optional #[on(self.cts)] reaction
```

## Limits
The interface has no bits or edges (a bit-banged UART is an adapter on pin nets), no synchronous mode (that
belongs to SPI), no multi-drop RS-485 or single-wire half duplex (hub or adapter components; the RS-485 driver
enable is a pin signal), and no modem lines (a user-defined extension).

## Next steps
- [UART value types](../../../docs/reference/interfaces/uart.md): the built part.
- [Pin interface](../../../docs/reference/interfaces/pin.md): the pin view and the line levels.
- [Interface reference](README.md): the other planned interfaces.
