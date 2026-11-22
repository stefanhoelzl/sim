# Draft: MMIO as a first-class part of the design (ideas to explore)

Status: the ideas and the holes H1 to H12, kept as the source of the drafts that took them up. Where each went:
1 and 9 the served-value layout (mmio spike), 2 dropped (pipeline.md P3), 3 now.md, 4 and 8 model-api.md, 5 and 7
and 11 advance.md, 6 model-api.md "Transfers", 10 dependencies.md and pipeline.md P3. Their "Mechanisms" and
"Types" sections are there. Originally built on `facts/`, the targets, state-time, and pipeline drafts, and the
spikes.

The principle, from how a chip works: a register is flip-flops; a read is wiring from state, with no logic
running; logic runs only at events (a clock edge, a write, a request). So in the simulator: **a peripheral's
registers are memory with time attached; models are engines that run only at events; every access is compiled
code, by every master.**

```text
 guest page of a peripheral ──► host page: register words in guest layout (values)
                             └─► shadow page: per word, its form data and expiry
 read  ──► load the value (and the form's few instructions)       no model code
 write ──► the word's write form inline; effects go to the model's queue
 model ──► an engine: runs at its events, at a read past an expiry, or to drain its queue
```

## 1. Register words in host memory, in guest layout
Each peripheral's register block is a host memory page laid out exactly like the guest's, holding the current value
of every word. A shadow page beside it holds each word's form data and expiry.
- A read at any address, constant or run-time, is the RAM fast path plus the form: the page table already finds the
  page; sub-word reads are host sub-word loads (lanes for free); an unaligned access splits as it does for RAM.
- Even without per-site specialization (S-6), a pointer access then costs about what a constant one does: the page
  table walk is the same 9 Ir as RAM, plus the expiry compare.
- It extends what legacy's register image did for constant addresses to every address and every master.
- Measure: a pointer poll against the constant-address one; the cost of the shadow page in cache lines (R26).

## 2. Expiry folded into the run's deadline
Dropped after the mmio spike's measurement (pipeline.md P3): 4 Ir saved per read, a run exit per acting write, wrong
results on words with state-dependent read effects.
Today's design compares each served read's expiry with "now" (about 3 instructions per read). Alternative: the run
never goes past the earliest expiry of any served word that a read could hit, so no read checks anything: a served
read is a plain load.
- The budget check that every unit already does then covers every served value at once.
- Cost moves from reads to expiries: each expiry ends a run (a block exit). That wins for polls (thousands of reads
  per change) and loses for values that expire often and are rarely read (a flag at 100 kHz nobody polls).
- A hybrid: expiries far ahead go into the deadline; a word whose expiries come often and whose reads are rare keeps
  the inline check. The choice per word comes from counts in guest terms, so it stays deterministic.
- Measure: reads per expiry on the workloads (pattern A: thousands; B: counters are linear, their expiry is the
  wrap); run exits per guest ms with and without.

## 3. "Now" for free from the budget register
Taken up in now.md: one source of "now", the latency charged to the budget, no latency word.
With the budget pinned (measured: 0 Ir, more fused pairs), the instant of an access is `deadline - budget + offset`
plus the latency word: one or two instructions, no frame load. The time-base pattern (B) and every call site need
"now"; the budget register makes it cheap. The pinned spike measured the budget for compute only; for MMIO it
matters more.

## 4. Write forms, like read forms
Most acting writes change only the register file: masks, W1C, set/reset registers (BSRR updates ODR), toggles,
clear-on-write. An open set of **write forms** (the same trait idea as read forms, R22) describes them as IR, and the
backend emits them inline: BSRR becomes a load, an and/or, a store, and the marks of dependent words, about 10
instructions instead of a call (about 15 + the handler).
- Only effects beyond the register file need model code: starting an engine, a DMA request, an output change
  someone observes.

## 5. Effects as a queue the model drains (posted actions)
Superseded by advance.md: a deferred effect is an entry in the model's pending set, not a second queue.
An acting write that starts something observable only later (a USART transmission, a timer start) appends
(word, value, instant) to its model's queue: a few stores. The write also expires the served words that depend on
the model, so the next read of any of them runs the model, which drains its queue first (catch-up, lesson "a lazy
advance processes everything due up to now"). An effect with an observable consequence at a known instant (an
interrupt line) schedules that instant as the deadline.
- Exactness holds because nothing can observe the model's state except through a read (which drains), an event
  (which the deadline brings), or another master (whose access drains too).
- Lesson to respect: legacy's posted stores cost 6.5 k to 59 k Ir because they copied state and walked everything at
  landing. Here a post is an append and a drain is the model's own catch-up.
- Measure: the write patterns E and F, and an ISR that writes then reads.

## 6. Every master through the same pipeline
DMA beats, exception stacking, and the debugger are masters too (facts/chip.md section 4). Their accesses go through
the same access resolution and the same shapes:
- **DMA compiled:** when firmware enables a channel, the framework compiles a transfer unit for it, like a block
  for the CPU: a copy loop with the resolved shapes of source and destination (RAM direct, a served word inline, a
  write form inline, a call where needed), bounded by the same deadline. Bulk mode is that loop; per-beat timing
  where a beat is observable is the same loop with a budget per beat.
- **Exception entry compiled:** the core describes entry and return in IR (stacking stores, the vector load, the
  priority decision), transcribed from the architecture's pseudocode, and the backend compiles it once per
  configuration; one mechanism, not a Rust path next to a generated one (coding guidelines).
- Measure: the DMA workloads (H, F) and the interrupt workloads (T, C); the 33.7 k per interrupt today.

## 7. Interrupt lines as served values
Taken up in advance.md: outputs are views, and pushed consumers put them on one agenda.
An interrupt line is a function of state (flag AND enable): a served word of the model with its expiry. The NVIC's
"is anything pending above the current priority" is a served value of the NVIC over those lines. A change that makes
an interrupt due lowers the deadline (idea 2), so taking an interrupt is a run end at an exact boundary, with no
polling of lines.

## 8. The model API follows: declare registers, write engines
For a peripheral author this means: registers and their read and write forms are declared (from the SVD plus the
spec: storage, masks, W1C, set/reset, counters), and the framework decides inline against call; Rust code is only
for the engines (state machines, protocols, timers) and runs only at events. The `#[model]` macro emits forms as IR
and engine entries in the handler shape (one entry per word and access kind). This is public API, so it goes to the
human word for word once the mechanisms are measured.

## 9. Cache layout of peripheral state
A peripheral's hot words and their shadow entries fit in one or two cache lines; the queue and the engine state sit
apart (R26). Peripherals that firmware polls together (USART status and data) share lines.

## 10. Everything invalidated by one mechanism
Routes, configuration, forms, code writes, per-site specializations, the per-word choice of idea 2: all are
dependencies of compiled units, recorded by access resolution and invalidated by their single writer (PL-Q2). No
second mechanism for any of them.

## 11. Work only for observers (human: tracking is also there to avoid unobserved work)
Taken up in advance.md: interest on a pushed input puts the output on the agenda; nothing else schedules.
Every output (an interrupt line, a DMA request, a pin, a wire to a partner) carries an "observed" bit that its
consumers keep: the NVIC while the interrupt is enabled, a DMA channel while it selects the request, a host
attachment, a listening partner. A producer schedules an event only for an observed consequence; otherwise its
state stays lazy, and a read catches up first, so the value is exact. A change of interest is an observation point:
the consumer's write (an NVIC enable, a channel's request selection) makes the producer catch up and reschedule, and
pends at once if the line is already high. "Does anyone care" is one load, the watch-mirror test reactive state
measured. It pays for configured but unobserved peripherals (timers with their interrupt off, polled flags, idle DMA
channels, unattached pins); interrupt-driven code observes almost everything. It also bounds H5: a post schedules
only what is observed. Measured in the mmio spike (events and model runs per guest ms, interest on against eager).

## Holes the review found (fresh reviewer of the spike brief, 12 findings)
Open design questions; the spike builds none of ideas 2, 4, 5 as mechanisms until they're answered.
- **H1, fold against writes (ideas 2, 4, 5):** a folded read is a plain load, so a write that changes a folded word
  can only reach the next read by lowering the deadline to now: a unit exit per acting write in ISR shapes (status
  read, W1C, status read). The alternative, re-deriving at the write, needs writer-side sets, which fail.
- **H2, keeping the deadline minimum:** the minimum over all folded expiries without a loop over models or words;
  a minimum that moves later; a fold expiry nobody reads is the event S-2c rejected (1.8-3.1 k Ir); the per-word
  choice needs a default, hysteresis, and invalidation of code that baked it, independent of slicing and snapshots.
- **H3, one source of truth for "now":** latency met charged to the budget or kept in the latency word, not both;
  a deadline lowered in place rebases the budget so "now" stays the same.
- **H4, which words a post expires (idea 5):** the effect hasn't run, so its write set is unknown: a loop over the
  model's words (rejected) or a queue test on every read of the model (a cost on the hit, impossible under fold).
- **H5, consequences outside the model (idea 5, O4):** a posted DMA enable writes RAM that the CPU reads on the RAM
  fast path; a sender's output is a partner's input. Each post lowers the deadline to its earliest observable
  consequence, often one kernel cycle away under the timing convention, so the queue may save little.
- H4, H6 and H7 are answered in advance.md ("Served values end at the next trigger", "Order and determinism",
  "Outputs and the agenda"); H5 stays open there. H3 is answered in now.md.
- **H6, drain order:** drains merge queued entries with due events in instant order, across models with a global
  order; resets, clock changes, and disables between post and drain.
- **H7, an interrupt only the drain can compute:** a later write before the drain moves or cancels it; a lowered
  deadline must cost only an exit, never a spurious pend.
- **H8, write forms' hidden effects (idea 4):** a W1C lowers an interrupt line; a DMA access clears a request; an
  enable raises a line that must pend at that instant; BSRR changes an observed pin; masks depend on state (fields
  protected while enabled, locked configuration).
- **H9, lanes:** an APB byte write acts as the byte copied to every lane; AHB peripherals take real byte writes.
- **H10, open forms at run-time addresses (idea 1):** the generic path can't inline forms it doesn't know, so it
  dispatches per form (a stub, about the 30 Ir floor); "a pointer access costs what a constant one does" holds only
  with per-site specialization (S-6). Run-time stores must never land raw on a register page.
- **H11, several peripherals in one 4 KiB page:** the U585 uses 1 KiB slots; clock gate, reset, security, snapshot
  ownership, and cache lines differ per peripheral within a page.
- **H12, other readers:** a debugger peek reads views, not page bytes; a DMA read drains and applies read effects;
  snapshots cover page values, shadows, expiries, and queues.

## What these change in the earlier drafts
- S-2b (expiry compare per read) becomes one of two options per word (idea 2).
- S-4 (writes call the model) becomes write forms plus the queue (ideas 4, 5).
- The coupling axis (core, interrupts, DMA) is mostly ideas 6 and 7.

## Questions for the human
- MC-Q1: which ideas to explore first? Proposal: 1, 2, 3 together (the read path), then 4 and 5 (the write path),
  then 6 and 7 (masters and interrupts).
- MC-Q2: fold them into the served-value spike (agreed, ST-Q4), which then measures the read path and the write
  path as one design, on the bench board's `reads`, `writes`, and `interrupts` images?
