# Feature 2: stops without patching

Status: drafted; the human agreed variant B, compiled lazily (2026-12-03); its design read's twelve findings folded in,
with the human's answers ([Changes after the design read](#changes-after-the-design-read)). Milestone:
[exceptions](README.md). Designed against feature 1's code (b5103efb3), on which the [spike](spikes/stepping.md) was
ported and measured again.

Oracle tests: b5103efb3 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-engine/tests/cuts/` `crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
A stop inside a block writes no code once the block has its stepping version, and costs at most 600 host instructions,
against today's 2 328 to 2 664, on the spike's four benchmarks (coremark, aha-mont64, statemate, wikisort), a stop every
1 000 cycles, without the generated code and the accesses. The spike's port of variant B on b5103efb3 measured 474 to
536 ([its section](spikes/stepping.md)); 600 is that with a margin. Done when:
- the target holds, measured as [The measurement](#the-measurement) says, its numbers input to the diff read;
- the oracle tests pass, and the other authors' tests change as [Tests](#tests-that-decide-done) lists, as drafts the
  human agrees;
- the windows of `./x bench` don't rise past 2 %, and `./x gate` passes.

## How
```text
 block:     sub r15, max ; js ──► Partial exit: nop5 ; ... ──► engine: compiles the stepping version, writes over the nop5
                                         └──► (from then on) jmp to the version's check 0
 version:   check 0 ; instruction 0 ; check 1 ; instruction 1 ; ... ; the block's exits
 check k:   the flags and ITSTATE to their words ; cmp r15, c_k - max ; jl ──► the Step exit at pc_k
```
- **The stepping version** holds the whole state at each boundary: every flag and ITSTATE in their state words, no
  liveness. Each check compares `r15` with the cycles the block's charge still holds there; where the deadline is
  reached, it gives those back and leaves at that pc by an exit of its own, `ExitReason::Step` (the README's "Two exits
  for two meanings"), which `ended` turns into the end of the run with its budget spent. It charges as the block does,
  so an access's instant is the same.
- **No start check of its own:** the version begins with check 0 and has no `sub r15, max ; js` and no Partial path,
  since both ways in (the partial exit's patched NOP and the table) enter at check 0, where `r15` is already the
  block's. Its max is the block's (`max(&items, &site)`, translate/mod.rs:377, which liveness doesn't change).
- **Entry at the start:** at the block's `js`, `r15` is the budget less max; check 0 fires only for a budget below 0,
  which no block entry has, so instruction 0 runs. The Partial exit's cold code starts with its patch site, a
  5-byte NOP, and writes the end of it into the context's `patch`, as the unchained exit does; the engine compiles the
  version and writes `jmp` to its check 0 over the NOP as `chain` does, only where no flush came between. The `js` keeps
  its target ([The partial exit's NOP](#the-partial-exits-nop)).
- **A run that starts inside a block** (after a stop there) finds the boundary by one lookup, in a table keyed by the
  whole `BlockKey`, the pc and ITSTATE (translate/mod.rs:744), since `resumed`, which checks ITSTATE today, goes; it
  enters there with the rest of the block charged. A boundary whose cycles are saturated isn't in the table, and a run
  that starts at such a pc compiles a block from it, as today. An entry the indirect table can name is a candidate for
  interrupts ([README](README.md#taking-an-exception)) (the human, 2026-12-08).
- **The table and its room:** each boundary's place and charge is a slot of the table (cache.rs's open addressing,
  reserved up front), one per boundary of the arena's versions, sized as `Boundaries` is today (one per 48 bytes of
  arena); a version whose boundaries don't fit flushes before it is placed, as a block's do today, so the table never
  grows and the hot path allocates nothing. `Boundaries`' block list goes with the search it served.
- **EPSR.T 0:** the block of one INVSTATE has its check 0 too.
- **A flush** forgets the versions and the table with the blocks.
- **Memory-access's patched exit** ([fast-path.md](../memory-access/fast-path.md#the-patched-exit)) writes a `jmp`
  over the 5 bytes at the end of an instruction whose access changed code. Its invariant, that no jump lands inside
  those bytes (`no_jump_into_a_patch`), holds in normal blocks as today and in versions, whose stores change code too.
  A check's flag stores come before its compare, so a recorded boundary can lie inside a changed exit's 5 bytes; no
  entry reaches it, since a change of code takes a fresh key and the flush that follows forgets the version and the
  table before any run enters again. `Translate`'s `# Safety` (exec/block.rs:178-187) and `enter`'s SAFETY comment
  (native.rs:415-419) say so for an entry at a version's boundary.
- **The smallest arena** is 512 KiB (`arena.rs` `MIN`), in place of 256 KiB (the human, 2026-12-09): the longest block
  and its version take 247 KiB, and the U585's routines about 62 KB more ([fast-path.md](../memory-access/fast-path.md)).
  The invariant `block-fits-arena` (specs/planned/handler-tier/translator.md:171 at `983c36404`, lib.rs:693-701) covers a block and its version,
  with a test of the longest version.
- **The block map** (`__private::blocks`, lib.rs:323-355), which the profile reads (sim-model-bench
  examples/shared/profile.rs), lists each version as a block of its own.

## The measurement
The target is per stop, so `./x bench`, which runs each benchmark to its end without a periodic stop, doesn't measure
it. The spike's runner, [steps.rs](spikes/stepping/steps.rs), in sim-model-bench's examples, stops every 1 000 cycles,
about 20 000 times, on the competitor build's ELFs (`build.py --bench cpu-only`, through `uv run --no-project`, since
`./x` has no command for it), under callgrind with `--smc-check=all`; [agg.py](spikes/stepping/agg.py) splits the host
instructions per stop. The author runs it on the four benchmarks before and after, and the diff read checks the
numbers.

## Mechanisms
Adds the stepping version, its exit `ExitReason::Step`, and the table of its boundaries. Replaces and deletes:
- the stop by a patch: `Arena::divert` and `restore`, the stop routine and `ExitReason::Stop`, `Translate::stopped`'s
  `HostFlags` argument (always the default without the stop, lib.rs:874), `HostFlags`, and the context's `flags`
  (native.rs:100);
- the resume by a search: the resume stub, `Translate::earlier_keys` and `resumed`, `EARLIER_KEYS` and its
  `ArrayVec`, `Engine::holding` and `resumed`, and `native::state_of` (native.rs:563-565, which says this feature
  deletes it);
- the boundary records of normal blocks: `Boundary::span`, `Boundaries::inside` and `find`, `Inside`, and
  `Boundaries`' block list; the emitter's `Stale` and `dropped`;
- the spans: `translate_first`, the kept blocks (`__private::with_kept`, `KEPT`), `cache::Span`, which leaves the
  cache's `Key` trait one implementation (cache.rs:26-133, folded into the cache), `Placed`, `take_back`, and
  `Arena::end`.

What stays only for a store that changes code (`ExitReason::CodeChanged`): `Translate::stopped` with the boundary's word,
and `CPUID` after a patch and at a run's start. The invariant `no_jump_into_a_patch` and its check stay, extended to
versions. Docs that follow: fast-path.md:221-222 ("the engine's stops patch the same 5 bytes"), exec/block.rs:20-23,
boundaries.rs:1-4, cache.rs:199-202, and specs/planned/handler-tier/translator.md:171 at `983c36404`.

## Public API
None. Crate interfaces: `Translate` gains the stepping translation and loses `earlier_keys`, `resumed`, and
`translate_first`, and `stopped` loses its `HostFlags`; `BlockOut` gains the stepping check; `ExitReason` gains `Step`
and loses `Stop`; `Boundary`'s word is the key's and its `span` goes; `HostFlags` goes; `arena::MIN` is 512 KiB, which
the `with_arena` seam's documented bound and edges.rs:28 follow.

## Tests that decide "done"
- **The oracle tests**, unedited, but the ISA vector harness's arena (crates/sim-isa-armv8m/tests/isa/main.rs:1038),
  256 KiB to 512 KiB, a draft the human agreed (2026-12-09): its setup follows the smallest arena, no expected outcome
  changes.
- **Exactness carried over:** every assertion of today's tests that compares a stop's or a resume's state with the run
  at cap 1 (`at_cap_1`, state equality) keeps its expected values, in the test that replaces it where its test goes.
- **Other authors' tests that change** (the human agrees each as a draft, 2026-12-09):
  - sim-engine, the 24 the port failed ([results.txt](spikes/stepping/results.txt), lines 290-313): their counts of
    blocks, entries, patches, and flushes, the block map, the written flag, `enter`'s value, and the smallest arena's
    size are rewritten by behavior (the engine's `stats` where a count is the behavior) or follow 512 KiB; the tests of
    the kept spans (`stops::kept::*`, `with_kept`) and of the spans (`a_span_of_46_instructions_is_exact_and_compiled_once`,
    `a_span_placed_in_a_full_arena_flushes_it_and_is_exact`) go with their mechanism, their exactness carried over;
  - sim-isa-armv8m: `stale_spans` (translate/tests/stops.rs:339), the `translate_first` test (flag_words.rs:524),
    the `resumed` test (stops.rs:471), and the spans' tests (less_code.rs:56, :222) go with their mechanism; the
    `no_jump_into_a_patch` checks (stops.rs:305, stops/native.rs:63), whose `seen[1] > 0` looks for normal blocks'
    boundaries, check versions instead, through a test seam that calls the stepping translation directly.
- **The author's own**, against cap 1: a fault, a change of code (the patched exit inside a version), and a flush inside
  a version; a resume after the state changed from outside; a run starting at a saturated boundary; a sleeping core's
  run (feature 1's check at a run's start) across a version; memory compared, not the registers alone; repeated stops
  that compile and allocate nothing; the longest version in the smallest arena; the block map listing a version.
- **The measurement** above.

## Risks
The port's figures, on b5103efb3 ([the spike](spikes/stepping.md)):
- A version costs 9 455 (nsichneu) to 29 960 (statemate) host instructions at its first stop, and pays off after about
  7 to 14 stops in its block; over a run, B is cheaper than patching after 1 000 to 2 000 stops, but on nsichneu, where
  620 of 642 blocks get a version, it is still 1 395 per stop behind at 2 000 stops.
- The arena's code grows 1.59 to 1.99 times on the four benchmarks, 2.27 on nsichneu; code that changes often compiles
  its versions again.
- Wall time per stop, a stop every 100 cycles, at a load of about 22 on 16 cores: product 352 to 404 ns, B 111 to 138.
- The spike measured periodic stops without a handler between stop and resume.
- The first stop in a block compiles its version and patches its partial exit's NOP, which writes code once.

## Changes after the design read
The design read's twelve findings (2026-12-09), folded in, and the human's answers: the smallest arena 512 KiB; the
other authors' tests as drafts, by name, their exactness carried over. The others: the measurement's runner named; the
deletion list completed; no start check in a version and the `js` patched as `chain` patches; the boundaries in the
reserved table, which flushes when full; the exit `Step`; the invariant's real reason with the safety texts; the block
map; "a run that starts at"; the stale docs; the crate interfaces.

## The partial exit's NOP
Decided by the human, 2026-12-10, after the merge: the partial exit's cold code starts with a patch site, the 5-byte
NOP of [nop-exit.md](../memory-access/nop-exit.md), where the check's `js` leads; `stepped` writes `jmp` to the
version's check 0 over it through `Arena::patch`, and the `js` is never written. This replaces the rel32 patch of the
`js` (`Site::Check`, `Arena::point`), so every patch of the engine has one shape, a whole jump over a NOP, and the
invariant `nop-exit` covers both sites. The block's way into the version is one jump longer: `js` to the cold code,
then the `jmp`.

Why, though nothing measured a stale state: the spike on branch `step-site` (not kept; its prototype a75b97c44 and
the runner `steps`) counted whole-process `bp_de_redirect:u` of coremark, statemate, nsichneu, and aha-mont64 with a
stop every 100 or 1 000 cycles or none, 5 interleaved runs of each against its base, at a load of 6 to 45. No run of
either reached the 10 to 30 M of feature 19's stale state: the base 0.14 to 4.7 M, the prototype 0.10 to 6.9 M, the
two overlapping in every kernel and period (the prototype higher on coremark at 100, 1.6 to 2.2 M against 0.7 to
1.7 M, lower on statemate at 100, 0.12 to 0.24 M against 0.49 to 0.55 M). Its `./x bench`: the generated code
+0.00 %, the Rust -1.9 to +0.2 %.
