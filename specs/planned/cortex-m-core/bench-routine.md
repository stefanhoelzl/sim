# Feature 8: one instruction counter for the gate and `./x bench`; timing where it's valid

Status: built (R70; both reads' findings and the human's later decisions folded in). Milestone:
[cortex-m-core](README.md). Builds on [feature 4](benchmarks.md) and [feature 7](bench-measurement.md). Tooling only;
no public API.

## Why
Our simulator's host instructions don't move under any load (R68): by construction, since its runner
(`examples/bench.rs`) is single-threaded, reads no time, and blocks in the kernel at the triggers. So counting them
needs no quiet host, cool-down, check, or canary, and perf counts them natively, where callgrind runs about 50 times
slower. Only wall time and cycles need a quiet machine: the competitors' reference, and our simulator's real-time factor,
shown only where its run was quiet.

## What changes
1. **One counter, two workload sizes** (the human: "can't bench also be used as the gate?"): `tools/bench/bench.py`
   counts our simulator's `instructions:u` of its emulation thread between the triggers.
   - **The gate's speed check** runs it on the gate build (`CPU_MHZ` 1, all 20 benchmarks, a few seconds of guest work
     each) and compares each count with `speed-baseline.toml` (more than 2 % above fails, R14; `./x speed-baseline`
     writes it). Target: under 10 s. It needs CPU counters perf can read; a host without them fails the check with one
     line (env/README.md). GitHub's hosted runners have none (Azure VMs without a virtual PMU, runner-images issue
     4974): the process README's Limits say so, and a CI would need a self-hosted runner on real hardware (the human:
     "stay with perf").
   - **`./x bench`** runs it on the bench build against the competitors' reference, on request.
   - **Deleted:** the callgrind speed check (`tools/gate/speed.py`'s callgrind run, `examples/speed.rs`, valgrind as a
     gate prerequisite); the baseline is written anew in the new form.
2. **`./x bench` is the comparison with the competitors** (the human), on the full bench build; commit-to-commit
   tracking is the gate's. It measures our simulator once and counts instructions, cycles, and wall time together.
   Per benchmark it shows the real-time factor (wall and at nominal clock) only when that run passed the quiet and
   clock checks, else "-" with the reason; no run is refused or repeated, and the instruction counts stand either way
   (the human, R70, in place of a `--timing` flag). It does no calibration: the clock check and the nominal factor use
   the reference's idle clock.
3. **The QEMU canary goes** (`canary()`, the `CANARY_*` constants, its place in the sequence, the results, and the
   footer, and its tests: the lead's decision, this note). A reference is valid for `./x bench` when the key's parts
   that affect instructions match (the human): CPU model, microcode, kernel, tools, workload, method.
4. **Only `./x bench-reference` calibrates** the idle clock, cools down, refuses and repeats runs (feature 7). The
   calibration sessions measured 4.73 to 4.84 GHz (2.25 %); no limit uses them, since nothing compares idle clocks.
5. **One key per reference entry** (simulator, benchmark) (the human: "add other tools or scenarios without a need to
   re-record the existing ones"): a small shared core (a run, the triggers, perf, the checks, the calibration) and one
   adapter module per simulator; an entry's key is the machine part, the core's hash, its simulator's adapter, binary,
   libraries, and harness inputs, and its benchmark's ELF. `./x bench-reference` measures only missing or stale
   entries (`--all` forces every one); `./x bench` shows "-" with the reason for a competitor entry that doesn't match.
   The machine key adds `/sys/firmware/acpi/platform_profile`.
6. **"sim" for our simulator** in code, command line, results, table, and docs (the human); the code's variable for any
   simulator becomes `simulator`. Historic notes stay as written.
7. `./x bench-reference` keeps feature 7's checks, cool-down, and repeats; it is recorded again once this lands.

## Tests that decide "done"
Tool tests only where a tool bug would pass something wrong silently (the human; 71 became 16): a run that failed a
check shows no real-time factor; the routine run accepts a key that differs only in power settings and refuses one
with another CPU; the reference module imports nothing from `bench.py`; the gate's check fails at 2.1 % above its
baseline. Then: the gate with the new speed check (3 s); `./x bench-reference` on a quiet machine, committed;
`./x bench`; the table in the milestone file; the docs that named the callgrind check updated.
