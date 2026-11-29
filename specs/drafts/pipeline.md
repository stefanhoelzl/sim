# Draft: the execution pipeline, from first principles (step 4)

Status: draft, round 2 of the overall design review (review/synthesis.md root cause H, open-closed holes 4 to 6 and
10, reuse holes 3 to 5 and 9), not agreed. Built on `facts/`, targets.md, model-api.md, now.md, dependencies.md, and
the spikes (`spikes/e2-slowpath.md`, `backend.md`, `pinned.md`, `startup.md`, `flags.md`, `mmio.md`, `dma.md`). The
pipeline compiles two things together: the guest's instructions and the machine's answer to each of their memory
accesses. An access to a peripheral is part of the compiled code, as much as an add is; leaving the code is the
exception.

## 1. What one access needs
From the facts (chip.md section 4, firmware.md section 1), an access is decided by:

| Input | Changes | Known when |
|---|---|---|
| the address | per access | at translation for a constant address; at run time through a register, but one base per driver call for the HAL (firmware.md) |
| the route to a target, the bus width conversion, which checks and caches lie on the path | never (structure) | when the machine is built |
| the configuration on the path: MPU and SAU regions, privilege, clock gates, security filters, cache enable, wait states | rarely, by acting writes; the MPU at every RTOS context switch | at run time |
| the target's behavior for this word: storage, a served value in a form, a read effect, an action | at events, and with the model's mode | at run time, per word |
| the instant of the access | per access | `deadline - budget - rest` (now.md), latency already charged |
| the latency of the access | per route and configuration; per cache state for fetches | mostly at translation, partly at run time |
| the answer: a value, a fault (with the core's fault payload), a latency, a stop | per access | after the access |

A design that resolves each input as early as it is known, and checks it only where it can change, gives the
cost targets. Every stage below is judged by that.

## 2. The pipeline
```text
 guest bytes
   │ P1 decoder (one per guest ISA, supplied by the core)
   ▼
 IR (P2): instructions, and accesses with what is known of each address
   │ P5 passes (dead flags, conditions from operands, constants)
   │ P3 access resolution: machine description + configuration + per-site profile
   │      ──► each access gets its shape; the unit records what it depends on
   ▼
 resolved IR ──► the interpreter runs it (first tier), or
   │ P6 backend (one per host)
   ▼
 bytes ──► install in executable memory (P9); the unit's dependencies are registered
```

The cost per translated block today (legacy pipeline, native backend, spike): decoder 17 k, passes 8.7 k, plan
11.5 k, backend 59 k, install 10 k Ir. With our own backend the stages before it cost more than it does.

## 3. The stages
### P1: decoder
Turns guest bytes into IR, one per guest ISA (Thumb now, RISC-V later), supplied by the core (model-api.md "The
`Core` role"); legacy's Thumb decoder and IR carry over, reviewed as they move (R38 Q8). It knows nothing of the
machine: an access is an address expression, a width, and the access's attributes. The attributes are a closed set,
with its reason: they are what bus protocols carry on any SoC (AHB and AXI `PROT` and lock, TileLink atomics):
read, write, or fetch; privileged or not; secure or not; the memory type (bufferable, cacheable, allocate: what a
D-cache stage needs from an MPU or PMA region); exclusive or an atomic operation's kind; and the master.

### P2: the IR (kept, reshaped)
Why an IR at all, instead of the decoder driving the backend: it is the meeting point of N guest ISAs and M hosts
(Thumb and RISC-V; x86-64, arm64, and maybe WebAssembly); its evaluator is the test oracle of every backend; it is
where passes run, and where the cross-instruction passes that are designed for would run (R18). These reasons hold
from first principles, not only from legacy.

What changes is its shape. The IR carries the facts MMIO needs:
- **Address knowledge** on every access: a constant address; a base plus offset whose base was observed at this site
  (S-6); or unknown.
- **Access ops by shape**, after P3: the five shapes of P3.
- **Time:** an op for the instant of an access, so the backend forms it as `deadline - budget - rest` (now.md),
  with latency already charged to the budget.
- **Answers:** a call site's answer kinds are IR exits, shared within a unit, so their cold code is written once
  (the E2 spike: three quarters of the compile cost was per-site cold exits).

### P3: access resolution, the one place that chooses a shape (replaces legacy's plan)
Rework item 4 of guideline-check.md: every choice between a fast specialized form of an access and a slower general
one is made here, by one mechanism, with its dependencies in the one dependency mechanism (dependencies.md). The
earlier drafts had three choice mechanisms beside each other (per-site guards with their own recompile limit, S-6;
configuration baked, tested, or keyed by context, P4; expiry checked inline or folded into the deadline, mmio idea 2).

```text
 an access in the IR (address knowledge, width, attributes)
   │  inputs:  machine structure (routes, stages)      fixed at build
   │           configuration fields on the route        fields only (model-api.md "State"), including a
   │                                                    stage's address mapping and data transform
   │           the target word's served timeline type   from the model's view
   │           the site's profile (targets seen)        guest-term counts
   ▼
 shape = one of five structural shapes, filled with IR the target contributes
   │  dependencies recorded per unit: the fields read, the code pages, the word's timeline type
   ▼
 re-resolution: one path, two causes:  a dependency notified  │  a site's profile crossing its limit
```

The shapes are a closed set of five, because they follow from how an access reaches its target, not from any
peripheral (Open/Closed, with that reason):

| Shape | When | What it contributes | Cost (M measured, E estimated) |
|---|---|---|---|
| direct | constant address in RAM or flash, no transfer pending on the page | a host load or store; on pages with a pending transfer or translated code, the page's byte test (model-api.md "Transfers") | 6-9 (M) |
| inline | a served word, a storage word, a cache stage | the IR of the target's timeline type (`Constant`, `Linear`), of a storage write (the route's lane rule, the access type's mask, the store expiry), or of a stage; the backend never names a type | 9 constant, 19 linear (M, mmio spike) |
| guarded | a run-time address whose site saw 1 to 4 targets | an address guard (or a chain), then one of the shapes above; a miss takes the generic shape | the above plus about 2 per entry (M) |
| call | a word with a read effect now, an acting write | a direct call site to the handler entry | about 15 + the handler (M, E2) |
| generic | anything else, a site that keeps changing | the page table, then the target's entry | 9 for RAM, about 30 for a served word (M) |

A target contributes IR, never a new shape: a new timeline type or stage brings its inline IR through its trait,
and access resolution and the backends stay unchanged.

How each earlier choice becomes an input of this one mechanism:
- **Per-site specialization (S-6):** the site's profile is an input; a site whose profile crosses its limit (a
  guard missed often enough, a new target seen) asks for re-resolution through the same path as an invalidation. A
  site that keeps changing stays generic after a fixed number of re-resolutions (mmio spike: 3 per site, 2 guard
  entries). Profile data is in guest terms and out of snapshots, so the choice is deterministic and changes only cost.
- **Configuration (old P4):** a configuration field on the route is an input; baking it registers the unit on that
  field. For the MPU at RTOS context switches, a baked unit would be invalidated at every switch, so two more inputs
  are measured on the `config` workload: a guard on the region configuration (a guarded shape whose guard is the
  configuration), or units keyed by a configuration context id (the cache key, like an address-space id, not a
  shape). Still open (the MPU question in decisions.md).
- **Expiry folded into the deadline (mmio idea 2):** dropped. Measured: the read saves 4 Ir, each acting write on a
  folded word costs a run exit (3 to 5 k Ir), so a poll gains 1.4 Ir per iteration; and a folded word whose read has
  an effect in some states gives wrong results, which the oracle caught (spikes/mmio.md "Idea 2"). One mechanism
  fewer.
- **Page flags for transfers (DMA spike):** the direct shape's page byte test, shared with translated code pages.
- **The word's timeline variant changing** (a counter stopped or started, a mode switch): access resolution chooses
  here too: it bakes the current variant and registers on it (a change re-resolves the unit), or, for a word whose
  variant changed more than a fixed number of times, emits a guarded shape whose guard is the variant (one load and a
  compare). The inline IR never chooses.
- **Faults:** an access that can fault (an MPU or SAU region, an unmapped address, a bus error a target returns) gets
  a direct or inline shape only when the baked configuration proves it can't fault; otherwise a guard or a call, whose
  fault answer carries the core's payload (model-api.md "The `Core` role").
- **Width and lanes:** the route owns the bus width conversion and its lane rule (an APB byte write copied to every
  lane, an AHB byte write as it is; ../planned/memory-access/concept.md (earlier ideas) H9), fixed when the machine is built; every shape applies the
  route's rule, the inline storage write included.
- **Aliases:** a memory reached through several windows (secure and non-secure aliases, an IRAM and DRAM view) has
  its page flags per memory page, so every alias sees them.
- **Storage words** (core spike): generated code reads a storage word from the model's packed word through a checked
  shape with its own read cap, and stores inline while a store expiry holds; the expiry is 0 when the word has
  dependents, a transfer is aimed at it, or a field output of it is connected; else the horizon of its fields
  (dependencies.md, which includes the inputs its triggers read); the generic path calls. Value and expiry live at
  independent addresses.

Every shape is exact; the choice changes cost, never an observation. The oracle: every configuration that forces a
shape off (no guards, no inline, every access generic) gives the same observations as the reference.

### P5: passes
Dead flag elimination (Arm instructions set flags that the next one overwrites), conditions computed from the
operands of a CMP or SUBS within a unit (flags spike: -2.1 % CoreMark, -6.1 % huffbench), constant folding, copy
propagation. Within one unit, at the level of single instructions and their data flow (R9); the cross-instruction
optimizations stay designed for (execution.md section 9).

### P6: backend (our own per host, R29)
Takes resolved IR and emits bytes. The encoder is measured against crates first: `dynasm-rs` (MPL-2.0, allowed for it,
R38 Q9) and `iced-x86` (MIT); an independent decoder as a dev-dependency checks every emitted form (review reuse 7).
MMIO shapes are code it emits, not calls it makes: the inline forms, the guards with fused compares, call sites that
save only the live registers.

### P7: the contract between compiled code and the machine
| Item | Legacy | Now (measured in the pinned and flags spikes) |
|---|---|---|
| guest registers | in the frame, loaded and stored per block | in the frame; the core's N flag pinned on x86-64 (pressure caps pins at about 1); more pins on arm64 |
| budget | in the frame, read-modify-write per block | in a pinned host register (R28; the backend's choice of register is per host) |
| latency met so far | not modeled | charged to the budget at the access (now.md) |
| exits | per site | shared per unit and answer kind |
| chaining | tail jump through entry cells | kept |

### P8: unit (E3) and tiers (E4)
The unit is blocks plus loop regions; whole functions stay the open option (E3). Tiers (R38 Q7): the interpreter
runs a block until it ran a threshold number of times (8 to 70 within 3 %, startup spike), then native code is
compiled on the execution thread; `compile_first()` is the reference configuration. Per-site specialization
(S-6) learning invalidates only the learning site's unit, never the whole code
cache (core spike follow-up: whole-cache flushes were the DMA rows' "recompile per iteration"); a requested stop's
resume point never counts toward compilation.

### P9: what isn't an access: traps, helpers, executable memory
- **Traps and helpers:** an instruction that needs the machine (an SVC, a BKPT that semihosting answers, WFI, an
  exception return, a system register write) is a helper call with the same answer set as an access: a value, a
  fault, a latency, a stop. A helper that makes something due answers stop; there is no separate "may make work due"
  flag (legacy's `helper_may_make_work_due` goes). Stops happen at instruction boundaries only; an access in the
  middle of a multi-word instruction (LDM, STM, a push) that faults is the core's fault model, in its pseudocode,
  and the interpreter's mid-instruction state is the core's (legacy `Resume`, reviewed as it moves).
- **Semihosting:** a host port (coding guidelines "Ports and adapters"), reached through the BKPT helper; legacy's
  `sim-semihost` carries over, reviewed as it moves. CoreMark needs it at the first milestone.
- **Executable memory:** a port with an adapter per host: W^X by a dual mapping or `MAP_JIT` toggling, and the
  instruction-cache flush arm64 needs (R4). Legacy's `CodeMemory` carries over without its Cranelift trait.

## 4. The patterns through the pipeline (paper)
| Pattern | Path | Estimate |
|---|---|---|
| A flag poll, constant address | inline: expiry compare and load | 9 (M, mmio spike, RAM 6) |
| A flag poll, HAL pointer | guarded: the site saw one target, then inline | 9 behind the guard (M) |
| B time base | `Linear` inline, the instant as `deadline - budget - rest` (now.md) | 19 (M) |
| C status reads in an ISR | as A; read effects served while `active` is false | 9 (M) for a hit |
| D pop | call: the read effect | about 15 + the handler (priced, framework-core spike) |
| E acting write | call: the write handler; the end of the operation notifies | about 15 + the handler (priced, framework-core spike) |
| E' storage write | inline store with the route's lane rule and the access type's mask, while no dependents | about 10 (priced) |
| a config write (clock gate, wait states) | call; the write invalidates the units that baked it | a recompile, rare |
| an RTOS context switch with the MPU | a guard on the regions, or units keyed by a context id | measured by the `config` workload |
| something becomes due during an access | the access answers stop; `lower_deadline` (now.md) | under 10 Ir plus the conversion (priced) |

## 5. What needs measuring
- Done: the E2, backend, pinned, startup, flags, mmio, irq, and DMA spikes.
- The framework-core spike (R38 Q1): D, E, E', and the interrupt path through model-api.md's mechanisms.
- The MPU question of P3: a guard on the region configuration, or units keyed by a context id (`config`).
- The encoder crates of P6.

## 6. Mechanisms
| Concept | Mechanism | Replaces |
|---|---|---|
| guest instructions to something executable | one decoder per guest ISA into one IR | legacy's decoder and IR (kept, reshaped: address knowledge, shapes, instants, shared exits) |
| executing IR | two executors: the interpreter (first tier) and native code from our own backend per host; a named exception to "one mechanism", because start-up code is cold (startup spike), with the oracle that every configuration equals `compile_first()` | Cranelift and legacy's tiers |
| choosing an access's shape | access resolution (P3), with profile and configuration as inputs | legacy's plan, per-site recompile logic, the three choice mechanisms of the earlier drafts |
| invalidating compiled code | compiled-unit dependents of dependencies.md, one path for invalidation and profile-driven re-resolution | legacy's code-write invalidation, per-kind recompiles |
| time in generated code | the `CycleBudget` (now.md) | the frame budget and a latency word |
| leaving compiled code | shared exits per unit and answer kind; chaining through entry cells | per-site cold exits |
| flags across units | as today (N and Z as result words, C and V as bytes); conditions computed from operands within a unit; the N pin (flags spike, R38 Q7) | none changed in representation |
| stopping a run | the stop answer of an access or a helper, and a negative budget after the current instruction (now.md); an invalidation of a running unit makes its next answer a stop | legacy's `helper_may_make_work_due`, per-site stops |
| traps and helpers | helper calls with the access answer set (P9) | legacy's helper paths |
| executable memory | a port with an adapter per host (P9) | legacy `CodeMemory` behind Cranelift's trait |
| evaluating an inline timeline twice (generated code and interpreter) | a named exception, with its oracle (model-api.md `inline-equals-evaluation`) | none |

## 7. Types
| Invariant | Type |
|---|---|
| the layout of shared state has one source | one `FrameLayout` type read by the backend and the runtime, with a contract test (lesson: a separately built layout wrote ITSTATE into unrelated fields) |
| an access's shape is one of five | a closed enum `Shape` in the IR with its reason (how an access reaches a target); the inline content is IR the target contributes, not a variant |
| a unit can't outlive what it baked | an invalidation unlinks the unit's entry cells and retires it; the registry consumes its registrations; its memory is freed when no run is inside it (model-api.md `unit-retired-after-run`) |
| access attributes are complete | one framework type with the bus protocol's attributes (P1), the fault payload the core's associated type |
| no host pointer leaks out of the runtime | baked host addresses exist only in the private runtime module, the one place with `unsafe` (coding guidelines, "unsafe") |
| profile data never changes a result | profile counts live outside the machine state and out of snapshots; every shape is exact, checked by the forced-generic oracle |

## 8. Decisions
- PL-Q1 to PL-Q4 (human yes, decisions.md): keep the IR, reshaped; access resolution as its own stage with recorded
  dependencies; bake boot-time configuration and measure the MPU's two options; the measurements in order.
- Open: the MPU question (`config` workload); the compile unit (E3); the encoder crates (P6).
