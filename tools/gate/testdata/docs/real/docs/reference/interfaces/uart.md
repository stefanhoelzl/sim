# UART value types

The UART (universal asynchronous receiver-transmitter) interface connects two parties with a serial line at
character level: the microcontroller's USART or LPUART and its partner, such as a terminal bridge, a modem or GPS
chip, or a second board. This page covers the part that the `sim-iface` crate builds: the value types `Format`,
`Symbol`, `Truncated`, `UartDrive`, and `Ready`, and the receiver helper `decode`. A USART model sends with an
`Output<UartDrive>` field and receives through `#[on(self.input)]` reactions that take a `Symbol` and a
`Truncated`. The nets and the `Uart` bundle that carry the types are not built; they are in the
[planned UART interface](../../../specs/planned/interfaces/uart.md).

## Before you start
- [External interfaces](../../../specs/architecture/external-interfaces.md): the built types `BitTime` and
  `BusDrive` that this page uses.
- [Pin interface](pin.md): the line levels (`Level`).

## Types
```rust
pub struct Format {
    pub bit_time: BitTime,   // the actual bit time the sender produces (exact, for example 16 MHz / 139)
    pub data_bits: u8,       // 6, 7, 8, or 9 (6: STM32 M = 10 with parity)
    pub parity: Parity,      // None | Even | Odd
    pub stop: StopBits,      // Half | One | OneAndHalf | Two (Half: STM32 STOP = 01)
}

pub enum Symbol {
    Char {
        data: u16,                // data bits as sent
        parity_bit: Option<bool>, // parity bit as sent (None if the format has no parity)
        stop_ok: bool,            // false: broken stop bit (error injection)
        format: Format,           // the sender's settings for exactly this character
    },
    Break { bits: u32, bit_time: BitTime },   // line held Low for `bits` bit times of the sender
}
impl Symbol {
    pub fn char(data: u16, format: Format) -> Self;  // a correct character: data cut to the data bits
    pub fn duration(&self) -> SimDuration;           // (1 + data + parity + stop) x bit time, exact
}

pub struct Truncated {       // the sender aborted a character in flight
    pub bits_sent: u32,      // bits whose middle (sampling point) lies at or before the abort instant
    pub line: Level,         // line level after the abort, sampled by the net at the abort time point
}                            // (no routed pin: High)

pub type UartDrive = BusDrive<Symbol, core::convert::Infallible>;   // the sender's contribution
pub struct Ready(pub bool);  // logical "ready" of the flow-control lines `rts` and `cts`; default not ready
```
`Symbol::duration` rounds once (see `BitTime`). A half stop bit is exact. `Ready` is a state port kind that is
delivered on change; the electrical polarity belongs to the pins.

The receiver helper is a library function, not part of the interface. It is pure: it returns what a receiver with
the settings `rx` samples from `sent`. After an abort, the bit times from `bits_sent` on are sampled as `line`.
```rust
pub fn decode(sent: &Symbol, rx: &Format, aborted: Option<&Truncated>) -> Received;
pub enum Received {
    Char { data: u16, parity_error: bool, framing_error: bool },
    Break,
}
```
A receiver with a half stop bit samples no stop bit, so it reports neither a framing error nor a break. Data
bits beyond 16 do not fit the `u16` and read as 0.

## Rules
1. Settings travel with each character, so a settings change while a character is in flight is correct, nothing
   needs to be kept in sync, and error injection is trivial. The bit time is the actual one the sender's divider
   produces (an exact `BitTime`), not the nominal one.
2. Handling a mismatch is receiver behavior, not interface. Each receiver judges the sender's settings against
   its own with its own tolerance (STM32: reference manual tables, roughly 3 to 4.5 %; the peripheral spec cites
   the exact values). Beyond the tolerance the receiver reports a framing error, and the data is what it samples
   within that one character; resynchronization over several characters is not reproduced. `decode` implements
   this.
3. Partners can inject errors: wrong parity bits, broken stop bits, other baud rates, and breaks.
4. A receiver completes a truncated character with `decode`: a wrong byte, a parity or framing error, or a
   break, depending on the board (a pull-up gives High; a line pulled Low gives a framing error or a break).
5. `Ready` defaults to not ready, the value of an unconnected `cts` input.

## Limits
- The STM32 USART model does not represent TXINV, RXINV, and SWAP: it sends symbols unchanged and writes a trace
  warning. A transmitter with TE = 0 leaves the line idle instead of releasing the pin. A receiver never reports a
  noise error, because `Symbol` cannot express noise. `Symbol` has the implicit standard bit order (start, data
  LSB first, parity, stop), so MSBFIRST with PCE = 1 sends the parity bit after the data and warns when
  configured.

## Next steps
- [Planned UART interface](../../../specs/planned/interfaces/uart.md): the nets, the bundle, the time points,
  abort, flow control, and the pin view.
- [Pin interface](pin.md): the line levels.
- [Interface reference](README.md): the other interfaces.
