# Internal interfaces

Status: signed off, not built
Item: `v2-uart-mechanism` for the mechanism; the DMA handshake is the first interface built on it
Crates: `sim-iface`, `sim-periph`, `sim-periph-stm32`, `sim-cortex-m`
Read first: [external interfaces](external-interfaces.md), [ports](../architecture/ports.md)

Signals between blocks inside the chip get framework interfaces too. They use the same connector mechanism as
external interfaces but connect directly, with no net model: no protocol time and no arbitration. A connector is a
pair of ports in one field and compiles to the same wires as single ports. Only the DMA handshake is a connector;
reset, triggers, wakeup, and clock requests use plain ports, and debug freeze is clock gating.

```text
 requester ── Requester<DmaRequest> ─────► Handshake<DmaRequest> ── controller (GPDMA)
   pub fn dma_tx(&self) -> DmaRequest ───► the request: Sampled<DmaRequest>
   the acknowledges: Sampled<Stream<Ack>> ◄── Stream<Ack>
```

The picture shows one handshake: the requester's output half drives the request, and the controller's output half
appends an acknowledge per service, which the requester samples; `.to` joins both directions in one call.

## Concepts
- Internal interface: a signal group between blocks in the chip: DMA request handshake (single or burst, end-of-
  transfer feedback), triggers between peripherals (timer to ADC, DAC, or timer; EXTI; interconnect matrix),
  peripheral reset (RCC reset bits), debug freeze (DBGMCU), and low-power wakeup and kernel-clock requests.
- Plain ports: interrupt lines (`Level`), clocks (`Clock`), flash wait states (a value output), and memory access by
  bus masters cover other chip-internal signals. Internal analog channels belong to the Analog interface.
- An occurrence without data, such as an acknowledge or a reset request, is an item of a stream, `Stream<()>` or
  `Stream<Ack>`: the receiver counts every one, and none merges with another.
- `Level`: a signal whose consumer can see the level or choose an edge.

## How it works
### Mechanism
- One connection per handshake: `requester.dma_tx().to(controller.req(n))` wires request and acknowledge together.
  `.to` joins a connector only with its mirror, so the types forbid mismatches.
- `sim-iface` holds the connector types and their contract rules in vendor- and core-neutral terms. Nothing in it
  refers to Cortex-M, STM32, or the U585.
- A protocol that differs between IP families is defined by its family's crate (`sim-periph-stm32`, later
  `sim-periph-arm`, and so on). Examples are the DMA handshake of STM32 (request and ack), Arm PL080 and PL330
  (single, burst, last, clear), NXP eDMA, and RP2040 DREQ credits. A peripheral that crosses families goes through an
  adapter model, as the silicon does.
- Signals with one meaning everywhere (reset, debug freeze, triggers) are connectors or value types in `sim-iface`.
  Chip specifics (line numbers, which peripheral is on which line, DBGMCU freeze bits) live in the chip's models and
  descriptions.
- A stream is used when the consumer counts occurrences (DMA ack, txev and rxev, reset requests). A `Level` is used
  when a consumer can see the level or choose an edge (triggers, IRQ lines, DMA requests). Types forbid mixing them;
  a source that feeds both kinds of consumers is a `Level`.

### DMA handshake
1. STM32 family connectors: `Requester<R>` has the request out (`R`, a `pub fn` of the field's name) and the
   acknowledges in (`Sampled<Stream<Ack>>`); `Handshake<R>` has the request in (`Sampled<R>`) and the acknowledges
   out (`Stream<Ack>`). Every line has an ack.
2. Description wiring is static, like silicon: `tim1.upd_dma().to(gpdma1.req(TIM1_UP))`. All firmware-programmable
   routing (REQSEL, a DMAMUX as its own model chaining the connector) is model state.
3. A requester may connect to several lines; a line has at most one requester. Ack means "request served". The
   controller defines one service (beat or block).
4. Level requesters (USART TXE and RXNE) need no reaction to their acknowledges, because the data access clears the
   condition.
5. No optional members: each family defines exactly its signals. A `Harness` plays either side through the
   connector's mirror end, `h.partner(port)` (drive the request and observe the acknowledges, and the reverse).

### Reset, triggers, wakeup, and clock requests
- Reset has no connector; it's a `Reset` input. Power-on stays the `Power` input, and the reset kinds are the model's
  own (see [power and reset](../architecture/power-and-reset.md)). The chip's reset and clock controller model
  generates each peripheral's reset (system reset OR its reset bit), and the description wires
  `rcc.<periph>_rst().to(<periph>.reset())`.
- A trigger is a `Level` value output in `sim-iface`, with no connector. Pulse sources drive High for one cycle of
  their clock, then Low. Consumers detect edges with their own polarity in the input's reaction (`change.is_rising()`),
  or filter them in its `when` guard, and gated modes read the level. There is no separate edge type. Fan-out is by
  `.to`. Selection (EXTSEL, TRIGSEL, TS) is consumer state over `pub triggers: Each<Trigger, Sampled<Level>>`. The
  chip description wires the index table, and unconnected inputs stay Low.
- Debug freeze has no freeze ports and no `Freeze` type, and peripherals are unchanged. Freeze is clock gating in the
  chip's clock tree: the chip's DBGMCU model sits on the counter or kernel clock path
  (`rcc.tim2_ck() -> dbgmcu -> tim2.clock()`) and stops the clock while the core is halted and its stop bit is set.
  The core's debug-state output (HALTED) is Cortex-M specific and lives in `sim-cortex-m`. Models whose single clock
  also gates register access need separate bus and kernel clocks, so that the debugger can read while frozen. Freeze
  depends on the halt mode in which time runs on (see halted freezes simulated time in
  [debug](../architecture/debug.md#run-control)).
- Wakeup is a `Level` line into the chip's wakeup controller (EXTI), like an IRQ line. A clock request is a `Level`
  output to the clock controller, and the grant is the existing clock wire (a stopped clock to a running one after
  the oscillator's startup). Which peripheral may request which clock, startup times, and Stop-mode rules are chip
  logic (RCC, PWR, and EXTI models). These come with the first low-power model, PWR with Stop modes.

## Guarantees
The DMA contract in `sim-iface`:
- The ack happens at service completion; the controller's spec defines the instant.
- An acked requester drops its request in the ack instant: an acknowledge takes effect before every action of the
  requester in its instant.
- A controller never serves a line again in the instant it acked it. It arbitrates again at a later instant.
- An unacked requester's condition is cleared by the data access.
- A withdrawn request gets no service and no ack.
- A requester in reset holds its request low and ignores acks.

## Limits
- Until the connector mechanism is complete, models use plain ports where they need such a signal (`Level` for
  triggers and resets), with the signal side kept separate in the models, so that the mechanism replaces only that
  side.
- Order of work: the DMA handshake first (requester with ack for event requesters, the same connector without a
  reaction for level requesters), then reset, triggers, debug freeze, and wakeup and kernel-clock request, each with
  its first model.

## Decisions
- Internal interfaces are connectors without a net model. Why: they have no protocol time and no arbitration.
- Only the DMA handshake is a connector. Why: the other signals fit plain ports.
- The mechanism is generic and the protocols belong to IP families. Why: protocols such as the DMA handshake differ
  between families, and `sim-iface` stays neutral.
- Edge detection is consumer behavior on a `Level`. Why: one type serves edge-triggered and gated consumers.
- Freeze is clock gating in the chip's clock tree. Why: peripherals stay unchanged.
