# Milestone: fast, deterministic tests

Status: done (the human, 2026-12-06): features 1 to 4 merged into main early (2026-12-03, for memory-access), the
rest on fast-tests, feature 11 dropped; merged into main. The human agreed the milestone and its order (2026-12-03).
Builds on [vectors-and-speed](../vectors-and-speed/README.md). The human decides each design note's public API and
architecture choices; there are no standing permissions.

## Goal
A unit test targets under 100 ms of CPU and never passes 300 ms, also under the gate's load, and every test the gate
runs is deterministic. Measured at a522d3f8f (dev profile, nextest, 16 threads, no time limit): of 916 unit tests,
417 take over 100 ms, 177 over 500 ms, and 31 over 2 s, 321 s summed; a test that takes 0.36 s alone takes 2.58 s in
the full run.

Done when:
- a test binary's counting allocator passes zeroed allocations and reallocations through, so a translator's
  translation cache costs no page it doesn't use, in tests as in the product;
- the `sim-vectors` rule tests read the translator's UNPREDICTABLE verdict through a read-only seam of
  `sim-isa-armv8m`, without running a translator; the register-read test stays a run on the translator (the human,
  2026-12-03);
- the `sim` property tests are gone; the `sim-engine` property tests are systematic cases that cover every pair of
  levels of their dimensions, one test per encoding; `./x fuzz` runs random cases outside the gate, and a failure
  becomes a fixed case;
- every unit test is limited to 300 ms of CPU and 30 s of wall time by a watchdog in each test binary (the gate under
  nextest and coverage, `./x check` under plain `cargo test`); tests target under 100 ms, and the 300 ms limit only
  avoids failures under load (the human, 2026-12-05); no unit test fails it;
- the testing guidelines state the rule and `./x fuzz`; the property tests are deterministic unit tests;
- `./x gate` passes on the tip.

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [A counting allocator that keeps zeroed allocations lazy](counting-allocator.md) | done |
| 1b | [A counting allocator that counts per thread](thread-counter.md): feature 1's per-process count flaked under load | done |
| 2 | [The translator's UNPREDICTABLE verdict as a read-only seam](unpredictable-seam.md) for the `sim-vectors` rule tests | done |
| 3 | [Systematic cuts instead of property tests](systematic-cuts.md): the `sim` ones deleted, the `sim-engine` ones as cases of `sim-vectors`' covering design, `./x fuzz` outside the gate | done |
| 4 | [The tests of `sim-engine` and `sim-isa-armv8m` under 100 ms of CPU](fast-engine-tests.md): ISA vectors per instruction and encoding, sweeps per combination, cheaper setup | done |
| 5 | [The tests of `sim-vectors` under 100 ms of CPU](fast-vector-tests.md): the covering design faster (feature 2's rule tests too), fixture tables | built; its generator, CLI, and parallel tests with feature 8 |
| 6 | [The CPU limit per unit test](cpu-rule.md): 300 ms of CPU and 30 s of wall time per test, target 100 ms, by a watchdog thread in each test binary (the gate under nextest and coverage, `./x check` under plain `cargo test`); the props class goes (the human, 2026-12-05) | done (gate passed on 1290681e3) |
| 7 | [The driver-module firmware's property tests](firmware-cases.md) (hardware/fw: fw-core, fw-protocol) as deterministic cases, `proptest` gone from that workspace too (the human, 2026-12-03); before feature 6, which removes the props class from both workspaces | done |
| 8 | [Every part of an ISA vector's case is systematic](systematic-cases.md), all vectors regenerated (the human, 2026-12-03); after feature 5, before feature 6 | done |
| 9 | [The translator's mutant gaps](mutant-gaps.md): unit tests for what cargo-mutants leaves, and dead code (the human, 2026-12-04) | done |
| 10 | [A cheaper `Reach::add`](cheaper-reach.md): the generator's hot loop under coverage (the human, 2026-12-04) | done |
| 11 | [Each encoding's plan built once](plan-once.md): one test per encoding, mechanisms on toy encodings (the human, 2026-12-04) | dropped: 12b made it moot (the human, 2026-12-06) |
| 12a | [The vector rules as field functions](field-functions.md): every rule's UNPREDICTABLE condition per field, `.u` gone, vectors byte-identical (the human, 2026-12-05) | done (gate passed on 1b7c6db0a) |
| 12b | [The ISA vector generator's rows from a tree of field levels](vector-tree.md): the tree of valid field combinations built once, rows from an orthogonal array and a greedy choice, every vector regenerated (the human, 2026-12-05) | done (gate passed on 016422a74) |

Feature 1 first: it removes most of the time. Feature 3 builds on feature 2's seam; its `sim-engine` tests use
`sim-vectors` only as a test dependency, so no normal dependency cycle arises. Features 4 and 5 make the tests meet
the rule, feature 6 switches it on, so that no change fails hundreds of tests.

## Measured
The unit tests without a time limit (dev profile, nextest, 16 threads; compile, property, and benchmark tests left
out), the host's load average 5 to 16 from other sessions:

| | a522d3f8f | Feature 1 (51e26cf00) |
|---|---|---|
| Unit tests | 916 | 920 |
| Over 100 ms | 417 | 307 |
| Over 500 ms | 177 | 139 |
| Over 2 s | 31 | 8 |
| Summed | 321 s | 201 s |

After feature 1 the slowest are the four `conditions::each_condition_after_*_matches_the_run_at_block_cap_1` tests
of `sim-engine` (2.1 to 6.2 s, 1120 translators each with 1 MiB arenas) and the `sim-vectors` generator tests (up to
3.8 s): features 2 and 4. `./x gate` passed on 51e26cf00 at a load average below 6; at 18 to 35 it failed on the
10 s limit in exactly those tests.

CPU time per test at 901b9e790 (feature 1b), each test's own process measured by a nextest wrapper script, at a
load average of 40 to 45: of 932 unit tests, 278 use over 100 ms of CPU, 43 over 500 ms, and 19 over 1 s, 113 s
summed. By crate: 188 of the 226 ISA vector replays (`sim-isa-armv8m::isa`, 47 s, up to 1.2 s), 61 `sim-vectors` tests, 16
`sim-engine` tests (the four `conditions` tests 1.9 to 3.4 s), 12 more of `sim-isa-armv8m`, one of `sim-engine`'s
library.

## Decisions
- The product's translation cache is in anonymous mappings, its flushes as they are
  ([memory-access, feature 8a](../memory-access/test-cpu.md#decisions)). Why: the system allocator's `calloc` keeps an
  unused table free only up to a process's third translator (the human, 2026-12-03, in place of the decision that the
  cache stays as it is).
- The gate runs every test, not only those of changed crates. Why: nearly every feature touches `sim`,
  `sim-engine`, or `sim-isa-armv8m`, whose tests reach everything, and the whole suite runs in about 17 s (the
  human, 2026-12-03).
