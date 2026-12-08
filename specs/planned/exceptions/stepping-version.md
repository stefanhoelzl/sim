# Feature 2: stops without patching

Status: drafted; the human agreed variant B, compiled lazily (2026-12-03). No design read yet. Milestone:
[exceptions](README.md). Designed against memory-access after its feature 18 (11d33ff42), which changed the engine
since the [spike](spikes/stepping.md) measured it on feature 8's code.

Oracle tests: 11d33ff42 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-engine/tests/cuts/` `crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
A stop inside a block writes no code once the block has its stepping version, and costs fewer host instructions than
today's patching on the spike's four benchmarks. The target per stop is set from a measurement of today's product and of
the port on 11d33ff42, before the design read: the spike's 382 to 436 against 1 563 to 1 927 were on feature 8's code
and don't carry over. Done when the target holds, the oracle tests pass, the windows of `./x bench` don't rise past
2 %, and `./x gate` passes.

## How
```text
 block:    sub r15, max ; js ──► partial ──► engine: compiles the stepping version, points the js at it
                             └────────────► (from then on) stepping version
 stepping: check 0 ; instruction 0 ; check 1 ; instruction 1 ; ... ; the block's exits
```
- **The stepping version** holds the whole state at each boundary: every flag and ITSTATE in their state words, no
  liveness. Each boundary compares `r15` with the cycles the block's charge still holds there; where the deadline is
  reached, it gives those back and leaves at that pc. It charges as the block does, so an access's instant is the same.
- **Entry at the start:** `r15` is the same at the block's `js` and at the stepping version's first check, so the `js`
  leads there directly, patched once, where both have the same max.
- **A run that starts inside a block** (after a stop there) finds the stepping boundary by one lookup, in a table reserved
  up front and keyed by the whole `BlockKey`, the pc and ITSTATE, since `resumed`, which checks ITSTATE today, goes; it
  enters there with the rest of the block charged. A boundary whose cycles are saturated isn't in the table. A branch to
  such a pc compiles a block from it, as today; an entry the indirect table can name is a candidate for interrupts
  ([README](README.md#taking-an-exception)) (the human, 2026-12-08).
- **EPSR.T 0:** the block of one INVSTATE has its one check too.
- **A flush** forgets the stepping versions and the table with the blocks.
- **Memory-access's patched exit** ([fast-path.md](../memory-access/fast-path.md#the-patched-exit)) writes a `jmp`
  over the 5 bytes at an instruction's boundary where an access changed code. It needs the invariant that no jump lands
  inside those bytes (`no_jump_into_a_patch`), which this feature keeps: in normal blocks as today, and in stepping
  versions, whose stores can change code too; each stepping boundary starts with its check of at least 5 bytes.

## Mechanisms
Adds the stepping version and the table of its boundaries. Replaces and deletes: `Arena::divert` and `restore`, the stop
routine and `ExitReason::Stop`, the resume stub, the search back (`Translate::earlier_keys`, `resumed`), the boundary
records of normal blocks, spans with `translate_first`, the kept blocks (`__private::with_kept`, `KEPT`), and
`take_back`. `Translate::stopped` and the boundary's word stay for `CodeChanged`, as does `CPUID` after a patch and at a
run's start. The invariant `no_jump_into_a_patch` and its check stay, extended to stepping versions.

## Public API
None. Crate interfaces: `Translate` gains the stepping translation and loses the methods above; `BlockOut` gains the
stepping check.

## Tests that decide "done"
- The exactness assertions of `crates/sim-engine/tests/unit/stops.rs` and the properties against cap 1, unedited.
- Tests of today's layout or compile counts (25 under the spike, [list](spikes/stepping.md#the-products-tests)): each
  is rewritten by behavior or deleted with its mechanism, as drafts the lead takes over.
- The author's own, against cap 1: a fault, a change of code (the patched exit inside a stepping version), and a flush
  inside a stepping version; a resume after the state changed
  from outside; memory compared, not the registers alone; a run whose repeated stops compile and allocate nothing.

## Risks
Each figure is the spike's, on feature 8's code (cfaf4ed0a and 142c3b848), to be measured again after the port.
- A version costs 9 000 to 27 000 host instructions at its first stop, and pays off after about 8 to 25 stops in its
  block.
- The largest stepping version must fit the smallest arena, and the buffers of `BlockOut`.
- The arena's code grew by 1.6 to 2.1 times; code that changes often compiles its versions again.
- The spike measured periodic stops without a handler between stop and resume.
- Under the spike's variant B, `compile_rules` of sim-isa-armv8m timed out on a loaded machine, as one test did without
  it; against fast-tests' limit of CPU per test, the port measures it.
- The first stop in a block compiles its stepping version and patches the block's `js`, which writes code once.
