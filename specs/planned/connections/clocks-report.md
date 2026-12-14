# Feature 3's report: the speed of exact clocks

Status: the author's report of [feature 3](clocks.md), its [Speed](clocks.md#speed) measured on an AMD Ryzen 7 7840U,
the host of `bench/numbers.toml`. The scratch scripts that produced the numbers aren't committed; their commands are
below.

## Summary
- **The 59 benchmarks:** each window rises by 65 to 254 host instructions, at most 0.00067 % (embench-statemate);
  the largest rises, 254, are membench-code's and membench-system's. The generated code is the same; the rise is
  Rust's, once per `run_until`: the run's clock renumbered and its end found by `first_at_or_after`.
  `bench/numbers.toml` holds the numbers (this feature's commit).
- **membench-registers at 48 MHz:** 97 361 300 instructions in the window against 97 361 231 at 160 MHz, 69 more
  (0.00007 %). In wall time, over 300 interleaved pairs on one core, the median is 11.113 ms against 11.089 ms (0.2 %),
  the 10th to 90th percentiles 10.578 ms to 11.711 ms against 10.555 ms to 11.775 ms: no difference.
- **What membench-registers can't show:** no bench model reads an access's instant, and the optimizer drops an
  instant no target reads, so no benchmark computes one, at 48 MHz or at 160 MHz.
- **An instant's cost, where a target reads it:** 16 host instructions at denominator 1, from the load of the
  context's `end` to the instant; 19 more at a denominator above 1, with no division: two multiplications, a
  multiply-high by the reciprocal, a multiplication by the denominator, the correction, and the overflow checks. The
  note estimated 5 to 10; the human accepted 19, and feature 7 measures it again ([Decisions](clocks.md#decisions)).
- **The reciprocal is exact:** the spike's 236 709 957 quotients of the multiply-high path and 10 730 edges against
  the exact reference gave no difference.
- **The first measurement's trap:** with the clock's 128-bit path out of line and able to panic, every access computed
  its instant: membench-registers' window rose 41 %, membench-code's 19 % to 45 %. With that path free of panics but
  the engine's `instant` and `edge` not inline, 2.5 %. This feature's commit fixed both (`FAILED_APPROACHES.md`,
  "An access's instant the optimizer can't drop").

## How the numbers were taken
All commands run from the repository root. `ELFS` is the directory that
`uv run --no-project python -I tools/bench/build.py` prints.

### The 59 windows
```sh
./x bench           # the tree's numbers beside the committed file's
./x bench --write   # wrote bench/numbers.toml, in this feature's commit
```

The rises compare the windows, `generated` plus `rust`, of `bench/numbers.toml` in this feature's commit with those
of feature 2's, e7b0e1064.

### membench-registers at 48 MHz
The bench machine's runner, built twice in the release profile: once as committed, once with `CLOCK` of
`crates/sim-model-bench/src/cpu_only.rs` at 48 000 000 Hz, a change in the worktree only. Each build's binary was copied
aside, `RUNNER_160` and `RUNNER_48`.

```sh
./x cargo build --release -p sim-model-bench --example bench-machine-profile
```

The window's instructions as `./x bench` counts them (`tools/bench/bench.py`, `measure_one`), the `totals:` line of the
callgrind file, each run in a scratch directory of its own:

```sh
valgrind -q --tool=callgrind --smc-check=all --dump-instr=yes '--toggle-collect=*profile::window*' \
  --callgrind-out-file=callgrind.out "$RUNNER" "$ELFS/membench-registers.elf" map
```

The wall time: 300 pairs, the 160 MHz runner then the 48 MHz one, each pinned to one core and timed as a whole process,
on a load average of 1.8 to 2.0 on 16 hardware threads:

```sh
for i in $(seq 300); do
  for r in "$RUNNER_160" "$RUNNER_48"; do
    t0=$(date +%s%N); taskset -c 3 "$r" "$ELFS/membench-registers.elf" map > /dev/null; t1=$(date +%s%N)
    echo "$r $(( (t1 - t0) / 1000 ))"
  done
done
```

### An instant's cost in the engine
The engine's unit tests in the release profile, whose test chip of `crates/sim-engine/tests/unit/clocks.rs` reads the
instant of every access, so that the optimizer keeps it:

```sh
./x cargo test --release -p sim-engine --test unit --no-run
objdump -d --no-show-raw-insn -M intel -C "$UNIT"
```

`UNIT` is the test binary that cargo names. The count is that of the instructions of
`sim_engine::native::read::<sim_isa_armv8m::Armv8m, unit::clocks::Chip, 6>` from the load of `end` to the instant, on
each path.

### The spike
A scratch program with the clock's arithmetic as the feature commits it, built in the release profile:
- **Exactness:** 10 730 edges of the arithmetic test's 7 frequencies, at anchors 0, 1, and 12 345 678 901, within 64
  of edge 0, 2^32, 2^63, the last edge with an instant, and `u64::MAX`, against the exact reference; 9 564 checks of
  the laws, `renumbered`, `divided`, and the round trips; 236 709 957 quotients of the multiply-high path against the
  64-bit and the 128-bit division: 11 denominators, each with the first million values, the values within 1 000 of
  each power of two, the last 100 000 values below 2^64 and the multiples of the denominator near them, and
  20 million values of a linear congruential generator. No difference; the path without its correction gives
  14 923 864.
- **Cost:** per edge, in a loop of 200 million edges, three runs: the multiplication before the feature 0.958 ns to
  0.985 ns, denominator 1 1.218 ns to 1.234 ns, denominator 3 2.259 ns to 2.271 ns, and a 128-bit division at
  denominator 3 3.114 ns to 3.178 ns. Under callgrind, per edge, denominator 3 takes 19 instructions more than
  denominator 1, and the 128-bit division 41 more.
