# Internal interfaces

Status: signed off, not built
Item: `v2-uart-mechanism` for the mechanism; the DMA handshake is the first interface built on it
Crates: `sim-iface`, `sim-periph`, `sim-periph-stm32`, `sim-cortex-m`
Read first: [external interfaces](external-interfaces.md), [builder and ports](../architecture/builder-and-ports.md)

Signals between blocks inside the chip get framework interfaces too. They use the same bundle mechanism as external
interfaces but connect directly, with no net: no protocol time and no arbitration. A bundle compiles to the same
signal lines as single ports. Only the DMA handshake is a bundle; reset, triggers, wakeup, and clock requests use the
existing port kinds, and debug freeze is clock gating.

```text
 requester ── DmaRequester<Acked> ──► DmaLine ── controller (GPDMA)
   request: Output<Level>   ─────────► request: Input<Level>
   ack:     Input<Strobe>   ◄───────── ack:     Output<Strobe>
```

## Concepts
- Internal interface: a signal group between blocks in the chip: DMA request handshake (single or burst, end-of-
  transfer feedback), triggers between peripherals (timer to ADC, DAC, or timer; EXTI; interconnect matrix),
  peripheral reset (RCC reset bits), debug freeze (DBGMCU), and low-power wakeup and kernel-clock requests.
- Existing kinds: interrupt lines (`Level`), clocks (`Clock`), flash wait states (`Value`), and memory access by bus
  masters (the `bus` parameter) cover other chip-internal signals. Internal analog channels belong to the Analog
  interface.
- `Strobe`: the zero-width event kind. An event carries a payload; a strobe carries none. Its `Delivery` variants are
  `OnChange` and `Always`.
- `Level`: a signal whose consumer can see the level or choose an edge.

## How it works
### Mechanism
- One connection per handshake: `requester.dma().to(controller.request(n))` wires request and acknowledge together.
  The types forbid mismatches, such as an event requester on a line without acknowledge.
- `sim-iface` holds the mechanism only (bundle derive, `to`, type checks, connection rules, contract rules, and
  harness helpers) in vendor- and core-neutral terms. Nothing in it refers to Cortex-M, STM32, or the U585.
- A protocol that differs between IP families is defined by its family's crate (`sim-periph-stm32`, later
  `sim-periph-arm`, and so on). Examples are the DMA handshake of STM32 (request and ack), Arm PL080 and PL330
  (single, burst, last, clear), NXP eDMA, and RP2040 DREQ credits. A peripheral that crosses families goes through an
  adapter model, as the silicon does.
- Signals with one meaning everywhere (reset, debug freeze, triggers) are bundles or kinds in `sim-iface`. Chip
  specifics (line numbers, which peripheral is on which line, DBGMCU freeze bits) live in the chip's models and
  descriptions.
- The `Strobe` kind is used when the consumer reacts only to the occurrence (DMA ack, txev and rxev, reset requests).
  The `Level` kind is used when a consumer can see the level or choose an edge (triggers, IRQ lines, DMA requests).
  Types forbid mixing them; a source that feeds both kinds of consumers is a `Level`.

### DMA handshake
1. STM32 family bundles: `DmaRequester<Acked|Unacked>` has a request `Output<Level>` and an ack `Input<Strobe>` or
   none. `DmaLine` has a request `Input<Level>` and an ack `Output<Strobe>`. Every line has an ack.
2. Description wiring is static, like silicon: `tim1.update_dma().to(gpdma1.line(TIM1_UP))`. All
   firmware-programmable routing (REQSEL, a DMAMUX as its own model chaining the bundle) is model state.
3. A requester may connect to several lines; a line has at most one requester. Ack means "request served". The
   controller defines one service (beat or block).
4. Level requesters (USART TXE and RXNE) leave `ack` unconnected, because the data access clears the condition.
5. No optional members: each family defines exactly its signals. `PeripheralHarness` gets helpers to play either side
   (drive request and observe ack, and the reverse).

### Reset, triggers, wakeup, and clock requests
- Reset has no bundle; it uses the existing `Reset` kind. Power-on stays the `Power` input, and there are no reset
  domains (see power and reset in [builder and ports](../architecture/builder-and-ports.md)). The chip's reset and
  clock controller model generates each peripheral's reset (system reset OR its reset bit), and the description wires
  `rcc.<periph>_rst -> <periph>.reset`.
- A trigger is a `Level` signal in `sim-iface`, with no bundle. Pulse sources drive High for one cycle of their clock,
  then Low. Consumers detect edges with their own polarity in the input's reaction (it runs once per net change), and
  gated modes read the level. There is no separate edge kind. Fan-out is by `to`. Selection (EXTSEL, TRIGSEL, TS) is
  consumer state over `triggers: [Input<Level>; N]`. The chip description wires the index table, and unconnected
  inputs stay Low.
- Debug freeze has no freeze ports and no `Freeze` kind, and peripherals are unchanged. Freeze is clock gating in the
  chip's clock tree: the chip's DBGMCU model sits on the counter or kernel clock path
  (`rcc.tim2_ck -> dbgmcu -> tim2.clock`) and stops the clock while the core is halted and its stop bit is set. The
  core's debug-state output (HALTED) is Cortex-M specific and lives in `sim-cortex-m`. Models whose single clock also
  gates register access need separate bus and kernel clocks, so that the debugger can read while frozen. Freeze
  depends on the halt mode in which time runs on (see halted freezes simulated time in
  [builder and ports](../architecture/builder-and-ports.md)).
- Wakeup is a `Level` line into the chip's wakeup controller (EXTI), like an IRQ line. A clock request is a `Level`
  output to the clock controller, and the grant is the existing clock line (`Clock(None)` to `Clock(Some(f))` after
  the oscillator's startup). Which peripheral may request which clock, startup times, and Stop-mode rules are chip
  logic (RCC, PWR, and EXTI models). These come with the first low-power model, PWR with Stop modes.

## Guarantees
The DMA contract in `sim-iface`:
- The ack happens at service completion; the controller's spec defines the instant.
- An acked requester drops its request in the ack instant.
- A controller never serves a line again in the instant it acked it. It arbitrates again at a later instant.
- An unacked requester's condition is cleared by the data access.
- A withdrawn request gets no service and no ack.
- A requester in reset holds its request low and ignores acks.

## Limits
- Until the bundle mechanism is built, models use the existing simple kinds ad hoc where they need such a signal
  (`Level` for DMA requests and resets), with the signal side kept separate in the models, so that the mechanism
  replaces only that side.
- Order of work: the DMA handshake first (requester with ack for event requesters, a variant without ack for level
  requesters), then reset, triggers, debug freeze, and wakeup and kernel-clock request, each with its first model.

## Decisions
- Internal interfaces are bundles without a net. Why: they have no protocol time and no arbitration.
- Only the DMA handshake is a bundle. Why: the other signals fit the existing kinds.
- The mechanism is generic and the protocols belong to IP families. Why: protocols such as the DMA handshake differ
  between families, and `sim-iface` stays neutral.
- Edge detection is consumer behavior on a `Level`. Why: one kind serves edge-triggered and gated consumers.
- Freeze is clock gating in the chip's clock tree. Why: peripherals stay unchanged.
