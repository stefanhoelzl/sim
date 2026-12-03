# Milestone: lean generated code

Status: started by the human (2026-12-01); features 1 and 2 done, features 1 to 4 and 6 done; features 1 to 9 done (2 and 7 spikes); waits for the human's merge decision. On
[vectors-and-speed](../vectors-and-speed/README.md), at a0f637b6e of its branch. The human decides each design note's
public API and architecture choices.

## Goal
The generated code of the translator does the guest's work with fewer host cycles, on the benchmarks where it is
nearest to QEMU first. The evidence is the [profile](spikes/lean-code.md): sim's cost per guest instruction is nearly
flat (1.3 to 2.4 host cycles, nsichneu 4.2), QEMU's is not (1.3 to 6.8, nsichneu 16.5), so the ratio to QEMU is low
where QEMU stays in its generated code.

Done when:
- feature 1's parts are built, no benchmark slower than its base by more than 3 % and its own A/A, with the cycles of all
  20 measured against the base;
- feature 3's encodings are built, measured as feature 1's;
- the budget's cost is measured on feature 1's code, its variants beside each other, and the human decides what is
  built;
- `./x gate` passes on the tip.

Out of scope: the region checks, of which feature 1 changes one displacement (the bound is
[in the profile](spikes/lean-code.md#the-bounds); the [memory-access](../memory-access/README.md) milestone redesigns
that path).

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [Less code for the same work](less-code.md): flags stored only where they are read, native shifts and `imul`, short encodings | done |
| 2 | [Spike: the budget measured](budget-spike.md) on feature 1's code: a register taken from the map, a register freed by one base pointer, one read-modify-write per block, and the bound ([report](spikes/budget.md)) | done (spike) |
| 3 | [The minimal encodings on dynamic registers](minimal-encodings.md): no REX prefix where no register needs one, no SIB byte where the base isn't rsp or r12 (dynasm writes both always), measured in cycles as feature 1 | done |
| 4 | [The budget in `r15`, the context through `rsp`](budget-register.md), the budget spike's variant 6 | done |
| 5 | [The blocks a stop compiles once, kept](stop-blocks.md): a repeated stop where flags were dropped compiles nothing (feature 1 raised the share of such boundaries from 5.2 to 7.3 %), measured with the spike's stop runner | done |
| 6 | [The carry kept across a clobbering scope](flags-in-registers.md), measured first; before feature 4, whose aha-mont64 +6.2 % it causes | done |
| 7 | [Block placement, a spike first](placement-spike.md): variants in the deterministic cache model on all 20 benchmarks (a block aligned to the next 64-byte line only where that saves a line; the cold paths in an area of their own; both), only a variant with no benchmark worse than its A/A goes on to cycles ([the cause](spikes/nsichneu/README.md)) | done (spike, [report](spikes/placement.md)) |
| 8 | [Blocks aligned to 64 bytes](block-alignment.md), the placement spike's variant 2 | done |
| 9 | The mutation run's test timeout from the group's own tests: cargo-mutants' baseline runs only the mutated packages' tests (`sim`'s 85, 0.08 s, so a 20 s timeout), while each mutant runs the group's test packages (662 tests, about 15 s); `./x mutants` measures one run of the group's test packages as its mutants run them and passes a timeout from it; then the `sim` group again | done |

## Measured
Feature 1 (63156ae23): cycles over all 20 benchmarks -7.74 % (A/A +0.04 %), host instructions -2.78 %; aha-mont64 -38.3 %,
nsichneu -14.5 %, st -11.5 %, nettle-sha256 -11.1 %; no benchmark slower
([cycles.txt](spikes/lean-code/cycles.txt)). Boundaries with a span 5.2 % to 7.3 %, a stop's cost about +3 % (aha-mont64
+19 %), Rust's instructions in the bench window +6.2 % (coremark's stops, by the diff read). Design read twelve findings,
two of them defects of the prototype's flags; diff read two findings, fixed. `./x gate` 120 s. Agents' time,
2026-12-01 22:17 to 2026-12-02 (tools/session-timing.py): one author 2.0 h, the diff read 0.1 h.

The diff read's leftovers: dynasm's redundant REX and SIB bytes on dynamic registers (feature 3); for feature 2's spike, the
budget's `[r15 + 0]` as mod 00, a byte shorter; the boundary store's 64 bytes per boundary, which
nettle-sha256's 63.4 now nears; the stops' cost, attributed per function before feature 2 builds on it.

Feature 6 (993b519ba): the carry saved in a scratch byte across a clobbering scope, 13 % of the executed scopes that keep C.
With feature 4's study code on top, aha-mont64 -3.6 % against the base before feature 4 (A/A +0.1 %), in place of +6.6 %;
alone, all 20 benchmarks -0.16 % (A/A -0.34 %, [results.txt](spikes/carry/results.txt)). Design read ten findings, the
first replacing the design; diff read two findings, fixed. `./x gate` 142 s on `main`'s tip after the rebase.

Feature 4 (444fe8ffb): the budget in `r15`, the context through `rsp` on the code's own stack. Cycles over all 20
-3.70 % (A/A +0.27 %), instructions equal; huffbench -9.2 %, statemate -7.8 %, slre -7.7 %; coremark and aha-mont64,
within their A/A in that run, -8.6 % and -2.5 % alone in 10 rounds. A stop +9 host instructions, code bytes +1.26 %, the
stack's deepest use 4 KiB, memcheck clean ([results](spikes/budget-register/)). Design read twelve findings; diff read
five, among them a weakened draft of a recorded bench test, fixed. `./x gate` 162 s.

Feature 3 (9637456a5): the shortest forms on dynamic registers, 82.6 % of 57.7 M executed redundant bytes; executed code
bytes -3.8 %, cycles over all 20 -1.78 % (A/A -0.13 %), matmult-int -8.2 %, nettle-sha256 -4.9 %; the boundary store one
boundary per 48 bytes (1.33 times the memory). Design read ten findings; diff read two, fixed; the 8- and 16-bit sizes
removed as unused (the human). `./x gate` 88 s in a quiet window (95ca22223); two gates at load 18 to 27 had a test time
out in coverage, each passing alone.

nsichneu +2.0 to +2.2 % under feature 3 ([spikes/nsichneu/](spikes/nsichneu/README.md)): block placement, not the encodings.
Feature 3 shortens 18 of nsichneu's 688 blocks; with blocks aligned to 16 bytes, 633 later ones move by 32 bytes, so hot
blocks touch other 64-byte lines (L1-I misses +1.7 to +3.0 %, op-cache misses +3.1 %); a shift of 32 bytes swaps base and
feature. Blocks aligned to 64 bytes make the layout independent of earlier lengths: L1-I misses -21 % on nsichneu and
-17 % over all 20 by the cache model, for +3.3 to +4.4 % arena bytes; picojpeg and slre lose in the model; cycles not
measured.

Feature 5 (ffdf51334): the blocks a stop compiles past stale flags kept by (key, count); blocks compiled per stop 0.0451
to 0.0005, host instructions per stop 2 522 to 2 248 (a stop every 100 cycles over all 20); the table never filled;
window cycles within the A/A ([results](spikes/stop-blocks/)). Design read ten findings; diff read three, fixed. `./x
gate` on the feature branch passed; on `profile`, every check passed, coverage only failing on `main`'s `sim-vectors`
tests timing out under load (each passing alone).

Variant 4's coremark loss ([spikes/placement-coremark/](spikes/placement-coremark/README.md)) is noise: 70 interleaved
rounds, each compared with today in the same round, give variant 4 -1.03 % (95 % range -1.98 to -0.54 %), variant 2
-0.70 %, the A/A -0.53 %; the spike's minimum of 10 rested on one fast run of today. Its real costs: +3 600 host
instructions per compiled block (+0.038 % of coremark's window) and 310 trips to the cold area in the window.

Feature 8 (every block aligned to 64 bytes): on a quiet machine, 10 rounds by round against `profile` before it
([cycles-quiet.md](spikes/block-alignment/cycles-quiet.md)): all 20 -0.14 % (-0.44 to 0.00; A/A -0.02 %), nsichneu
-7.24 %, cubic -3.52 %; nettle-sha256 +1.20 % and nbody +0.56 % past their A/A (instruction-cache set conflicts on
small code: aha-mont64's L1-I misses x16 without a cycle loss). The layout no longer depends on earlier blocks' lengths;
arena bytes +4.5 %, the model -15 % L1-I misses at every shift. Design read six findings; diff read two, fixed.

The milestone as a whole ([spikes/combined/cycles.md](spikes/combined/cycles.md)): `profile` at 0b5051827 against
`main` at a522d3f8f, 10 rounds by round on a quiet machine (load median 1.8): all 20 -10.49 % (95 % range -11.39 to
-9.85; A/A +0.03 %), no benchmark slower; aha-mont64 -40.5 %, nsichneu -23.0 %, cubic -17.6 %, st -17.2 %, nettle-sha256
-16.8 %, nbody -16.6 %, matmult-int -15.1 %; the least nettle-aes -4.6 %, ud -5.4 %. Against QEMU, from the stored
reference's wall times scaled by these cycles: aha-mont64 0.88 to 1.48 times QEMU's speed, the geometric mean 2.29 to
2.65; an estimate, not a `./x bench-reference` run.

Mutation run, `./x mutants --base a522d3f8f`, with feature 9's timeout (75 s for `sim`): `sim` 91 caught, 15 missed,
0 timeout, 19 unviable. The 15 missed are equivalent, in the encoder (crates/sim/src/exec/enc.rs): `|` for `^` in
`mov_imm` (0xB8's low bits are clear) and in `Insn::rex`, `Insn::write`, and `address`, where each OR joins disjoint bit
fields (REX's W, R, X, B; ModRM's mode, reg, rm; SIB's scale, index, base). The first run, with cargo-mutants' 20 s from a
baseline of `sim`'s tests alone, had counted 14 of them as timeouts. `sim-engine` and `sim-isa-armv8m` are outside the
mutant groups by design (testing.md).

## Decisions
- One feature for the three prototypes of the profile (P1, P2, P4); the budget is looked at after it (the human,
  2026-12-01).
- The redundant REX and SIB bytes that dynasm writes become feature 3, not a backlog item (the human, 2026-12-02).
- From the budget spike: variants 1b (the budget's `[r15]` without a displacement) and 5 (one read-modify-write per block)
  are dropped, since neither gains (the human, 2026-12-02).
- After the budget spike: variant 6, `rsp` as the context's base and `r15` the budget, is measured before the choice; the
  blocks a stop compiles once become feature 5, not a backlog item (the human, 2026-12-02).
- From the budget spike: variant 6, the budget in `r15` and the context through `rsp`, becomes feature 4. Why: as fast as
  variant 4 (a tie within the A/A) and 5 host instructions a stop against 4's 111 (the human, 2026-12-02).
- Feature 4's first step found aha-mont64 +6.2 % with the budget in `r15`: the guest carry's store and reload around a host
  flag clobber, which the budget's memory chain had hidden. The carry goes into a register first, feature 6, before
  feature 4 lands (the human, 2026-12-02).
- No cycle measurement waits for the machine's load: the runs take the quietest core and repeat where its SMT sibling is
  busy, and flag what stays noisy (the human, 2026-12-02).
- From the nsichneu investigation: block placement becomes feature 7, a spike first in the cache model, kept only without
  a loss beyond the A/A (the human, 2026-12-03).
- From the placement spike: variant 2, every block aligned to 64 bytes, becomes feature 8; variant 4, the cold paths apart,
  waits until its coremark loss (+1.9 to +2.2 %) is explained (the human, 2026-12-03).
- The cycle A/B of this milestone's remaining reports compares each variant with the base round by round (both in the
  same round, under the same load) and reports the median and a 95 % range, in place of the minimum of each; a loss is a
  range wholly past the A/A's. Why: one fast run of the base made variant 4 look 2 % slower (spikes/placement-coremark/;
  the human, 2026-12-03). The spike scripts change, no tool of `x`.
- `main`'s `sim-vectors` tests that time out under coverage when the machine is loaded stay as they are; this milestone
  changes nothing in `sim-vectors`. A gate whose only failure is such a timeout, the test passing when rerun alone, counts
  as passed, with both results reported (the human, 2026-12-03).
- Feature 8 is kept despite nettle-sha256 +1.20 % and nbody +0.56 % past their A/A in the quiet run, an exception to the
  placement rule "kept only without a loss beyond the A/A" (the human, 2026-12-03).
- The mutation tool's timeout is fixed as feature 9 of this milestone (the human, 2026-12-03).
