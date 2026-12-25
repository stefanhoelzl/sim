# Feature 3t: the speed comparison per benchmark

Status: design note, drafted by the lead (2026-12-25); the human agreed the change (2026-12-25,
[the milestone's decisions](README.md#decisions)); design read done, its eleven findings in. Milestone:
[dma](README.md). No public API: `tools/` and the gate are tooling. A small, well-specified task
([process](../../process/README.md#decisions)).

## Goal
`./x bench REF` and the gate's speed line compare a tree's host instructions with another commit's per benchmark
([the comparison](../../architecture/benchmarks.md#x-bench)). One changed ELF of a benchmark that both hold makes the
whole comparison "not comparable" (`bench.differs`, tools/bench/bench.py:201-207; `speed.judge`,
tools/gate/speed.py:61-62). Feature 3b changes 14 ELFs, later features more, so from 3b to the milestone's merge no
benchmark would be compared. Done when:
- a comparison with `REF`'s, the tree's, or `main`'s file skips only the benchmarks both hold whose ELF differs, and
  compares the others as today; `./x bench` without `REF` skips the same way, since it only prints;
- a skipped benchmark's row has no change and no mark, in the text table and in the Markdown of the job summary; below
  the table one line each gives its numbers: `<name>: ELF changed: generated <old> -> <new>, rust <old> -> <new>,
  window <old> -> <new>`; the sum row is over the compared benchmarks alone and is named `common`; the Markdown's
  title counts no skipped benchmark as a rise or a fall;
- the gate's speed line reads `against main: N of M rise more than 2 %, the worst ...; K with another ELF: <names>;
  J new`, M the compared benchmarks, the names cut after five with their count, J the benchmarks `main`'s file lacks;
  the full list goes to the check's log and to `target/gate-speed.md` through the notes;
- the tree's own file stays strict: `bench/numbers.toml` whose tools or `[elfs]` differ from the measured ones, or
  whose numbers are stale, still fails the speed check with "write it anew";
- other tools (rustc, valgrind, the host flags) still make a whole comparison "not comparable";
- the docs say so: `specs/architecture/benchmarks.md` ("The comparison", "The gate's speed check", and how a later
  feature compares equal ELFs, below), `specs/architecture/testing.md`:146-149, and the docstrings at bench.py:10-14,
  bench.py:202, and speed.py:4-8;
- `./x test-tools tools/bench tools/gate` and `./x gate` pass.

## How it works
- `bench.differs(a, b)` keeps both its parts, tools and ELFs, for the tree's own file: the first test of
  `speed.judge` (speed.py:59) stays `differs(tree, measured) or stale(tree, measured)`.
- `bench.changed(a, b)`, new, answers the benchmarks both hold whose ELF hashes differ. A comparison with another
  commit's file refuses only for the tools: `bench.comparable` (bench.py:218-223), `speed.judge`'s second test
  (speed.py:61), and `speed.check` (speed.py:107-115), which decides whether `table` and `markdown` get a base and
  builds the notes.
- The skip is decided once, in `bench.rows` (bench.py:279-295): a skipped benchmark's `moved` is None and its row is
  marked, so `bench.table` and `bench.markdown` (bench.py:308-326) follow, and the sum leaves it out.
  `speed.rises` leaves it out of the count; `judge` names it and counts `new` from the benchmarks the base lacks,
  not from measured minus compared (speed.py:65-66).
- The approximate real-time factor (`bench.realtime`, bench.py:240-258) needs no base and stays for a skipped
  benchmark; it scales the old ELF's measured time and is off until `./x bench-reference` runs at the milestone's
  end, as today for any changed ELF.

## Tests that change, the human's approval
- tools/gate/test_new_keys.py:54-57, `test_an_elf_that_differs_in_a_common_benchmark_is_still_not_comparable`: it
  asserts the replaced rule, through `differs` alone. It becomes a test through `judge` that such a benchmark is
  skipped and named and the others compared, under a name that says so.
- tools/bench/test_numbers.py:42-50, `test_another_tool_or_elf_is_not_comparable`: only its case
  `("elfs", "embench-ud")`. `differs` still names that ELF, which the case keeps asserting, and the test's name
  stays true of `differs`; a new assertion beside it holds that `comparable` doesn't raise for it.
- Unchanged: tools/bench/test_numbers.py:199-203 (no file, format 7, a missing key, another valgrind);
  tools/gate/test_limits.py:41-48, `test_another_tool_or_elf_is_stale`, which holds the strict rule of the tree's
  file; test_limits.py:92 and :173 (another rustc).

New tests, the author's: a rise in a compared benchmark beside a skipped one is counted, and a skipped one's isn't;
every benchmark skipped gives 0 of 0 and the names; new and skipped together; the sum row; the Markdown (no mark, not
in the title's count, listed); the cut after five names.

## Risks
- **A regression hidden behind a skip.** From 3b on the 14 ELFs differ from `main`'s until the merge, so a later
  feature that slows them without changing them is skipped on every gate line. Each feature therefore compares with
  the commit before it, `./x bench <that commit>`, where those ELFs are equal, and reports the rises
  ([3c's measurement](bench-board-one.md#decisions)); `benchmarks.md` says so. A feature that changes an ELF reports
  its numbers side by side ([3b's goal](membench-guest-time.md#goal)), since the work differs.
- The line's length in the gate's summary: the names are cut after five.

## Decisions
The human's, 2026-12-25.
- The two test changes above are approved.
- The process names the skipped benchmarks at the merge: when asking for it, the lead names them with their old and
  new numbers beside the rises of the speed line ([process](../../process/README.md#a-milestone)). Why: the line
  no longer judges them, and the merge would be approved without them.

## What it deletes
The rule "another ELF of a common benchmark makes it not comparable" for a comparison with another commit, and the
old claim of its test.
