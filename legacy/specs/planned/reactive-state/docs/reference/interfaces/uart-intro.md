Replaces the introduction paragraph of docs/reference/interfaces/uart.md (below its title) in phase 3 of the planned
design `A-reactive-state`; the publishing phase rewrites the link to its published location and drops this line.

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
the [planned UART interface](../../../../interfaces/uart.md).
