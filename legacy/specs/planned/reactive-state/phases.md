# Reactive state: phases

Status: signed off by the human in the design discussion; four design reviews applied ([decisions](decisions.md))
Item: `A-reactive-state`
Read first: [reactive state](README.md), [promises](promises.md)

The seven phases are the checkpoints of the design. They run in order in the topic's one workspace, and the workspace
merges once, after phase 6 ([a topic in phases](../../process/README.md#a-topic-in-phases)). Each phase starts by
rebasing the branch onto `origin/main` and ends at its checkpoint: the gate passes, and a fresh reviewer reads the
phase's diff. The speed rows are measured at each checkpoint and may be above main's baseline until the merge;
no phase is slower than the previous phase's recorded values, and at the merge main's baseline holds
([`DP1-checkpoint-speed`](decisions.md)). The design fixes the end state: the model interface (the
[model reference](docs/reference/model/model.md) and its pages), the [promises](promises.md), and the
[decisions](decisions.md). The plan lays out each phase. Sizes are rough: S, M, or L.

```text
 phase 1 ──► phase 2 ──► phase 1b ──► phase 3 ──► phase 4 ──► phase 5 ──► phase 6
 cells       time        register     model,      access path transfers   caches
                         image        ports
```

## Phase 1: cells and tracking
- Scope: `State<T>` cells, the read recorder, red-green memoization, and the order of actions, in today's models.
- Size: L.
- Needs: none.
- Checkpoint: the gate and a fresh diff review; P1, P3, and P4 measured.

## Phase 2: time
- Scope: `Instant`, `Timeline`, `Clock`, `Counter`, `#[continuous]`, `Latch`, `Step`, and `Stamp`, in today's
  models.
- Size: L.
- Needs: phase 1.
- Checkpoint: the gate and a fresh diff review; P2 measured; `check_timeline` on every timeline.

## Phase 1b: register image
- Scope: the engine page size as a measured constant, one image per register block mapped into the engine's page
  tables (an image mapping, not a guest-memory region), register reads at the cost of a memory access, and inline
  storage writes.
- Size: M.
- Needs: phases 1 and 2; it runs after phase 2 ([`D1`](decisions.md)).
- Checkpoint: a spike before building (the region model, hooked registers, read-only bits, and the bus-clock gate on
  real code); the gate and a fresh diff review; P1, P3, and P4 measured.

## Phase 3: model and ports
- Scope: the `#[model]` module, `Effects`, reset kinds, ports, wiring, connectors, `Reply`, and `Harness`.
- Size: L, the largest phase.
- Needs: phases 1 and 2.
- Checkpoint: the gate and a fresh diff review; P3 measured.

## Phase 4: access path
- Scope: `MemorySystem`, interconnects, memory access middleware, `MasterPorts`, and the latency and stall of `Reply`.
- Size: L.
- Needs: phases 1 to 3.
- Checkpoint: the gate and a fresh diff review; P1 to P4 and `s1_coremark` hold the baseline.

## Phase 5: transfers
- Scope: `TransferMaster`, transfers per beat and in bulk, peripheral RAM, and GPDMA's beat engine.
- Size: L.
- Needs: phases 1 to 4.
- Checkpoint: the gate and a fresh diff review; bulk equals the per-beat reference configuration.

## Phase 6: caches
- Scope: a cache as middleware, transfer master, and register target, with block-execution records.
- Size: M.
- Needs: phases 1 to 5.
- Checkpoint: the spike on `s1_coremark` from flash before building; the gate and a fresh diff review.
