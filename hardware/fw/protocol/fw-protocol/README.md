# Bridge protocol

Crates: `fw-protocol`
Read first: [driver-module firmware](../../README.md)

`fw-protocol` holds the types of the bridge protocol, which the host and the driver-module firmware speak over the
bridge interface, and the USB identity that both sides need. This file is its crate-level text and the protocol's
reference: the transport, every op with its result, the endpoints of a stream, and the valid streams.

```text
 fw-host ──► Request { seq, ops } ──────► bulk OUT ──► fw bridge task
 fw-host ◄── Response { seq, results } ◄── bulk IN ◄───┘
```

## Concepts
- **Request**: a sequence number `seq` and at most `MAX_OPS` ops, encoded with postcard.
- **Response**: the same `seq` and one result per op, or the single result `Malformed`, encoded with postcard.
- **Op**: one typed command of a request, such as `I2cWrite` or `Stream`; the table of ops lists each one.
- **Pin**: a GPIO number from 0 to 47.
- **Endpoint**: one end of a stream, such as the arena or a state machine's TX FIFO.

## How it works
### Transport
The bridge interface has one bulk OUT and one bulk IN USB endpoint at full speed, with 64-byte packets. A request is
one bulk transfer ended by a short or zero-length packet, and so is its response; one request is in flight at a
time. A request that doesn't decode, is longer than `max_request`, or would answer more than `max_response` bytes
answers the single result `Malformed` with its reason. After the first op that fails, every later op of the request
answers `Skipped`. Before a `SessionStart`, every other op answers `NoSession`.

The ops carry typed values and no raw addresses, and every choice is an enum, not a `bool`. A `Pin`, an
`I2cAddr` (0 to 0x7F), every length (nonzero), and a DMA count (1 to 2^28 - 1: at least 1, because a zero-length
transfer may not fire `CHAIN_TO`, RP2350-E8, and below 2^28, so the count's `MODE` bits stay 0, RP2350 Datasheet r8
§12.6) bound their values, so a request with a value outside them doesn't decode. `fw-core` checks an I2C speed
(`Hz`) and a pacing timer's fraction before the op runs; the table of ops gives their results.

### Ops
| Group | Op | Result |
|---|---|---|
| session | `SessionStart { protocol }` | runs `StopAll`; the protocol version, the build ID, `arena_bytes`, `max_request`, `max_response`, the bridge channels, and the pacing timers; or `ProtocolMismatch { firmware }`, which opens no bridge session |
| | `SessionStop` | runs `StopAll` and closes the bridge session |
| | `StopAll` | aborts every bridge channel with the RP2350-E5 sequence, disables every state machine, returns every pin but the fixed pins to the [boot pad state](../../README.md#concepts), whether assigned or not, and sets I2C1 to 100 kHz |
| I2C | `I2cConfig { speed: Hz }` | rebuilds the I2C1 driver; `InvalidSpeed` outside the driver's range; I2C1 runs at 100 kHz until the first `I2cConfig` |
| | `I2cWrite { addr, bytes }`, `I2cRead { addr, len }`, `I2cWriteRead { addr, bytes, len }` | the data, or `Nack(Address \| Data)`, `ArbitrationLost`, `Aborted { source }` (any other transfer that I2C1 ends early, with the `TX_ABRT_SOURCE` bits), `Refused` (the I2C driver refused the op without using the bus), or `Timeout`; after `Aborted` or `Timeout`, I2C1 runs again at the configured speed |
| buffers | `BufWrite { offset, bytes }`, `BufRead { offset, len }` | the data; `Busy` while any bridge channel runs; `OutOfArena` past the arena's end |
| pins | `PinAssign { pins, block }` | the block's GPIOBASE; `FixedPin`, `PinTaken` for a pin another block holds, `WindowConflict`, or `BlockRunning` for a change of GPIOBASE while the block has an enabled state machine |
| | `PinRelease { pins }` | the boot pad state; `FixedPin`, or `BlockRunning` for a change of GPIOBASE while the block has an enabled state machine |
| | `PadConfig { pins, pull, drive, slew, schmitt, input }` | an enum for every field; `FixedPin` |
| DMA | `PaceTimer { timer, x, y }` | sets one of the four DMA pacing timers to the fraction X/Y of `clk_sys`; `InvalidTimer` unless y is at least 1 and x at most y |
| | `Stream { ch, from, to, count, size, pace, chain_to }` | configures a bridge channel without starting it; `InvalidStream` for a pair outside the table of valid streams, a misaligned arena offset, a `chain_to` that names the stream's own channel, a `chain_to` that closes a cycle of chains, or a `chain_to` that names a channel another configured stream already chains to; `OutOfArena`; `ChannelBusy`; `NotConfigured` for a `chain_to` that no `Stream` configured |
| | `Start { channels }` | starts the channels, with compiler fences around the trigger; `NotConfigured`, `ChannelBusy`, or `ChainConflict` when it would trigger a channel twice: the channel is the chain target of another channel it reaches, or a chain from a running channel reaches it |
| | `Wait { channels, timeout }` | done, or `Timeout` with each channel's remaining count; `TimeoutTooLong` for a timeout longer than `MAX_WAIT` |
| | `Abort { channels }` | the RP2350-E5 sequence: clears EN on the channels and their chain targets, writes `CHAN_ABORT`, and polls until it clears |
| status | `PioStatus { block }` | FIFO levels, `FDEBUG` (stall, overflow, underflow), IRQ flags, and each state machine's PC, enable, and `EXEC_STALLED` |
| | `DmaStatus { channels }` | busy, remaining count, and the read and write error flags |

An op that names a DMA channel that isn't a bridge channel answers `NoSuchChannel`.

### Endpoints
An `Endpoint` is one of:
- `Arena { offset, step }`, with the step `Fixed` or `Increment`; the offset is a multiple of the transfer size;
- `TxFifo { block, sm }` and `RxFifo { block, sm }`;
- `InstrMem { block, slot }`;
- `SmInstr { block, sm }`;
- `PioReg { block, reg }`, with the register `Ctrl`, `Fdebug` (write 1 to clear), `IrqForce`, `Irq`,
  `InputSyncBypass`, or a state machine's `ClkDiv`, `ExecCtrl`, `ShiftCtrl`, or `PinCtrl`.

`pace` is `Dreq(block, sm, Tx | Rx)`, `Timer(0..=3)`, or `None`; `chain_to` names another bridge channel.

### Valid streams
Every stream outside this table answers `InvalidStream`:

| From | To | Size in bits | Read step | Write step | Bound |
|---|---|---|---|---|---|
| `Arena` | `TxFifo` | 8, 16, 32 | Increment | Fixed | the arena |
| `RxFifo` | `Arena` | 8, 16, 32 | Fixed | Increment | the arena |
| `Arena` | `InstrMem` | 32 | Increment | Increment | the arena, and slot + count at most 32 |
| `Arena` | `SmInstr` | 32 | Increment | Fixed | the arena; a streamed instruction must not stall, or `EXEC_STALLED` latches |
| `Arena` | `PioReg` | 32 | Increment or Fixed | Fixed | the arena |
| `RxFifo` | `TxFifo` | 32 | Fixed | Fixed | none; paced by either DMA request |
| `RxFifo` | `PioReg` | 32 | Fixed | Fixed | none; a state machine changes another one's configuration |

## Decisions
- Encoding with serde and postcard. Why: one type definition for both sides, `no_std`, and compact.
- One crate of protocol types, on which `fw-core` and `fw-host` both depend, and `fw-host` never on `fw-core`. Why:
  the protocol types are the one source both sides build on.
- Typed ops without raw addresses; `fw-core` computes every register and memory address. Why: a wrong host request
  can't reach USB, flash, or clocks, and recovering a mounted board would need the BOOTSEL button.
