# Draft: the execution axis (step 4)

Status: superseded in its decisions: E1 by our own backend (R29), E2 by the E2 spike, E4 by the startup spike, E5
by pipeline.md P3; E3 (the compile unit) stays open in pipeline.md P8. Kept for the argument and for section 9
(designed for, not built); its mechanisms are listed in pipeline.md "Mechanisms". Originally: a paper comparison,
priced with the measured costs in `facts/host.md` and `facts/lessons.md` section 4. Ir = callgrind instructions on
the execution thread, x86-64 Linux (R15). "M" marks a measured figure, "E" an estimate.

## 1. The questions
- E1: which code generator: Cranelift, a hand-written backend per host, copy-and-patch, or two tiers.
- E2: what generated code calls when an access needs a model, and at what cost (the slow-path call).
- E3: how large a unit of compiled code is, and which guest state stays in host registers.
- E4: what the execution thread runs while code is being compiled, and how long it waits (R15).
- E5: what the compiled machine lets the translator bake in: structure (constant) against configuration (rare
  changes).

## 2. What each pattern needs from generated code
The design of the other axes decides what code the translator emits per access. Whatever it decides, generated code
needs these primitives:

| Primitive | Patterns | Measured today |
|---|---|---|
| a load or store at a translation-time host address | A, B, C at a constant address; E' | 9-10 per access (M) |
| a load through the software page table | RAM at a run-time address; A, B, C through a pointer | 9 (M); 30 through a stub that serves a register shadow (M, toy bench) |
| the instant of the access: block start plus the instruction's cycle offset | B, every model call | part of the 9; no 128-bit arithmetic (M) |
| a call into model code with the access, its instant, and its value | D, E, F, H, model-side effects of C | 92 floor: trampoline 42, adapter 22, call 19, for a helper that returns a constant (M) |
| ending a run at an instruction boundary when an event becomes due | interrupts | about 2 k per block exit to the machine (M) |
| a block transition | everything | 13 direct, 26 indirect, 136 through the dispatcher (M) |

The targets (`draft-targets.md`): at most 10 or 30 for served reads, at most 150 for a model call, no worse for
compute (5.3 Ir per guest cycle).

## 3. E1: the code generator
| | Cranelift | hand-written per host (x86-64, arm64) | copy-and-patch | two tiers |
|---|---|---|---|---|
| compute code | 5.3 Ir per guest cycle (M), register allocation per block | as good as the register allocator we write; a template backend without one is worse (E) | below Cranelift: no allocation across operations (E) | Cranelift's for hot code |
| model call | 92 floor today, of which 42 is the legacy trampoline's route and time work, 22 the `preserve_all` adapter (M) | a call stub per site that saves only the live host registers (E: 15-25 plus the handler) | as hand-written for the call itself | as the tiers |
| compile speed | 2.1 M per block (M), off the execution thread (R15) | fast (E) | 10-100x faster than LLVM -O0 (general knowledge) | fast first tier |
| cost to build and keep | exists; mature on both hosts | two backends, each a compiler; the instruction oracles check them | a stencil build per host | two code paths that the oracles must keep equal |

What the paper says:
- Compile speed no longer decides (R15): it only sets how long the execution thread runs slower code (E4).
- Cranelift's compute code meets its target by definition.
- The only target Cranelift could miss is the model call, and its measured floor (92) is below the target (150) even
  before the legacy trampoline's 42 are removed. A hand-written backend would gain perhaps 30-60 Ir per model call
  (E), at the price of writing two compilers.

The size of a hand-written backend: the front end already lowers to its own IR (`sim-ir`: about 20 statement kinds
and 60 operators, blocks of at most 32 instructions), and the lowering to Cranelift is about 3 k lines. A backend
per host would replace Cranelift's instruction selection, register allocation, and encoding (an encoder crate can
do the bytes), so its size is a few thousand lines per host (E), checked by the instruction vectors on both hosts.
More than today's lowering, but not a compiler from scratch.

Decision by measurement (E-Q1, human): no choice on paper. The spike of section 4 compares the Cranelift options
with a hand-emitted call site; if the hand-emitted one is far better, a second spike builds a minimal x86-64
backend for the IR that CoreMark uses and compares the compute code too.

Also visible from the facts: floating-point instructions run as helper calls today, 550-750 Ir each against 1-5
for native host FP (M); `nbody` costs 6.9 Ir per guest cycle against 5.3 for CoreMark. Either backend can emit
native FP; that belongs in the backend's comparison.

## 4. E2: the slow-path call (where the remaining cost is)
The 92 Ir floor splits into the legacy trampoline (42: route key, access time, bookkeeping), the adapter (22: saves
every caller-saved register, because Cranelift has no `preserve_most`), and the call itself (19). With a compiled
machine (E5), the route and the handler are known at translation, so the trampoline's work goes away.

| Option | How | Cost (E) | Risk |
|---|---|---|---|
| E2a | a direct call from the block to the handler's own adapter, `preserve_all`; handler address and arguments baked | 22 + call + handler, about 40 + handler | the adapters are hand-written assembly per host ABI: System V x86-64, Windows x64, AAPCS64 (today x86-64 System V only) |
| E2b | a direct call in the host convention from a cold block; Cranelift saves the live values around it | live values + call + handler | measured once: +20 % on `matmult` from callee-saved saves in every block, even when never taken (M) |
| E2c | the call in its own out-of-line function that Cranelift compiles in `preserve_all`, which then calls the handler in the host convention | as E2a, without hand-written assembly | not built yet |

Decided (E-Q2): **spike E2a and E2c** in `legacy/`'s engine (a question about generated code only, R17), with E2b
as the reference the lessons warn about, and a hand-emitted call site (E2d: a stub per site that saves only the live
host registers) as the measure of what a hand-written backend would gain.

### Case list of the spike
The spike measures the hot path with every case present, as section 6 of `draft-benchmarks.md` requires:
- the access: read and write; 8, 16, and 32 bits; constant and run-time address;
- the handler's answers: a value; a value and an interrupt that becomes due (the run's deadline lowered); a fault
  (bus error); a stall with a latency (the access completes later);
- the call site's state: 0, 4, and 12 live guest values in host registers around the call (a tight loop and a
  register-heavy loop);
- the hosts: x86-64 measured; arm64 built and tested on the instruction oracles, not measured;
- the interpreter calling the same handler, so both tiers share one handler.

Measured: the cost of each case on its own path, the cost of the common path with all cases present, and the guard
(CoreMark and `matmult`, which caught the +20 % before).

## 5. E3: the unit of compiled code
- Today: blocks of at most 32 instructions, loop regions of up to 8 blocks; guest registers live in the frame across
  blocks; carrying even the budget in a host register cost +10 % on real firmware (M), because every cold exit taxes
  the hot path.
- Larger units save transitions (11-12 Ir per edge inside a region, M) and keep guest values in host registers
  longer; they cost compile time, which is off the execution thread now (R15).

Proposal: keep blocks and regions as the unit for now; revisit when the access path's design shows how many cold
exits a block has (every model call is one).

## 6. E4: while code is being compiled
- The execution thread interprets a block until its compiled code is installed: about 230 Ir per instruction, 26x
  compiled code (M). Lockstep makes the hand-over deterministic, at a fixed latency in guest cycles (5 120 in the
  gate, M).
- This matters only for start-up and for code run for the first time after an invalidation; in steady state nothing
  waits.

Proposal: the start-up workloads decide whether a faster first tier is needed (a pre-decoded interpreter, or a cheap
first compile on a worker). No decision before they are measured.

## 7. E5: what the compiled machine lets the translator bake in
Constant (structure, known when the board is built): the targets and their address regions, the route to each, the
bus width conversion, which checks and caches lie on which master's path, the register map with each register's
handler and kind, the wiring of interrupt and DMA lines.

Not constant (configuration, changed by firmware): MPU and SAU regions, privilege, the security filters, clock
gates, cache enable, wait states, clock dividers, and the mode a register's kind depends on.

What the translator can do with each:
- structure: bake it into the code: handler addresses, register offsets, inline serving code per register kind;
- configuration: either specialize the code on it and invalidate the code when it changes, or test it in the code.
  Which one depends on how often firmware changes it: boot-time settings (wait states, clock gates) suit
  specialization; the MPU, which an RTOS reprograms at each context switch, may not. That is a question of the
  access-path axis, measured by the `config` workload.

## 8. Decisions
- E-Q1 (human): the code generator is chosen by the spike's numbers, not on paper.
- E-Q2 (human): the E2 spike runs in `legacy/`'s engine with the case list of section 4.
- E-Q3 (human): the first tier (E4) and the compile unit (E3) stay open until the start-up workloads and the
  access-path design give numbers.

## 9. Optimizations across instructions (designed for, not built)
The human allows optimizations across several instructions when the pattern is proven common and recurring, and
decided: design for them, implement none yet. In the design that means:
- the place: a pass on the IR between the front end and the code generator, which sees a whole block or region;
- the facts it needs from the IR, which the other axes keep available: for each load, what the address is known to
  reach (RAM, or a register and its kind), and for a register value, its expiry; for each store, whether it reaches
  anything but guest registers and RAM;
- no code, hook, or extension point exists until a candidate is decided (coding guidelines, "Simple over clever").

When a candidate qualifies:
- **Evidence:** the facts show the pattern in firmware from several independent sources (the catalog's 15
  projects, the corpus), with its rate.
- **Matched by meaning, not by bytes:** detection works on the IR's data flow (for example, "a loop whose only memory
  reads are of values with a known expiry and whose only writes are to guest registers"), so a different compiler
  or optimization level still matches.
- **Exact when it misses:** without a match the code runs instruction by instruction; a match changes cost, never an
  observation O1-O9.
- **Its own oracle:** the same firmware with the optimization off gives the same observations.
- **After the base:** a candidate is built only after the single-instruction framework is measured, so its gain is
  measured against a fast base (T2).

Candidates from the facts: the wrap-safe time-base read (CVR, CSR, CVR; hi, lo, hi), universal on Arm and RISC-V;
a poll loop on a value with a known expiry (102 of 579 access sites sit in poll loops, 88 more in timeout polls);
a busy-wait on a RAM tick variable that only an interrupt changes (the Cube HAL's `HAL_Delay`).
