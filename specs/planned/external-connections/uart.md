# Feature 6: the bench UART and K3

Status: the human agreed the design and the [changes](#changes-after-the-design-review) after its review (2027-01-01);
done, its diff review's findings fixed

Milestone: [external-connections](README.md). Read first: [pads and nets](../../architecture/pads.md),
[the bench board](../../architecture/bench-board.md)

Oracle tests: `1c32fb802` `crates/sim-model-bench/` `bench/firmware/sigbench/` `tools/bench/`

## Goal
A protocol with no clock line: the receiver finds each byte by time alone. `sigbench` gets its kernel K3 `serial` back,
which the connections milestone cut (`b77eaee7c`), since a line between two UARTs leaves the chip. Done when:
- K3 runs in `./x bench` on sim, and sim, QEMU with `-icount`, and Renode print `0x8971e878`, its line before the cut;
- a UART hears the same bytes at the same instants from the other UART and from GPIO writes that make the same levels;
- a byte costs the receiver one wake-up, and the sender one;
- no other benchmark's window rises over 2 %, and `./x gate` passes.

Out: interrupts, noise, and break, which come with the first real UART; and the mix `sigbench`
([Decisions](#decisions)).

## The wiring
Two UARTs on one chip, each one's transmit pin joined to the other's receive pin by a net outside the chip, like a
cable plugged from one pin to another. No external model is needed.

```text
 UART0 TX ─► GPIO mux ─► PA0 ──net──► PA3 ─► GPIO mux ─► UART1 RX
 UART0 RX ◄─ GPIO mux ◄─ PA2 ◄──net── PA1 ◄─ GPIO mux ◄─ UART1 TX
```

Firmware writes GPIO's `MODE` once to give the four pins to the UARTs. With PA0 as an output instead, firmware toggles
the same line by hand, and UART1 can't tell.

## The UART
The registers and rules are those of before the cut (`23ba6ef22:specs/planned/connections/sigbench-competitors.md`, "The
UARTs"). `CR`: enable, even parity. `BRR`: bench cycles per bit, 16 at least. `TDR` and `RDR`: a transmit and a receive
FIFO of 16. `SR`: room to send, all sent, idle line, overrun. `RXCNT` and `TXCNT`: the FIFOs' counts. A received word
carries a framing error and a parity error. Two rules change, in the C model too:
- **A sample sees the level just before its instant**, as everywhere in sim. The old C model saw the level after it.
- **The line is idle** once it stays high for one frame after the stop bit's sample, or after its rise where that comes
  later. Before, the frame counted from the last rise, also one inside the byte, which needs a walk along its edges.

**At one instant `t`**, both models keep this order:
1. What is due on the line as it was before `t`: a sample, the stop bit's byte, and idle.
2. The line's edges at `t`, with the format from before `t`. A fall at a frame's last sample so starts the next frame.
3. The accesses at `t`, in their order, each with the edge it makes: a fall after the receiver was turned on at `t`
   counts.

A frame keeps the format it started with, and idle takes its length from the last frame. `TDR` does nothing while the
UART is off. Turning it off drops the frame being received and an idle not yet reached, never an `IDLE` already set. The
frame being sent goes on to its end, where the bytes behind it are dropped if the UART is off then.

## Interface
Nothing new in `sim`. In `sim-model-bench`, for the project's tests only: `SigEvents` gets the bytes of each UART, so
its `kinds()` gives 16 counts; the chip inside `BenchMachine` is a public type, as `Board::Chip` asks; `Gpio` gets
`Eq`. Inside the crate, module `sig::uart`:

```rust
/// How a frame looks: the bench cycles per bit, and whether it has an even parity bit.
pub(crate) struct Format { pub bit: u32, pub parity: bool }
/// What the decoder hears: a byte and its errors.
pub(crate) struct Symbol { pub byte: u8, pub framing_error: bool, pub parity_error: bool }

/// The decoder: the bytes of a line, found by time alone. Its owner tells it of every change.
pub(crate) struct Receiver { .. }                            // its copy of the line, the formats, the frame so far
impl Receiver {
    pub(crate) const fn new() -> Self;                       // off
    /// From `t` on, frames that start have `format`; `None` turns it off and drops a frame under way.
    /// Its owner has called `advance(t)`; it settles idle up to `t`.
    pub(crate) fn configure(&mut self, format: Option<Format>, t: Instant);
    /// Takes the samples up to `t`; the byte that one completes.
    pub(crate) fn advance(&mut self, t: Instant) -> Option<Symbol>;
    /// The same up to a change of the line to `line` at `t`, then the start bit that the change itself makes.
    pub(crate) fn on_line(&mut self, line: Digital, t: Instant) -> Option<Symbol>;
    pub(crate) fn completes(&self) -> Option<Instant>;       // the stop bit's sample, once a start is known
    pub(crate) fn take_idle(&mut self, t: Instant) -> bool;  // whether the line went idle since the last call
}

/// One UART: its registers, a transmitter, and a `Receiver`.
pub(crate) struct Uart { .. }
```

## How it works
- **Receiving.** A falling edge starts a frame. Bit `i` is sampled `BRR × (2i + 1) / 2` cycles later, rounded down. A
  start bit that reads high ends the frame unheard. After the stop bit's sample, the next falling edge starts a frame.
- **One wake-up per byte**, at the stop bit's sample, for a line known ahead and for one that firmware toggles alike,
  since after the falling edge only time counts. A false start costs one more.
- **A wrong baud rate** needs no code of its own: the receiver samples the real levels at its own pace, and so gets the
  wrong bits and errors that a real one gets.
- **Idle** costs no wake-up: only a read of `SR` sees it, and computes it.
- **Sending.** Each byte goes out as one `Digital::bits`; the wake-up at its end starts the next one.
- **The bench machine becomes a board.** `BenchMachine` keeps its name and holds the chip and the two nets. The chip
  gets the UARTs at +0x4000 and +0x5000, and port A of the bench GPIO at +0x7000. All
  benchmarks run on it, so its cost shows.
- **GPIO's registers hold no bytes** any more: each is read by a callback from the model's fields, as `sigbench`'s
  blocks do it. Why: a target with both bytes and a read callback makes every load of the machine test for changed
  code.
- **The C model** gets its UARTs back, and fires receivers before transmitters. Of GPIO it has only `MODE`, which stores
  its value; the rest of that block is a bus error. It always joins the two lines, so firmware that forgets `MODE`
  passes there and fails on sim.
- **The kernel** comes back unchanged but for one write of `MODE`, in its `init`.

## Mechanisms
None in `sim`. GPIO's callbacks replace its bytes. `Receiver` is the second decoder, beside `Reader`, for lines with no
clock.

## Tests
- The 8 hand-worked UART cases of before the cut, against the C model and the Rust models. One value changes by the new
  idle rule: the matching byte's idle line at 28 085 in place of 27 391. Each starts with a write
  of `MODE`. New cases: every rule above that has none, each order at one instant among them.
- Bytes by UART0 and by GPIO writes at the same instants: equal words, errors, and instants at UART1, with and without
  parity, at equal and at different baud rates. The reverse: UART0 sends, and firmware reads the byte from `IDR`.
- The receiver turned off, and its `BRR` changed, 1 cycle before, at, and 1 cycle after each edge and sample of a frame.
- `Receiver` against a brute force that looks at every cycle, on random lines, formats, and changes.
- The seeded traces get a scenario `serial`, the last one, so that the seeds of the others stay. The board's
  connections run in both orders. A warmed run allocates nothing.
- K3's whole run gives 359 bytes per call.

Existing tests that change, agreed by the human:
- "the removed blocks", in C and Rust, loses the offsets that answer again;
- the events get two kinds at the end of their list, so their arrays grow from 14 to 16, and the last line of each
  stored trace by two counts; the count of traces grows from 56 to 64;
- the three tests of the bench machine's list of blocks (`tests/unit/main.rs`, two, and `peripherals/tests.rs`) get the
  two UARTs and the port, which is 24 bytes and not 4 KB;
- `Swapped`, the test chip with its connections reversed, becomes a board as `BenchMachine` does;
- the tools' list of `sigbench`'s kernels gets `serial`, which its check of the mix's lines leaves out.

## Risks
- **The speed of the other benchmarks.** The reviewer's prototype, with the board, both nets, GPIO, and UARTs that do
  nothing, raises no window by more than 0.03 %, though the agenda grows from 5 models to 9 and its tree by a level.
- **QEMU and Renode** have to be built with the new C model for the check of K3's line. Their stored wall times go
  stale, which fails no gate; a new measurement needs a quiet machine.

## Decisions
The human's, 2027-01-01:
- The mix `sigbench` stays as it is until feature 7. Why: K5's pin matrix changes its shares again, so its numbers then
  change once, not twice.
- No external UART model. Why: two UARTs over two nets show the same, and the decoder takes a pad's signal as it takes a
  chip's.

## Changes after the design review
Agreed by the human, 2027-01-01, and part of the text above.
The reviewer built the board as a prototype, and ran the old kernel on a host
against a C model with the changed rules: it prints `0x8971e878`.
1. **GPIO's registers hold no bytes.** Why: as they are, the prototype raises windows by up to 5.9 %.
2. **The order at one instant, and the rules for turning a UART off**, are written down. Why: the C model and sim
   otherwise hear different bytes where an edge meets a sample.
3. **More existing tests change**: the lists of blocks, the count of traces, and `Swapped`.
