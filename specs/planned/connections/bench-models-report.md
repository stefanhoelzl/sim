# Feature 7's report: sigbench's bench models in sim

Status: measured 2026-12-14, and again 2026-12-15 after the diff read's fixes, by feature 7's author on the branch
`connections-feature-7`, rebased onto the milestone's 2d4e3b1c6. Its first measurement missed the target and went to
the human with a spike ([general-tail-call.md](spikes/general-tail-call.md)), whose general path by a tail call the
human took, with no route change in this feature ([Decisions](bench-models.md#decisions)). Milestone: [connections](README.md).

## Short answer
- **sim prints every line of `bench/firmware/sigbench/expected.txt`:** each of the six ELFs of the gate's build
  passes `./x bench`'s verdict and the one test pattern's four checks, whole and sliced, the fast path on and off,
  with its stored cycles, first measured here ([The tests](#the-tests)).
- **The models agree with the C model:** every hand-worked case, both order-free rules in either order of the list,
  48 seeded traces of the C model replayed read for read, and each kernel's events per call, feature 2b's exactly.
- **Speed:** all 59 windows +1.46 % against c1b1c9a04's file and +2.70 % against `main`'s, generated code equal;
  within 2 % of `main` but `membench-code` and `membench-registers`, which the human excepted for feature 8
  ([The 59](#the-59)).
- **sigbench costs 16 to 34 host instructions a guest cycle,** about 80 % of it Rust. A poll of a timer's register
  costs 287 to 307 host instructions since a callback delivers only where it set an output (the human's decision,
  2026-12-15), 459 to 526 before, when every callback compared each of the timer's connections
  ([The poll](#the-poll-before-and-after)). Scaled from CoreMark's measured realtime factor, the kernels run at about
  3.9 to 8.2 times real time, against QEMU `-icount`'s 4.7 s to 7.8 s per second of guest time on this host: an
  estimate; `./x bench-reference` ran after feature 8, by the human's decision, and measured 3.6 to 8.6 times real
  time, QEMU `-icount` 0.35 to 0.71 ([Against the competitors](#against-the-competitors)).
- **A core clock switch** costs each later access about 50 host instructions more, the instant at denominator 3, and
  each switch about 1.4 k in its wake-up; K6 prints its line with the core on the bus clock too
  ([A core clock switch](#a-core-clock-switch)).

## The tests
- The hand-worked cases, the narrow accesses, the removed blocks, the order-free rules, the traces, and no allocation:
  `crates/sim-model-bench/src/sig/tests.rs`, 55 tests, nineteen of them cases beyond the note's table for the coverage
  and the mutation runs' survivors (seven for the diff read: a 48 MHz timer after a switch, compares across a
  switch, four and five pending at the cap, a burst written while running, compares one cycle apart, the converter's
  mode 2 again), each read the C model's. A scratch break of either order-free rule fails its test
  in one of the two orders.
- The traces: `tools/bench/peripherals/sig_traces.c`, seven scenarios (K1, K2, K4, K5, K5 with `TRGEN` and `CAPSEL` 2,
  K6, and random legal accesses to every register of every block), eight traces each of 160 accesses; no seed reached
  an open rule. `./x test-tools tools/bench` checks the file.
- **A third rule the C model reached:** a `CTRL` write that clears `EN` and changes `CKSEL` at once; the C model took
  the new `CTRL` before it computed the held count, so `CNT` held the new source's count less the old one's base. The
  human chose sim's rule (2026-12-15): the count of the source the timer ran on. The C model follows it, its test has
  the case, and the traces take it back; QEMU `-icount`, rebuilt with the model, passes all six sigbench verdicts.
- The general tail call: `crates/sim-engine/tests/unit/general.rs`, a load and a store to a watched, a wired, and a
  consuming target at their instants, and their faults, and every other arm of the helpers on the same chip, since the
  gate counts a generic function's coverage by its best instance; for the diff read, on the same chip, a store that
  changes code and ends the run, an exception and a branch inside a copy, a branch to a loaded register that ends the
  run, an `LDM` ending at its second load, each in an IT block and out of one where it can be, a wake-up inside an
  access that changes the code of the second of two translated targets, and a flush that forgets the copies.
- The events per call: `BenchMachine::sig_events`, a read-only accessor of the models' counts, and the one test
  pattern's whole runs check each kernel's ELF's against its calls times feature 2b's table, and nothing on every
  other benchmark (`tests/benchmarks/events.rs`): K1 9 wraps; K2 21 matches (15 and 6) and 1 wrap; K4 117 codes and
  48 wraps; K5 96 captures, 3 and 48 wraps; K6 4 switches, 21 and 4 wraps.
- The benchmark tests: 11 passed, all 65 entries, 1 min 50 s on this host in the release profile.

## The 59
Against `main`'s file and c1b1c9a04's, `./x bench main` and `./x bench c1b1c9a04` at the tip, after the diff read's
fixes (the stage's save and restore gone):

| Benchmarks | window vs `main` | window vs c1b1c9a04 |
|---|---:|---:|
| `membench-code` (9), excepted | +5.26 % to +10.84 % | +0.20 % to +2.34 % |
| `membench-registers` (8), excepted | +0.02 % to +5.56 % | +0.02 % to +5.56 % |
| `membench-system`, `membench-arrays` (18) | +0.28 % to +1.48 % | +0.21 % to +1.10 % |
| CoreMark | +1.27 % | +0.90 % |
| Embench (19), irqbench (4) | +0.01 % to +0.07 % | 0.00 % to +0.05 % |
| **all 59** | **+2.70 %** | **+1.46 %** |

## sigbench's windows
Host instructions of each window, `bench/numbers.toml` at the tip; the guest cycles between the triggers.

| ELF | guest cycles | generated | Rust | window | per cycle | realtime, scaled |
|---|---:|---:|---:|---:|---:|---:|
| `sigbench-periodic` | 2 880 370 | 13 725 249 | 51 138 405 | 64 863 654 | 22.5 | ~5.9 |
| `sigbench-deadline` | 4 027 094 | 15 976 340 | 49 204 994 | 65 181 334 | 16.2 | ~8.2 |
| `sigbench-sampling` | 3 094 139 | 17 437 811 | 55 600 022 | 73 037 833 | 23.6 | ~5.6 |
| `sigbench-chain` | 4 018 818 | 19 674 887 | 118 473 191 | 138 148 078 | 34.4 | ~3.9 |
| `sigbench-clocks` | 3 360 287 | 15 243 032 | 70 439 915 | 85 682 947 | 25.5 | ~5.2 |
| `sigbench` (the mix) | 627 171 327 | 2 900 919 607 | 10 637 947 725 | 13 538 867 332 | 21.6 | ~6.2 |

The realtime column scales CoreMark's last measured factor (~33.2 at 4.0 host instructions a cycle) by the window's
instructions per cycle, as `./x bench` does; time isn't proportional to instructions, so it is an estimate. The mix's
callgrind run takes the bench command to 8 min 19 s on this host (`./x bench`, all 65 on 16 cores).

## The poll before and after
Delivery only where an operation set an output: an `Output` counts its sets, an `Input` the count at its last commit,
and the delivery after a callback runs only where a connection of its target has a set since. Under callgrind on each
kernel's window, the load helper's inclusive host instructions per call, before (feature 7's tree before
delivery-only-on-set) and after:

| Kernel | loads | before | after | deliveries before | after | window |
|---|---:|---:|---:|---:|---:|---:|
| K1 | 165 724 | 525.7 | 307.0 | 165 740 | 7 | -35.7 % |
| K2 | 166 457 | 491.8 | 287.1 | 166 672 | 125 | -34.2 % |
| K4 | 350 493 | 228.4 | 158.7 | 110 405 | 9 | -24.8 % |
| K5 | 422 332 | 459.0 | 280.0 | 422 624 | 28 | -35.2 % |
| K6 | 244 278 | 479.8 | 288.4 | 244 307 | 6 | -35.1 % |

The 59 don't change: none of their targets delivers. Tests: a callback that sets nothing makes no delivery (counted from
outside, by the calls of a test chip's input accessor), a set output that holds its value reaches no reaction, and an
output replaced in place, not set, panics in a debug build (`output-changes-by-set`, signals.md).

## The deferred costs
Under callgrind on each kernel's window, the runner built with line tables, on feature 7's tree before the commit that
picks the quick leaves by constants and before the delivery only where an output was set
([The poll](#the-poll-before-and-after) has the loads after both); calls and inclusive host instructions per call from
the call graph.

| | K1 | K2 | K4 | K5 | K6 | earlier |
|---|---:|---:|---:|---:|---:|---|
| loads through the general path (callbacks) | 165 724 | 166 458 | 350 493 | 422 332 | 244 278 | |
| per load, the helper | 523 | 489 | 225 | 456 | 477 | |
| per load, the general path | 502 | 468 | 204 | 435 | 456 | |
| per load, the delivery after it | 218 | 203 | 221 (110 k) | 174 | 188 | 52 a consumer, unchanged |
| stores through the general path | 16 | 215 | 37 | 292 | 29 | |
| per store | 684 | 905 | 496 | 502 | 619 | |
| wake-ups (`wake_through`), each with its deliveries | 15 / 1 142 | 200 / 707 | 177 / 841 | 404 / 1 535 | 30 / 1 722 | 68 the wake-up alone |
| a bench edge of an access (`first_at_or_after`), per call | 23 | 23 | 23 | 23 | 23 | 16 the instant at denominator 1 |
| `Edges::count` at 48 MHz (`first_after`), calls / per call | 38 080 / 66 | 480 / 34 | 1 801 / 22 | 424 / 64 | 10 038 / 66 | |
| of it the `u128` division (`__udivti3`) | 15 | 15 | | 15 | 15 | |

- **The delivery after a callback** is the largest: a timer's target produces 3 to 5 connections, and every callback
  of it, a poll of `CNT`, `SR`, or `CAPN` among them, runs the bus's delivery, whose commit compares each connection's
  output with its input. From K1's 5 connections (218) and K5's 3 (174): about 22 a connection and 108 a delivery. K4
  polls the converter (`COUNT`, `DR`), which produces nothing: 204 a load with no delivery, the 110 k deliveries its
  `TIM0` polls'. Built since, the human's decision: [The poll](#the-poll-before-and-after).
- **The rest of a load,** about 250: the wake check, the tree to the leaf in `Bus::read`, the view, the callback (the
  register's decode, `BenchCycle::of`, the count), the after-callback check, and the record.
- **`Edges::count`** at 48 MHz costs 66, of which 15 the `u128` division of `edges_through`
  ([Risks](bench-models.md#risks)): K1's 38 k counts, 2.5 M of its 101 M; not worth the reciprocal path in `sim::time`.
- **The three costs not separated by a call** (the diff read's finding 6), counted in the listing of the runner built
  with line tables on feature 7's tree after the stage's removal, before the room check's removal, as
  [the agenda's spike](spikes/agenda-end-bit.md) counted its helper's:
  - **The check per callback** whether an operation set an output (`pending`): 2 host instructions a connection of the
    target, a compare of its input's count with the output's and a branch, and 1 more where the output isn't the
    previous connection's, its count's load. Where nothing was set: 9, 12, and 17 on the timers' leaves, of 3, 4, and 6
    connections, and 21 on the clock block's, of 8 connections from 5 outputs, one over the budget of 20 a callback
    ([agenda.md](agenda.md#decisions), 19), which the human accepted (2026-12-15,
    [Decisions](bench-models.md#decisions)): the clock block's registers are written at a switch only, 4 times a K6
    call.
  - **A slot's set** (`View::wake_at`, out of line in the timers' and the converter's callbacks): 116 host instructions
    a set on K2's window (callgrind, 2 895 over 25 calls), the checks of the view's slot, the flag of a slot before the
    run's end, and the walk of the tournament tree's three levels of the bench machine's 5 models, about 33 a level.
  - **A run ended early:** the leaf's fold of the end, 6 host instructions per general access (`ends` and
    `agenda.ended`), and per ended run the exit and the copy's resume, `Engine::resume`, 558 host instructions a resume
    on K2's window (callgrind, 42 934 over 77), the copy's lookup and its entry; the copy's compile once per copy key.
- **Not separated:** `Edges::at` and `Edges::change` (inlined into the models' functions) and the stepping version's
  first stops (no call of their own to count). Their sum is in the rows above.
- **The record's emptying and the end bit** per helper access on all 59: the plain windows are the table of
  [The 59](#the-59); a load pays the stored sum, `budget + word`, 2 host instructions, on every chip in d5d46e234
  ([the spike](spikes/general-tail-call.md)).

## A core clock switch
A scratch change ([its patch](spikes/core-clock-scratch.diff), not built in): the connection `CoreClock`, from `CLK`'s `bus` to the core's clock input
(`m.memories.clock`), so that in K6 the core runs on the bus clock, 48 MHz or 120 MHz. K6's window then covers
1 788 291 cycles of 48 MHz and 120 MHz and prints `checksum: 0xd0e4e886`, its line.

| K6 | core at 160 MHz | core on the bus clock |
|---|---:|---:|
| window | 132 426 667 | 76 718 379 |
| loads through the general path | 244 278 | 128 993 |
| per load, the helper | 476.8 | 526.4 |
| wake-ups, per call | 1 722 | 1 910 |

A load costs 50 host instructions more, the access's instant at denominator 3 and the bench edge of an off-grid
instant; a switch about 1 400 more in its wake-up (`(1 910 - 1 722) × 30 / 4`), the core's input changed and the
clock's edges set again. The switch comes in `TIM3`'s wake-up between runs, so no run ends early for it in K6.

```sh
git apply specs/planned/connections/spikes/core-clock-scratch.diff    # the connection CoreClock
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only ./x cargo build --release -p sim-model-bench --example profile \
    --target-dir target/prof/dbg-core
valgrind -q --tool=callgrind --smc-check=all --dump-instr=yes --toggle-collect='*profile::window*' \
    --callgrind-out-file=cg.out target/prof/dbg-core/release/examples/profile "$ELFS/sigbench-clocks.elf" map
```

## Against the competitors
Not run, by the human's decision (2026-12-15): `./x bench-reference` runs after feature 8, not before feature 7's
merge ([Decisions](bench-models.md#decisions)). The plan then: on a quiet machine on mains power, `./x
bench-reference --simulator sim,qemu-icount,renode --benchmark
sigbench-periodic,sigbench-deadline,sigbench-sampling,sigbench-chain,sigbench-clocks,sigbench`, which runs the
competitor build (each kernel about 1 s of guest time, the mix one sequence), and the 59's sim entries, which 6c left
stale, with `./x bench-reference --simulator sim`. The target: sim faster than each competitor on each of the six.
The estimate: 0.12 s to 0.26 s per second of guest time (the scaled realtime factors above) against QEMU `-icount`'s
4.7 s to 7.8 s per kernel and 17.6 s for the mix, measured here unmonitored with the fixed C model, and Renode's 13 s
to 26 s of feature 2b: about twenty times.

**Measured** after feature 8, on `connections-finish` at 455dbeb1d (2026-12-16, from 09:36, the load 0.76 at the
start): `./x bench-reference --timeout 240`, every simulator on every entry missing or stale, 254 of 309, the six among
them; Unicorn's entries were current. Each entry one run under the gates, in `bench/reference/reference.json`. The
target is met: sim is 10.3 to 16.2 times as fast as QEMU `-icount` and 35 to 54 times as fast as Renode on each of
the six, and its realtime factor, 3.6 to 8.6, matches the estimate of 3.9 to 8.2.

| Benchmark | sim | QEMU `-icount` | Renode | realtime: sim, QEMU `-icount`, Renode |
|---|---:|---:|---:|---|
| `sigbench-periodic` | 0.119 s | 1.356 s (11.4×) | 4.811 s (40.4×) | 6.05, 0.53, 0.15 |
| `sigbench-deadline` | 0.117 s | 1.413 s (12.0×) | 4.896 s (41.7×) | 8.58, 0.71, 0.21 |
| `sigbench-sampling` | 0.132 s | 2.141 s (16.2×) | 7.150 s (54.3×) | 5.87, 0.36, 0.11 |
| `sigbench-chain` | 0.280 s | 2.886 s (10.3×) | 9.792 s (35.0×) | 3.59, 0.35, 0.10 |
| `sigbench-clocks` | 0.167 s | 2.165 s (13.0×) | 7.129 s (42.7×) | 5.04, 0.39, 0.12 |
| `sigbench`, the mix | 0.646 s | 7.609 s (11.8×) | 23.495 s (36.4×) | 6.07, 0.52, 0.17 |

The 59's sim entries against `main`'s file (`./x bench-reference --against main`): median +1.8 %, `membench-code`
+8.2 % to +16.4 % (feature 8's accepted rise, in `./x bench` +5.55 % to +12.21 %); `embench-slre` +15.4 % in one
run, one of the 41 whose instructions rose at most 1.29 % against `main` ([page-table-report.md](page-table-report.md));
`irqbench-svc-call` +72.1 %, 0.005 s against 0.003 s, a window of milliseconds.
`membench-registers-writes` first measured 0.083 s under the gates, 0.028 s and 0.030 s when measured again: the
second is the file's.

## The gate, memcheck
- `./x gate --full` on d5d46e234's code, after the human's answers on the survivors, with `stops.rs`'s last change as
  a draft: every check passes, 0 skipped (486 s); the speed line: against `main`, 15 of 59 over 2 %,
  `membench-code`'s nine and six of `membench-registers`', the worst `membench-code-calls` +10.83 %. Its first run
  failed only on the speed check, whose numbers the removed room check had lowered (CoreMark's Rust -0.13 %),
  written anew.
- `./x memcheck -p sim-engine` after the removal: 924 of 924 pass.
- `./x memcheck -p sim-engine -p sim`: 1 289 of 1 289 pass (6 min 56 s), after the last change of either, the stage's
  removal among them.
- QEMU `-icount`, rebuilt with the fixed C model: the six sigbench ELFs of its build pass their verdicts.

## The mutation run
Two full runs of `./x mutants --base b03eb41d7`, since the first (343 survived) came before delivery-only-on-set and the
later commits (the diff read's finding 3):
- **After the diff read's first fixes:** 2 338 killed, 202 survived, 2 out of memory, 11 unviable, 8 suppressed.
  `--survivors` after the tests for its list: 22 more killed. A `--survivors` rerun after the skips can't select the
  full run's IDs, which the comments' lines move, so the second full run is the tip's.
- **At the tip before the room check's removal** (the skips and every test in): **2 334 killed, 44 survived, 2
  out of memory, 11 unviable, 170 suppressed** by `// #[gamma::skip]` beside each equivalent mutant, each with its
  reason (testing.md, "Mutation testing"). The list: `target/mutants/root/survived.txt` in the author's worktree.

A `--survivors` rerun keeps the full run's map of which tests reach a mutant, so a test written after the run kills
in it only what an earlier test reached too; each test below was checked with a scratch mutation of its own.

### Killed, by the tests added for the diff read
- **The models:** `timer.rs:122` `cmpoks` (four compares pending at the cap), `:126` `step` (a burst written while
  running), `:166` `CKSEL` 2 (a 48 MHz timer after a switch), `:405` the settle at a compare write (compares one cycle
  apart), `:446` the dedupe and `:450` the cap's place (a fifth compare, one written twice in a tick),
  `converter.rs:220` (mode 2 again after a stop); each case valued by the C model.
- **The engine:** a store that changes code and ends the run, and one that changes code alone (`native.rs:951` but
  its left-hand removal, `:1030`); a clear forgets the copies' table and entries (`copies.rs:77-78`) and a flush the
  copies (`lib.rs:554`, a segfault where kept); a wake-up inside an access that changes the code of the second of two
  translated targets (`code.rs:147` `any` → `all`).
- **sim:** `mark` against its bits for every range of three words and to the last (`memory.rs`, every arithmetic
  mutant of it); outputs and inputs of other values unequal and hashed apart (`signal.rs:124`, `:132-133`, `:195-205`).

### Equivalent, marked beside the code
The 170 suppressed, by kind: the context's fields written before a read (`native.rs`); bit 0 of an answer, which the
generated code doesn't read; arguments the callee ignores; `ENDS_RUNS && x` → `x`, `x` false on a chip whose runs never
end; a run ended or a code change where it needn't, the same state after; fallbacks of lookups that always succeed;
resets written again before a read; `mark`'s `()`; a stale bit of a wave that commits an unchanged input; a wake-up due
inside an access, whose `moved` already ends the run (`memory.rs:1513`, `:1556`); node 0 of the agenda; the block
writer's resets, a second tail label, a depth that is a multiple of 8, `RESUME_VALUE` at offset 0; `Clock`'s fast paths
at denominator 1; the same-clock switch (`cortex-m:298`); the models' reset values, a wake-up at its own slot, a
stopped timer's stop, compare, and clock change; the converter's `EN` test and its table's entry 32; the arena's room
checks of boundaries and copies (measured: the arena fills first, a NOP's stepping boundary above the 48 bytes the
table has per boundary and a copy's access 81 bytes of the 64 an entry has); `CHANGED` 1; the id past the translated
count; a run of 2^63 cycles (`lib.rs:811`).

Equivalent, their skip in place but not binding, so listed: `parameter.default_shadow` of `read`'s and
`read_general`'s `other` (`native.rs:697`, `:758`: only `read_unaligned` and `refused` take it, and ignore it) and of
`react_wave`'s instant (`memory.rs:1449`: only its debug check reads it), whose site is the function's body, not the line
above it; `wiped_ended`'s four arguments less one (`native.rs:983`), which it ignores. The 2 out of memory: the block
writer's `finish` (`block.rs:1574`), noise.

### After the human's answers (2026-12-15)
- **The ended exits in a cold copy**, the 31 below: skips, each with the human's reason.
- **`code.rs:158`:** killed by a chip with a model and no connection, whose faulting access's wake-up stores into
  translated code (`a_faulting_access_s_wake_up_changes_code_on_a_chip_of_no_connection`); the line's equivalent ones
  skipped.
- **The boundaries table's room check** (`lib.rs:719`'s other half): removed as dead code with `Boundaries::fits` and
  `TranslationCache::fits`. A `NOP`'s boundary, the cheapest, takes 55 bytes of arena (2 639 for 48, measured), more
  than the table's 48 of room for one, so the arena fills first. The other author's test that named the check,
  `stops.rs::boundaries_that_fill_their_room_flush_the_arena`, is drafted as
  `versions_of_nops_fill_the_arena_before_their_boundaries_room`, its comment saying the arena fills first, its
  assertion unchanged (`target/feature-7-other-tests.diff`, uncommitted).

### Not killed before the human's answers
- **The ended exits in a cold copy** (`emitter.rs`, 20; `translate/memory.rs`, 7; `translate/mod.rs`, 4;
  `block.rs:1237`): the tests written for the finding, an exception and a branch inside a copy, a branch to a loaded
  register whose load ends the run with its target's Thumb bit set and clear, an `LDM` ending at its second load, each
  in an IT block and out of one, pass with the copy's end exit deleted (`emitter.rs:343`, `:346`) or the raise to a
  target deleted (`:673`): where the end's exit is missing, the copy leaves by its raise exit, which also returns to
  the engine, and the next run goes on from the same state. A test that tells them apart needs the end's own effect,
  the run's end at that instruction, which the state after doesn't show; a question for the diff read.
- **`code.rs:158`:** `faulted`'s test for a chip with models and no connections, whose `and_remove_right` shares its
  mutator name with an equivalent one at the same line, so no skip; the test needs a chip with models and no
  connections whose faulting access wakes a model that stores into translated code.
- **`lib.rs:947`:** a copy's fetch fault, the backlog's `B-copy-fetch-fault` (specs/backlog/ideas.md).

## The first measurement (before the spike)

Status: measured 2026-12-14 by feature 7's author on the branch `connections-feature-7` at 811bc02b3, the first step
of [bench-models.md](bench-models.md)'s work order ([Speed](bench-models.md#speed)). The measurement misses the target,
so the author stopped before the models' behavior, as the brief says. Milestone: [connections](README.md).

### Short answer
- **The note's machine misses the 2 % by far:** with the six sig targets, five models, and 21 connections, every slot
  empty, and `Bus::FRESH` limited to targets that deliver (the human's decision), all 59 rise +14.68 % against
  c1b1c9a04's file and +16.09 % against `main`'s; `membench-code-calls` +39.53 %, `membench-registers-writes`
  +36.74 %, CoreMark +1.16 %. Generated code is unchanged on all 59.
- **The cause is a frame on every helper access.** The sig targets' leaves are watched (a model) or wired (a
  connection), and the route's tree, inlined into each engine helper, reaches their out-of-line general path, which
  takes the leaf by value. LLVM then builds the leaf (the five parts, the transfer, the instant's closure) in a stack
  slot at the helper's entry, under three pushes and a frame of 0x50 bytes, on every access to any target: the SRAM
  store of `write::<…, 9>` takes 59 host instructions in place of 26.
- **The profile's estimate missed it** because its scratch chips had no watched or wired leaf in the tree: S1 a model
  of no target, S2 a connection into the core ([profile-report.md](profile-report.md#feature-7s-shape)).
- **The six targets alone also miss on `membench-registers`:** +1.40 % to +4.44 %, five of its eight windows over
  2 %, from the deeper route to membench's blocks.

### The machines measured
Each a scratch change of `BenchMachine` ([the patch](spikes/bench-models-shape.patch)); the sig blocks' views answer 0 and take every write, the
wake-ups and reactions do nothing, so every slot stays empty, and no benchmark of the 59 reaches them.

| Machine | `code-calls` | `regs-writes` | CoreMark |
|---|---:|---:|---:|
| c1b1c9a04's file | 46 151 597 | 76 308 381 | 17 327 165 |
| T: the six targets only | +0.03 % | +2.63 % | 0.00 % |
| M: T and the five models | +20.48 % | +22.31 % | +1.16 % |
| C: T and the 21 connections | +20.24 % | +28.87 % | 0.00 % |
| the note's: T, M, and C, `FRESH` limited | **+39.53 %** | **+36.74 %** | **+1.16 %** |
| the note's, `FRESH` as at c1b1c9a04 | +41.91 % | | |
| probe: the general leaves `#[inline(always)]` | +31.18 % | +30.18 % | +1.16 % |

Host instructions of the window under callgrind; the first row absolute, the others against it. The limited `FRESH`
saves 1.10 M on `code-calls` (-1.7 %), the profile's 2 per helper access. The probe shows the frame comes from any call
reachable from those leaves, not from the call of the general path alone.

#### The note's machine on all 59

| Benchmark | window vs `main` | window vs c1b1c9a04 | Rust vs c1b1c9a04 |
|---|---:|---:|---:|
| `membench-code` (9 windows) | +23.50 % to +54.35 % | +17.89 % to +39.53 % | +82.73 % to +126.98 % |
| `membench-registers` (8) | +17.92 % to +36.74 % | +17.92 % to +36.74 % | +60.40 % to +87.01 % |
| `membench-system`, `membench-arrays` (18) | +0.34 % to +1.71 % | +0.28 % to +1.33 % | +6.53 % to +9.88 % |
| CoreMark | +1.53 % | +1.16 % | +7.14 % |
| Embench (19) | +0.01 % to +0.04 % | +0.00 % to +0.03 % | +3.65 % to +9.77 % |
| irqbench (4) | +0.02 % to +0.09 % | +0.01 % to +0.07 % | +4.32 % to +7.90 % |
| **all 59** | **+16.09 %** | **+14.68 %** | **+71.28 %** |

#### The six targets alone on all 59
Against c1b1c9a04's file: `membench-registers-poll-long` +4.43 %, `-poll-short` +4.35 %, `-config` +3.86 %, `-status`
+3.48 %, `-writes` +2.63 %, `-timebase` +1.81 %, `-items` +1.40 %; `membench-code` +0.55 %; CoreMark and irqbench
0.00 %; all 59 +1.18 % (+2.43 % against `main`).

### What would meet the target
Each a change of `sim`'s memory path, so the human's ([Decisions](bench-models.md#decisions), 1: a miss is a design
finding, never a reason to split the machine). Not prototyped beyond the probe above.
- **The watched and wired leaves reached by a tail call:** the leaf of such a target answers "general" without a call,
  and the helper jumps to a cold entry with its own five arguments that redoes the access on the general path, as
  `write_cold` and `refused` do (candidate 1's pattern, `sim-engine/src/native.rs:806-865`). A change of `Bus::read`
  and `Bus::write`'s answer and of the engine's helpers, so memcheck before a merge.
- **The route's depth** for `membench-registers`, the six targets' own +1.4 % to +4.4 %: the milestone's open route
  question ([Open](README.md#open)), which 6c left for `membench-code`.

### Commands
From the tree's root at 811bc02b3, with the scratch applied (`git apply
specs/planned/connections/spikes/bench-models-shape.patch`: the six targets, the five models, the 21 connections, and
the limited `FRESH`); `ELFS` is the directory `uv run --no-project python -I tools/bench/build.py` prints.

```sh
./x bench main     # all 59 against main's file; c1b1c9a04's from the same table and that commit's file
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only ./x cargo build --release -p sim-model-bench --example profile \
    --target-dir target/prof/dbg-head
cd target/prof/cg-head/membench-code-calls && valgrind -q --tool=callgrind --smc-check=all --dump-instr=yes \
    --toggle-collect='*profile::window*' --callgrind-out-file=cg.out \
    ../../dbg-head/release/examples/profile "$ELFS/membench-code-calls.elf" map
callgrind_annotate --inclusive=no --auto=yes cg.out
objdump -d -C ../../dbg-head/release/examples/profile   # the helper write::<Armv8m, BenchMachine, 9>
```

The variants T, M, and C drop `Chip::CONNECTIONS`, `Chip::MODELS`, or both from the scratch.
