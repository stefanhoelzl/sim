# Spike: cargo-mutants and cargo-gamma on the exceptions milestone

What the mutation run costs and finds, measured on the exceptions milestone's code (2026-12-10), on this machine
(16 cores, 31 GiB). The [milestone](../README.md) and its [feature](../gamma.md) follow from it.

## What the runs found before
| Run | Survivors | Missing tests |
|---|---|---|
| handler-tier, lean-code, vector-pipeline | 18, 15, 14 | none: every survivor equivalent, most `\|` to `^` on bit fields that cannot overlap |
| vectors-and-speed | 3 | 2, in `Bytes`' counter |
| fast-tests feature 9, a campaign on sim-isa-armv8m (in no mutant group) | 151 after four crates' tests | about 30: the DSP mark, stops that end a block, sign extension on the slow path, ITSTATE's round trip, dead code |
| exceptions (sim-vectors) | 9 | one generator bug (MSR never wrote a PSP row: `delete match arm 9` in `writes_stack`, fixed in 76aa7c21e), four tests, two simplifications |

The gaps are of five kinds, none of which region coverage sees, since the code runs: a result no test checks, a
boundary (`<` and `<=`), a combination of conditions (`&&` and `||`), a case whose effect nothing observes (a match
arm, a struct field), and redundant code. They pay where no oracle checks the code: the vector generator, whose
missing vectors no oracle sees, and paths the oracle runs don't reach (no DSP, the slow path, a resume).

## cargo-mutants
- The exceptions run, the four groups of the time: 305 mutants in 65 min at 2 jobs (3 GiB a job); `sim` 71 in 19 min,
  `sim-vectors` 130 in 24 min.
- Builds are the cost: `sim`'s caught mutants 1408 s of build against 56 s of test. A mutant of `sim` or of the ISA
  rebuilds most of the graph, since the dev-dependencies cross (the ISA's tests use the engine and the model, the
  engine's the ISA, the model, and sim-vectors), at opt-level 1 and 2.
- Feature 1 of exceptions with the ISA, the engine, and the model in scope: 172 mutants; a selector agent skipped 80
  (77 unviable, 3 equivalent) in 3 min. The 93 others in one run of 5 jobs, debug info off: 19.4 min, a mutant's
  build 42 s on average, 4 builds past the 150 s build timeout from load alone; the machine saturated (4 effective
  jobs), about 10 s of the whole machine a mutant.
- The whole milestone with the ISA, the engine, and the model: 929 mutants, about 490 after selection, estimated 1.5 h.

## cargo-gamma 0.9.0
cargo-gamma compiles every mutant into one build behind a runtime switch and runs, for each mutant, the tests that
reach it.

| Run | Mutants | Build | Tests | Total | Killed, survived |
|---|---|---|---|---|---|
| Feature 1, dev profile, libtest | 227 | 6 min | 35 min | 42 min | 221, 6 |
| Feature 1, `--nextest` | — | — | — | baseline red | the watchdog aborted `fp_nocp` past 300 ms of CPU |
| Feature 1, `--profile fuzz`, libtest | 227 | 7 min | 6 min | 13 min | 208, 19 |
| The milestone (087124688 to ef6693584), six crates, `fuzz` | 2280 | 2 min | 36 min | 38 min | 1985, 295 |
| Feature 5 alone, its build reused | 603 | 2 min | 15 min | 17 min | 524, 79 |

- The dev profile's verdicts are wrong: 13 mutants killed there survive optimized (a `Debug` string killed after
  66 s, a reversed table after 19 min), because the watchdog aborts a test slowed by the load, and cargo-gamma counts
  every failure as a kill.
- `--nextest` starts a process for each test (0.2 to 0.7 s each, 1036 tests in the ISA's class) and its baseline
  trips the watchdog.
- Survivors are the cost: of the milestone's 10 CPU hours, 7.6 went to the 295 survivors (median 92 s each, every
  reaching test on one thread, then a wider fallback, then the whole binary), 2.5 to the 1985 kills (median 0.2 s).
- The milestone's survivors: the ISA 203 (`exceptions.rs` 70, `translate/exception.rs` 63), sim-vectors 49, the
  engine 19, sim-vectors-format 13, the model 7, `sim` 4; by kind, about 100 integer literals, 31 deleted statements,
  25 string literals (each a `Debug` or a name), about 45 conditions. Sampled ones are missing tests:
  `exceptions.rs:243`, `state.pc = LOCKUP_PC` deleted, survives.
- `cargo gamma hints` needs a Git `HEAD`; the scratch copies had none.
