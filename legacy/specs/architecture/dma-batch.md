# DMA beat batching

Crates: `sim-periph`, `sim-periph-stm32`, `sim-machine`
Read first: [deferred writers](machine-description.md#deferred-writers), [memory access](memory-access.md)

The GPDMA model is a deferred writer: its beats into plain memory aren't events, and a catch-up makes them
later, at their own instants. Made slot by slot, a catch-up costs the full slot machinery per beat: the slot
time, the arbiter, the offers, the deferrable test, and one bus access. Batching makes a run of slots that all go
to one channel in one step: the model state after the run comes from a closed form, and the memory side is
one bulk copy where the transfer is a plain byte copy. Every observable value at every instant stays what slot
by slot execution gives, as GPDMA-064-instant-timing allows ("an implementation that executes several beats at
once shall be observably identical").

```text
 a GPDMA handler, another master's access to covered bytes, or a run end
        │ catch-up to t: CatchUpRequest { batch: true, .. }
        ▼
 run_slots: the slots from next (n) to due = clock.value_at(t)
        │
        ├─ batch((n, at), due): one software-request channel x alone, k >= 2 slots?
        │     yes ─► run_ahead((x, k))
        │              items: the pairs of a plain byte copy ─► Bus::copy(src, dst, len, at)
        │                     otherwise, or refused ─► bus.read / bus.write at edge_instant(n + i)
        │              closed form: BNDT, SAR, DAR, HTF, the arbiter, next
        │
        └─ no, and every slot after a batch ─► deferred_beat, slot by slot, up to the
                                               first slot that may not be deferred
```

## Concepts
- **Slot**: a cycle of the GPDMA clock at which some channel offers an access; at most one access per slot
  (GPDMA-050-bus-slots).
- **Catch-up**: the `#[catch_up]` method of the model, run by the machine before every handler of the model,
  before another master's access to covered bytes, and at every run end ([deferred
  writers](machine-description.md#deferred-writers)).
- **Batch**: a run of k >= 2 consecutive deferred slots that all go to one channel, made by `Gpdma::run_ahead`
  in one step.
- **Horizon** (`Gpdma::effect_bound`): the number of slots before a channel's first access that the model may not defer:
  the completing write, the HTF write with HTIE, an `ack`, or a suspension.
- **`CatchUpRequest::batch`**: lets a catch-up batch. `BusHost::batch` sets it: always in the machine, and in the
  stand-in host of tests (`StandInHost`) only where the test asks for it. It isn't model state.
- **Bulk copy** (`Bus::copy`): the default method of the `Bus` trait that moves `len` plain bytes in one call.
  It returns `false`, with nothing done, unless the bus can make the copy exactly as the single accesses would.

## How it works

### When a catch-up batches
`run_slots` makes the batch test once per catch-up, at its first due slot n with instant `at`. `Gpdma::batch`
gives a batch only if all of these hold:
1. At least two slots are due.
2. No suspension is pending (`masks.suspending == 0`).
3. Exactly one channel x offers an access (`masks.offering` has one bit set), and `at` lies after the last
   request-line change (`request_edge`), so the cached offers are the arbiter's input. Request lines and
   register writes change only in handlers, and every handler of the model catches it up first, so no other
   channel starts to offer inside the batch.
4. Channel x has a software request (SWREQ = 1). A hardware-request channel's writes are never deferred.
5. The channel's remaining source and destination ranges don't overlap. Slot by slot, the model reads an item after the
   one before it's written, so an overlapping copy could read bytes the batch itself wrote.

The length is `k = min(due - n + 1, effect_bound(x))`. So a batch never contains the completing write (TC is
always an event), the HTF write with HTIE, an `ack`, or a suspension. The slots after a batch happen one by one
as before, up to the first slot the model may not defer; the slot timer makes that one as an event.

### State after k slots
With one channel alone, every grant goes to x. The channel first writes its queued items, then reads and writes
in turn (GPDMA-051-slot-offers); with a software request, the queue holds at most one item. From the number of slots
made, `run_ahead` computes the reads R and the writes W and sets:
- `BNDT -= R · sw` (GPDMA-056-bndt-countdown), `SAR += R · sw` if SINC, and `DAR += W · dw` if DINC
  (GPDMA-053-address-increment);
- HTF, if the written count crosses half the block inside the batch (`crosses_half`); with HTIE, the HTF write is
  never in a batch;
- the arbiter, with `Arbiter::grant_alone`: a channel with PRIO = `0b11` (high) moves only the class pointer; a
  channel with PRIO = p < `0b11` is in the queues 0 to p, so after p + 1 grants the arbiter's state repeats with period
  p + 1. `grant_alone` runs the existing `Arbiter::grant` at most `2 · period - 1` times;
- `next`, the slot after the batch, then `sync(x)` once.

### Memory side
- The items go through the bus at their own slot instants, `edge_instant(n + i)`, because the bus contract carries
  the instant (`MasterAccess::now`) and the stand-in host's fake bus, `MemBus`, records it.
- For a plain byte copy (equal widths, SINC, and DINC both set), once the FIFO is empty, the remaining pairs of a
  read and a write go to the bus as one `Bus::copy(src, dst, pairs · sw, at)`. A refusal is final for the batch:
  its items then go one by one.
- `MachineBusHost` offers the copy for every master but the CPU, at `at` but never later than the handler's
  time. It cuts both spans at JIT page boundaries and needs a per-master entry for every page, learned on a miss:
  guest memory, the destination writable, with no tap and no other writer on the bytes
  ([three views](memory-access.md#three-views-of-the-one-cache)). It refuses
  when the host bytes of source and destination overlap. Memory ignores time and attributes, so the bytes equal
  those of the single accesses in any order.
- `MemBus` keeps the default `false`, because it records the time of every access.

### Interaction with code-write detection
- A grant excludes pages with translated code at grant time. A page can get code later: a fetch of uncovered
  bytes on a slow page doesn't make the writer exact, so the engine translates the block.
- The bulk copy writes the destination through `GuestMem::write` chunk by chunk, so translated code over it's
  invalidated as the single writes would invalidate it. No guest code runs between the writes of a catch-up, so
  the order of the invalidations inside a batch isn't observable.
- A fetch of covered destination bytes makes the writer exact before the fetch, as without batching.

## Details and edge cases
- A bus error ends the batch at its slot: the slots before it stand, the closed form counts only them, and the
  failing slot takes the error path of a single slot (`transfer_error`; GPDMA-095-source-bus-error,
  GPDMA-096-destination-bus-error). In the machine this can't happen, because grants cover plain memory only;
  it matters for the stand-in host's bus.
- The FIFO's ring is canonical: its state depends on its items, not on the order of pushes and pops, so a batch
  leaves the same state as single slots.
- The GPDMA clock is constant inside a catch-up: a change reaches the model only at a later instant than the
  slots already due.
- Batching needs deferral grants. On a stand-in host that grants no deferral, every slot
  stays an event and no batch happens.

### Determinism and snapshot/restore
- Batching holds no state of its own. After a batch, every field of `Gpdma` (registers, FIFOs, the arbiter, the
  masks, `next`, the deferral) equals its value after the k single slots, so nothing new goes into a snapshot and a
  restore needs nothing from batching.
- The decision to batch depends only on simulated state: the model's masks and configuration. Whether the bus
  copies in bulk depends on the per-master entries, which change only the path, never the bytes or the model
  state.

## Guarantees
- A batched catch-up shows what slot by slot catch-ups show: every register read, every memory byte, `irq(x)`,
  the arbiter state, and `next`. The property test `batched_catch_ups_show_what_single_slots_show`
  (`crates/sim-periph-stm32/tests/props/gpdma_batch.rs`) and the unit tests in `gpdma/tests.rs`
  (`a_batch_makes_one_channels_slots_as_single_ones`, `a_bus_error_ends_a_batch_at_its_slot`,
  `a_batch_needs_one_software_channel_alone`) hold this.
- `grant_alone` gives the state of k single grants: `grants_to_one_channel_alone_repeat_with_its_period`
  (`gpdma/arbiter.rs`).
- `Bus::copy` gives the bytes of a bytewise copy or changes nothing:
  `the_bulk_copy_equals_a_bytewise_copy_or_is_refused_untouched` (`sim-machine`). A copy over translated code
  runs the new code: `a_bulk_copy_over_translated_code_runs_the_new_code`.

## Performance
- `machine/s3_dma` (one software-request channel copying 1024 words per block): the closed form took it from
  52.4 M to 20.99 M Ir per iteration, and the bulk copy then from 16.19 M to 2.55 M Ir per iteration.
- `machine/s3_timdma` gains nothing: each TIM2 update requests one hardware-request transfer into a GPIO
  register, which is never deferred, so no batch of two slots exists. Its row guards against a regression.
- A catch-up that can't batch pays a few mask tests, once per catch-up, on the deferred path only.

## Limits
- One channel only. Several channels also interleave periodically (GPDMA-083-low-priority-queues), but no
  workload needs it.
- The model copies overlapping source and destination ranges slot by slot.
- The bulk copy covers equal widths with both addresses incremented; every other shape makes its items one by
  one at their instants.
- No bus-matrix contention and no memory wait states exist in the model. A model of either must define how it
  interacts with deferred writers and batching.

## Decisions
- Batch only inside a catch-up, not as a lazy register view computed from time. Why: no new state, snapshots
  unchanged, and register reads still catch up first.
- `Bus::copy` is a default method that returns `false`. Why: no other bus implementation changes.
- The bulk copy covers only plain byte copies. Why: the `Bus` method stays simple, and the other shapes still get
  the closed-form gain.
- Batching is always on in the machine, and a stand-in host switches it per test. Why: the L3 tests compare the
  batched result with the slot by slot result, without `cfg(test)` paths in `src/`.
- One channel only, and overlap falls back to single slots. Why: the arithmetic and the tests stay small; no
  workload needs more.
