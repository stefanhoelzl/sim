# Pins and streaming

Status: designed, not signed off, not built
Item: none yet
Crates: `sim-iface`, `sim-machine`, `sim-periph`
Read first: [pin interface](../../docs/reference/interfaces/pin.md),
[analog interface](interfaces/analog.md), [analog values](analog-waveform.md)

Streaming additions for fast sampled signals. MHz ADC sampling is correct with one event per sample but too slow.
The additions let a source publish a whole waveform and let consumers compute samples only when something observes
them. The pin nets are built: their rules are in the [pin interface](../../docs/reference/interfaces/pin.md), and
GPIO uses the pin types `Drive` and `Resolved` of `sim-iface`. Only the additions below are open.

```text
 analog source ──► waveform, published per config change ──► consumer (for example an ADC)
                                                                  │ expands samples lazily
 next observable point (HT/TC IRQ, register read) ◄───────────────┘ catch-up
```

## Concepts
- Waveform-valued signal: a periodic pulse train or PWM, published once per configuration change.
- Catch-up: the batch of samples that a consumer computes at the next observable point.
- Lazy memory region: a region whose content is materialized on first access.
- Analog source: a `Polled<Analog>` input whose source is a deterministic function of simulated time (constant, waveform, seeded
  noise, file, or plant model).

## How it works
- Sources publish waveform-valued signals per configuration change. Consumers expand them lazily.
- A consumer catches up at the next observable point: a half-transfer or transfer-complete interrupt, or a register
  read.
- Bulk bus writes go through the `bus: &mut dyn Bus` handler parameter of timer handlers and input reactions. Register
  handlers have no such parameter and no context object (see
  [machine description](../architecture/machine-description.md)).
- Lazy memory regions materialize on access and reuse the watchpoint page slow path.

## Guarantees
- The naive per-sample mode remains the reference. Batching gives results identical to it.

## Decisions
- Waveform signals instead of one event per sample. Why: per-sample events are correct but too slow at MHz rates.
- Batching must be result-identical to the per-sample mode. Why: the per-sample mode is the reference.
