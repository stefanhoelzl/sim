# Feature 3: systematic cuts instead of property tests

Status: done (bfe8cd95c, gate passed). Agreed by the human (2026-12-03): the covering design stays in `sim-vectors`, random cases run as
`./x fuzz` outside the gate; the design read's twelve findings folded in. Built after feature 2 lands. Milestone:
[fast-tests](README.md).

## Goal
The gate runs property tests drawn from a random seed on every run:
- `sim`'s four (crates/sim/tests/props/main.rs) compare `Clock::edge` and `Clock::cycle_at_or_after`, one line of
  `u128` arithmetic each (crates/sim/src/time.rs:270-286), with the same formula in big integers.
- `sim-engine`'s two (crates/sim-engine/tests/props/main.rs:341-393) run random programs of every encoding and check
  that a run cut at random deadlines ends as one run, and that each cut stops where the run at block cap 1 does
  (:367-392). Seven shrunk failures of the past are in crates/sim-engine/tests/proptest-regressions/main.txt.

Done when the `sim` ones are gone and their two rules the unit tests lack have unit tests, the `sim-engine` ones are
systematic cases the gate runs the same way every time, `./x fuzz SECONDS` runs random cases outside the gate,
`proptest` and `num-bigint` are gone from the root workspace (hardware/fw keeps its own), and `./x gate` passes.

## The change
- **`sim`:** tests/props/ goes. New unit tests in tests/unit/time.rs, values worked out by hand: a cycle is the first
  at or after its edge (props main.rs:77-83), at 3 Hz and 160 000 001 Hz; and the last cycle with an edge in `u64` at
  a frequency that doesn't divide 10^12 (props main.rs:43-50), at the same two.
- **`sim-vectors`:** the modules `design` (`design`, `pairs_of`) and `rng` (`Rng`, `hash`) and `items`' `Pair` and
  `pairs` become `pub`, nothing else changes; `sim-engine` takes `sim-vectors` as a dev-dependency (`sim-vectors`
  uses `sim-engine` only in its tests, so no normal dependency loops).
- **`sim-engine` tests/props/:** one generator, cases.rs, shared by the tests and the fuzzer. A case is an encoding
  of the tables, a level of each column, and a seed; the seed's hash gives the rest: the word's other bits, the
  neighbors' words, each register's value in its class, and the system registers (`System`, :181).

| Column | Levels |
|---|---|
| Block cap | 1, 2, 5, 48 |
| Neighbors before the word | none, one, three |
| IT | outside, or place 1 to 4 of a block of four |
| Condition | passes, fails (the flags set for the IT block's condition, else all clear or all set) |
| Registers R0 to R12 and LR (one column) | in the RAM, in the slow region, small, unmapped |
| Flags at each cut | kept, overwritten |
| DSP | present, absent |
| Mode | Thread privileged, Thread unprivileged, Handler |
| Cuts (the diff read; the human, 2026-12-03) | every cycle, every 2nd cycle, every 5th cycle, once at a cycle the hash picks |

  The neighbors come from a named list of straight-line encodings that don't access memory, write the pc, or change a
  register, so the word is reached and the registers keep their classes; a test runs each alone, inside and outside an
  IT block, and checks its verdict is `Instruction` (feature 2's seam), the memory unchanged, and the pc past it. The
  neighbors before the word set no flags, so a condition holds. Of the three after the word, which end its block, the
  row's hash makes about half set flags (such as `CMP r0, #0`): a stop then resumes where a later instruction
  overwrites flags no one read, the case of stops.rs:307-320, which flag-free neighbors never reach (the spike; the
  human, 2026-12-03). A case runs both properties,
  each translator `__private::with_arena(1 << 20)` (stops.rs:330): the run cut by its row's schedule up to the end of the
  word's block, then at the end deadline, ends as one run (`sliced`, :325); and the same cuts stop where the run at
  block cap 1 does, the flags overwritten at each cut where the column says, both runs going on to the end. The
  comparison and its report (`difference`, :302) stay. Encodings that can't stand where a row puts them (in an IT
  block, not last) run as the Cortex-M33 resolves them.
- **The gate's driver:** the rows of `design` over the column counts, one props-class test per encoding (gate
  statement 2), named in a list in the test file that a test compares with the tables' encodings, each test under
  100 ms in the props profile. The seven regressions become named fixed cases of a second form, a raw `Case` (code,
  registers, flags, cap, DSP, system, the missing fields zero) with its deadlines, under both properties; the
  regressions file and `proptest` go.
- **The lean-code property tests** (on main after this note was agreed): tests/props/flags.rs
  (`a_program_whose_flags_die_is_exact_at_each_stop_resume_and_fault`) and carry.rs
  (`a_carry_kept_across_a_clobbering_scope_is_exact_at_each_stop_resume_and_fault`), 2048 random programs each, become
  deterministic the same way: the choices their strategies draw (the kinds of setter, scope, reader, and access, the
  branch) become columns of `design`, the bits within a choice the row's hash, one test per value of their first
  column; the same properties, the same comparison with the run at block cap 1. Their `proptest` goes with the rest.
- **What no outcome shows:** a stop earlier than the deadline that the run then goes on from (`left.min(1)` in
  `inside`, boundaries.rs:114) leaves every end state as it was, so neither property can see it; six `sim-engine` unit
  tests catch it, such as `stops::a_stop_past_stale_flags_in_a_full_arena_flushes_it_and_is_exact` (the diff read).
- **The fuzzer:** crates/sim-engine/examples/fuzz.rs, which includes cases.rs (`#[path]`), as the speed check's
  example is built (Cargo.toml:23-26); `./x fuzz SECONDS` runs it in the props profile: random encodings, levels, and
  seeds until SECONDS pass, a failure printed as the line that adds it as a fixed case, exit 1.
- **Docs:** testing.md's property tests (:58-60, :78-79) say what the props class holds, deterministic, and name
  `./x fuzz`; specs/backlog/ideas.md gets `B-coverage-guided-fuzz` (cargo-fuzz needs a nightly toolchain, afl.rs
  AFL++ in the pinned container; the human, 2026-12-03).

## Public API
None: tests, a command of `x`, and test-only `pub` items of `sim-vectors`.

## Tests that decide "done"
- Spike first: one encoding's rows, measured in the props profile; the target is 100 ms a test. Measured: 23 rows
  an encoding, 14 to 16 ms a test (`ldr_immediate_t1`), all 309 encodings of the tables 1.4 to 2.1 s in one thread, no
  failure; of the mutation checks below, the dropped `span` term was caught only once neighbors after the word set
  flags.
- The encoding tests and the fixed cases pass; a test shows the rows of every encoding hold every pair of levels.
- Mutation checks, each failing encoding tests: boundaries.rs:115 `<` as `<=` (a stop one boundary late); :116 the
  `span` term dropped (a stop where no code computed the flags); `left + 1` in `inside` (:109).
- The new `sim` unit tests; `./x fuzz 10` ends clean, and with the first mutation it prints a case line that fails
  as a fixed case.
- `./x gate`.
