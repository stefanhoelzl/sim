# UART value types

The UART (universal asynchronous receiver-transmitter) interface connects two parties with a serial line at
character level: the microcontroller's universal synchronous and asynchronous receiver-transmitter (USART) or
low-power UART (LPUART) and its partner, such as a terminal bridge, a modem or a satellite navigation (GPS) chip, or
a second board. This page covers the part that the `sim-iface` crate builds: the value types `Format`,
`Symbol`, `Truncated`, `UartRx`, `UartDrive`, and `Ready`, and the receiver helper `decode`. A USART model sends
through a stream output, a `pub tx: Stream<UartDrive>` field: an action appends `BusDrive::Start(symbol)` when a
character starts and `BusDrive::Abort` when the sender stops in the middle of one. It receives through a sampled
stream input, a `pub rx: Sampled<Stream<UartRx>>` field, with an `#[on(rx)]` reaction that takes the items
delivered since the last sampling: a `UartRx::Symbol` for each character, and a `UartRx::Truncated` for one its
sender aborted. The nets and the `Uart` bundle that carry the types between the parties aren't built; they're in
the [planned UART interface](../../../specs/planned/interfaces/uart.md).

## Before you start
- [External interfaces](../../../specs/architecture/external-interfaces.md): the built types `BitTime` and
  `BusDrive` that this page uses.
- [Pin interface](pin.md): the line levels (`Level`).

## Types
```rust
use sim_iface::{BitTime, BusDrive, Format, Level, Parity, Ready, StopBits, Symbol, Truncated, UartDrive};
use sim_types::{Freq, SimDuration};

let format = Format {
    bit_time: BitTime::from_rate(Freq::new(16_000_000, 139)?), // the actual bit time the sender produces (exact)
    data_bits: 8,             // 6, 7, 8, or 9 (6: STM32 M = 10 with parity)
    parity: Parity::Even,     // None | Even | Odd
    stop: StopBits::One,      // Half | One | OneAndHalf | Two (Half: STM32 STOP = 01)
};

let char_of: fn(u16, Format) -> Symbol = Symbol::char;  // a correct character: data cut to the data bits
let duration: fn(&Symbol) -> Option<SimDuration> = Symbol::duration;
                              // (1 + data + parity + stop) x bit time, exact; None beyond the SimDuration range
let sent = char_of(0x141, format);
assert_eq!(sent, Symbol::Char {
    data: 0x41,               // data bits as sent
    parity_bit: Some(false),  // parity bit as sent (None if the format has no parity)
    stop_ok: true,            // false: broken stop bit (error injection)
    format,                   // the sender's settings for exactly this character
});
assert_eq!(duration(&sent), Some(SimDuration::from_ps(95_562_500)));   // 11 bit times
let brk = Symbol::Break { bits: 13, bit_time: format.bit_time };   // line held Low for `bits` bit times of the sender
assert_eq!(duration(&brk), format.bit_time.span(13));

let truncated = Truncated {   // the sender aborted a character in flight
    bits_sent: 4,             // bits whose middle (sampling point) lies at or before the abort instant
    line: Level::High,        // line level after the abort, sampled by the net at the abort time point
};                            // (no routed pin: High)

let drive: UartDrive = BusDrive::Start(sent);   // the sender's contribution: BusDrive<Symbol, NoReply>
assert_eq!(Ready::default(), Ready(false));     // logical "ready" of the flow-control lines `rts` and `cts`
# let _ = (truncated, drive);
# Ok::<(), sim_types::FreqError>(())
```
A UART net has no replies: `NoReply` is an empty enum that serializes, because a stream's items are snapshot
state. `Symbol::duration` rounds once (see `BitTime`). A half stop bit is exact. The electrical polarity of `Ready`
belongs to the pins.

The receiver helper is a library function, not part of the interface. It's pure: it returns what a receiver with
the settings `rx` samples from `sent`. After an `Abort`, `rx` samples the bit times from `bits_sent` on as `line`.
```rust
# use sim_iface::{BitTime, Format, Level, Parity, StopBits, Symbol, Truncated};
# use sim_types::Freq;
# let format = Format {
#     bit_time: BitTime::from_rate(Freq::new(16_000_000, 139)?),
#     data_bits: 8,
#     parity: Parity::Even,
#     stop: StopBits::One,
# };
# let sent = Symbol::char(0x41, format);
# let brk = Symbol::Break { bits: 13, bit_time: format.bit_time };
# let truncated = Truncated { bits_sent: 4, line: Level::High };
use sim_iface::Received;

let decode: fn(&Symbol, &Format, Option<&Truncated>) -> Received = sim_iface::decode;
assert_eq!(decode(&sent, &format, None), Received::Char { data: 0x41, parity_error: false, framing_error: false });
assert_eq!(decode(&brk, &format, None), Received::Break);
// Aborted after the start bit and data bits 0 to 2: the line is High from data bit 3 on.
assert_eq!(decode(&sent, &format, Some(&truncated)),
           Received::Char { data: 0xF9, parity_error: true, framing_error: false });
# Ok::<(), sim_types::FreqError>(())
```
A receiver with a half stop bit samples no stop bit, so it reports neither a framing error nor a break. Data
bits beyond 16 don't fit the `u16` and read as 0.

## Rules
1. Settings travel with each character, so a settings change while a character is in flight is correct, nothing
   needs to stay in sync, and error injection is trivial. The bit time is the actual one the sender's divider
   produces (an exact `BitTime`), not the nominal one.
2. Handling a mismatch is receiver behavior, not interface. Each receiver judges the sender's settings against
   its own with its own tolerance (STM32: reference manual tables, roughly 3 to 4.5 %; the peripheral spec cites
   the exact values). Beyond the tolerance the receiver reports a framing error, and the data is what it samples
   within that one character; resynchronization over several characters isn't reproduced. `decode` implements
   this.
3. Partners can inject errors: wrong parity bits, broken stop bits, other baud rates, and breaks.
4. A receiver completes a truncated character with `decode`: a wrong byte, a parity or framing error, or a
   break, depending on the board (a pull-up gives High; a line pulled Low gives a framing error or a break).
5. `Ready` defaults to not ready.

## Limits
- The STM32 USART model doesn't represent TXINV, RXINV, and SWAP: it sends symbols unchanged and writes a trace
  warning. A transmitter with TE = 0 leaves the line idle instead of releasing the pin. A receiver never reports a
  noise error, because `Symbol` can't express noise. `Symbol` has the implicit standard bit order (start, data
  LSB first, parity, stop), so MSBFIRST with PCE = 1 sends the parity bit after the data and warns when
  configured.

## Next steps
- [Planned UART interface](../../../specs/planned/interfaces/uart.md): the nets, the bundle, the time points,
  `Abort`, flow control, and the pin view.
- [Pin interface](pin.md): the line levels.
- [Interface reference](README.md): the other interfaces.
