# Feature 8: every part of an ISA vector's case is systematic

Status: done (b1ed5e4f5, gate passed; landed with two citation and name fixes). Agreed by the human (2026-12-03) with the regeneration; the design read's thirteen findings folded in. Spike
first. Milestone: [fast-tests](README.md). After feature 5, before feature 6.

## Goal
Done when a rule chooses every part of a case and no draw is left in the generator's cases; both oracles agree on
every stored vector and the translator passes them; the new set catches what the old one (56 298 vectors) does; and
the generator, CLI, and parallel tests are under 100 ms of CPU.

## The parts
| Drawn today | Rule (the spike proposes the values) |
|---|---|
| memory words | f(address, level): an edge fills every word, each irregular level a function of its own, the instruction's bytes last; only touched words computed; a word loaded to SP a multiple of 4, to the pc a valid target; lanes of both signs; no byte a store writes |
| R0 to R14 not set by the row | distinct markers, both signs, varied low bits, within the register's role |
| irregular operand values | a list of values, each with the fault it shows; each value is a level of its operand's column, so the design pairs it with every level of every other column (the human) |
| PRIMASK, FAULTMASK | levels of the rerun of a case that completed with both 0 (QEMU aborts on a lockup) |
| NZCV, Q, GE, CONTROL.SPSEL with MSP not PSP, BASEPRI, ITSTATE and its flags | a column where the instruction reads it (DDI0553 cited); where it preserves it, both values across the encoding's rows |
| a base's offset 0 to 3, its crossing, a base that is its own index, index sign and shift, a target's bits 0 and 1, the pc mod 4 | columns of their classes |
| monitor of LDREX and CLREX; of a store-exclusive | presence, address, size as levels; its own address and size, as today (FAILED_APPROACHES) |
| levels of the IT, unaligned, triple, `again`, and replacement rows; a register shift's upper bits; the word's other bits | by the row's index, as columns |
| 8 attempts | alternatives listed per drop reason |
| undefined words and their states | a covering of their free fields, and the state rules above |

## The detection check
Every mutant the old set catches, the new one catches, with the number of vectors that catch it. The list is committed
before any new vector exists and by a separate agent, not the author (the human): the bugs of
vectors-and-speed/spikes/systematic-vectors/plant.py, faults on the parts replaced here (byte lanes, preserved Q, GE,
NZ, the monitor, a crossing base, the SP bank), and mechanical ones. One translator commit, one runner, the old set
from git. Again over all classes after the regeneration.

## The spike
ADD (register), LDR (register), LDRSH (register), LDM, STM, SEL, SDIV, MLA, MSR, LDREX, STREX, B, undefined: the
rules' values; vectors a class, old and new; the old pairs counted on both sets, new columns apart; drops and their
reasons; the detection check; the generator tests' CPU. It stops at a lost mutant and
reports.

## Then
All classes but WFI into another root (fp_*.json and stkof.json stay); the old files and pins replaced in one commit:
plan/tests.rs:844, :1205, :1326, generate/tests.rs:410, and the counts of generate/tests*.rs, which this note lets the
author edit, new values from the oracles and the rules, never from a run of the generator. Every disagreement record and
queue line stays, re-run on both oracles, those that now agree listed for the human; new ones get ids that can't collide (`record` skips an existing id silently).
Removed: `windows`, `Parts`, `Prepared.seed`, `Run.rng`, `TRIES`, `CHOICES`, `ATTEMPTS`. Docs: testing.md (hash and
regeneration), tests/vectors/README.md ("Everything else of a case", "Protected path").

**The tracing oracle is a type** (the human): the generator takes one oracle that traces its accesses and the others,
not a list whose first traces. `Oracle::accesses` is no longer optional, the check at generate.rs:158 and the empty
fallback at :487 go, and so does sim-vectors-unicorn's test of the order. Crate interfaces; the author reports their
signatures before building.

## Tests that decide "done"
The detection check; each part's rule has a unit test; markers, lists, and memory words are distinct; a rule's change
touches only its encoding; 1 and 8 threads give the same bytes; `./x vectors check`; `./x gate`.

## Risks
A fixed value is one sample: value-dependent faults (lane carries, saturation against the immediate, quotients) are
found only where a column or list names them.

## Decisions (the human, 2026-12-03)
- No limit on the number of vectors and none by time: what a list value, a column, or a kind of row catches decides.
  Why: the 320 ISA tests take 10.4 s summed of the coverage run's 176 s, about 1 s of its 12 s of wall time. The
  spike reports, per list value and kind of row, its vectors, its new pairs, and the mutants only it catches; the human
  drops what adds nothing. Each ISA test stays under 100 ms, split by kind of row where it doesn't.
- The spike's rules are taken (4975b690c, faede2a78), and so is the rule changed after its first detection run
  (6936b49d8: a row without effect, as with a failed condition, shows no pair of other columns; DDI0553 §C1.3.3,
  §C2.4.230, §C2.4.126). The spike: 13 classes, old 109 mutants caught, new 110, none lost; 3874 vectors became 5748,
  79 332 over all classes. Its author had seen about 30 mutants' texts (P01 to P20, T001 to T009, T012) before choosing
  the values. Nothing is dropped on the spike's numbers alone.
- The undefined words the oracles disagree on (23, second halfword 11x0...0, like BLX immediate) are decided from
  DDI0553 first; none is stored, and no ruling written, before the human sees that citation.
- `items/tests.rs` and `classify_fields` stay: every committed word classifies back to its encoding and levels. The
  spike had deleted them.
- Why sim-vectors is slow under coverage: threads of a process share the counters, and `windows` and `next_u32` hit the
  same few (95 % of the cycles). One test of 8 threads: 3.35 s of CPU on all CPUs, 0.53 s on one, 0.15 s uninstrumented,
  with 25 % more instructions.
- The built set (73b5a14a2: 82 876 vectors, 246 of 266 mutants caught, none lost; the translator passes all) replaces
  tests/vectors/thumb's format A files after the diff read.
- The BLX-like words (hw1 11110xxx, hw2 11x0...0, bit 0 clear): nothing stored and no ruling; they go into the
  hardware-capture queue. Why: DDI0553 rB.z §C2.3.4 has no row for them, and §C1.4.1 IFLRZ makes an unallocated
  instruction UNPREDICTABLE or UNDEFINED as it is described; the lead found neither description. The other undefined
  words rest on the same inference, with both oracles agreeing.
- SMLAD and SMLADX: a ruling for QEMU's Q flag [§C2.4.188: `result = product1 + product2 + SInt(R[a])`].
- The 1948 undefined words stay: a decoder that accepts too much is a fault the mutant list hardly holds.
- The lost states of the set at ae877316c: MSP = PSP comes back as a state alternating over the rows; YIELD gets a ruling
  (NOP-compatible, §C2.4.493; QEMU's step runs the next instruction too), PLD and PLDW too if DDI0553 says the same;
  undefined words stay in IT blocks; fewer, chosen branch distances are accepted.
- (Replaced below.) A sample of cargo-mutants on sim-isa-armv8m (a tenth of its 2892), the same on both sets;
  the hand-made list isn't run again, and nothing of either becomes permanent.
- Tests are grouped by instruction, then encoding, never by number: one test per encoding in place of 16 parts.
- The author may read its own disagreement records with a read-only script (the human, after a refusal).
- PLD and PLDW get a ruling where the oracles disagree: they complete and only the pc moves [§C2.4.140, §C2.4.141:
  the operation writes no register, flag, or pc; the effect is the memory system's]. The 10 records read: QEMU jumps to
  0 and leaves the Thumb state on PLDW.
- PLDW with Rn 15 [§C1.4.1 RJMVZ: PLD (literal)'s bit 21 is (0)] and PLD, PLDW (register) with Rm 13 or 15
  [§C2.4.141] are UNPREDICTABLE in the rules; 20 stored vectors had them. Where the translator's verdict disagrees, the
  author reports and changes nothing in the translator.
- The last detection check is a regular cargo-mutants run on sim-isa-armv8m with its own tests, a tenth of its mutants,
  on the new set only (the human): every missed mutant is judged on its own, equivalent with a sentence, a gap closed
  by a rule, or a gap into the backlog. No comparison with the old set; the hand-made list's runs and the state
  comparison stay the evidence that nothing was lost.
- The translator follows DDI0553 for PLDW with Rn 15 (the human: fixed in this milestone): its decode gives
  `Unpredictable::Encoding`, which the Cortex-M33 model resolves as it does every encoding the TRM doesn't name
  (crates/sim-model-cortex-m/src/unpredictable.rs:10-15, UNDEFINSTR after the condition); no new public item. A commit
  of its own, before the regeneration; its rule test, translator tests, and the ISA vectors pass with it.
- The mutation run goes in rounds of about an hour (shards of a tenth), each judged before the next, until the human
  stops it (the human).
