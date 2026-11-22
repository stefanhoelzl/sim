# Testing

Crates: `sim-harness`, `sim-l1-format`, `oracle-unicorn`
Read first: [coding guidelines](coding-guidelines.md), [gates](../process/gates.md)

The test concept: six layers, from one Rust function to whole firmware images and system properties, each with
the oracle that decides what is right. Each kind of part has its own way in: an instruction set and a core are
tested by instruction vectors against two independent oracles, a peripheral model by the requirement tests of
its spec, a board by firmware runs, and the engine configurations by comparing the guest's behavior with the
reference configuration. Adding a core, a peripheral, or a board adds tests in its layer; the concept stays the
same. The tests belong to the development harness, not to the product.

```text
 layer                what runs                              oracle                     gate
 ─────────────────────────────────────────────────────────────────────────────────────────────
 L0 unit              Rust tests per module, property and    the test's own assertions  fast, merge
                      compile tests, doctests
 L1 instructions      one instruction from a given state     two instruction oracles;   fast, merge
                      (stored vectors, replayed)             hardware where they differ
 L2 core, exceptions  core and machine tests, the core       the architecture           fast, merge;
                      vendor's validation suite              pseudocode; the suite      ./x full
 L3 peripherals       register stimulus on one model,        the requirement spec       fast, merge
                      no firmware, exact timing
 L4 firmware          corpus images on a board binary        the image's pass criteria  ./x full
 L5 system            every test firmware in every engine    the reference              fast, merge;
                      configuration, split runs, snapshots;  configuration; the base's  perf stage
                      perf runners                           numbers

 L1 generator (sim-harness) ──► oracle 1 ─┐
                            └─► oracle 2 ─┤
                                          ├─ agree ────► stored vectors
                                          │                ──► replayed by the tests
                                          └─ disagree ─► disagreement records
                                                         hardware-capture queue
                                                           ──► hardware capture
```

## Concepts
- **Test layers**: L0 to L5; see the [glossary](../glossary.md).
- **Oracle**: another implementation the simulator is compared with; see the [glossary](../glossary.md).
- **L1 vector**: one instruction run from a given state with the outcome both oracles produced; the format is
  `sim-l1-format`.
- **Hardware-capture queue**: the disagreements waiting for a capture on real silicon.
- **Requirement test**: an L3 test named after its requirement ID that drives one model through its registers on
  a `PeripheralHarness`, without firmware.
- **Corpus**: the pinned upstream firmware suites in `corpus/suites.toml`, built in the pinned environment.
- **Reference configuration**: the engine configuration the others are compared with, `compile_first()`; see
  [execution](execution.md#guarantees).

- **Unit test**: small, fast (milliseconds), one rule each; next to the code (`#[cfg(test)]`) or in a crate's
  `tests/`. Only unit tests count for coverage and the coverage ratchet. L1 vector replays count as unit tests.
- **Property or differential test**: proptests, evaluator-against-JIT diffs, fuzzing, and edge sweeps. A new one
  goes into the crate's `tests/props/` binary, built in the optimized `props` profile; existing protected tests
  stay where they are and are classified by the gate's `props` filterset. Not counted for coverage.
- **Compile test**: a compile-time rule (macro misuse, const asserts) checked by compiling: trybuild UI tests and
  fixture builds in the crate's `tests/compile/` binary. Not counted for coverage.

## How it works
### L0, unit
Rust tests per module. The gate runs the unit tests in the `tests` stage (fast gate: the touched crates and a
rotating sample) or `tests-coverage` with the coverage ratchet (merge gate), the property tests in
`props-sample` (fast gate, fewer cases) and `props` (merge gate), the compile tests in `compile`, and the
doctests in `doctests`. See [gates](../process/gates.md#commands).
- Every rule has a test of its class: a runtime rule a unit test, a compile-time rule a compile test. Property
  tests are additional, never a substitute; code reached only by a property test is uncovered.
- The JIT backend and generated code are also covered by differential (L1) and property tests.
- Property tests (`proptest`) cover decoders, ALU and flag semantics, time arithmetic (epoch conversion without
  drift), and register field modes.
- Tests come first: for the core as for a peripheral, whose tests the planner writes before the implementation.

### L1, instructions: an instruction set and a core
- The generator in `sim-harness` (`./x l1 gen`) produces test cases per encoding class, with edge values and
  random states, and runs each single-step against two oracles: Unicorn (in-process, in `oracle-unicorn`) and
  QEMU (over its gdbstub). It compares registers, flags, and memory writes, and shrinks a failing case.
- Agreeing outcomes are stored as vectors in the SingleStepTests style, add-only. The front-end's IR evaluator
  test and the JIT test of `sim-harness` replay them.
- A disagreement is stored on its own and queued for a hardware capture; a hardware capture decides.

### L2, a core's exceptions
- A core's exception logic follows the architecture's pseudocode one to one and keeps its function names, so a
  reviewer reads it line by line against the specification.
- The core's and the machine's tests exercise exception entry, return, tail chaining, floating point, and faults.
- The core vendor's validation suite runs in `./x full` on a machine with the memory map it is built for; its
  report is the verdict.

### L3, a peripheral
- A peripheral model is tested by the requirement tests of its spec: register stimulus scripts with no firmware
  and exact timing, on a `PeripheralHarness`. The planners of the spec pipeline write them, and they are
  protected. Every requirement ID links to at least one test.
- A pin test that expects a new pin level reads it at least one cycle after the change, or inside
  `PeripheralHarness::same_instant`.

### L4, a board
`./x full` runs the corpus images on a board binary with a simulated-time budget. The verdict is one of two:
- the semihosting console, compared with the pass criteria of the image's corpus manifest entry;
- for an image that prints nothing, what it drives on its indication pins, the clock it reached, and the core's
  end state (not locked up, not in a fault handler).

### L5, the engine configurations and the system
- Every test firmware runs the same in every engine configuration as in the reference configuration: exits,
  time, cycles, counters, semihosting output, core registers, all of memory, and the configuration-independent JIT
  counters.
- A run split into slices with absolute ends leaves the same state as one long run; a replay of the logged host
  inputs gives the same run; see [determinism](determinism.md).
- The `perf` stage of the merge gate compares callgrind instruction counts per iteration of the perf runners with
  the base; see [gates](../process/gates.md).

### Which change is tested where
- Every code change: L0 in the fast gate, for the touched crates.
- A change to an instruction set's translation or to the JIT: L1 vector replay, and L5 configuration equivalence.
- A change to a core or its exception model: L2, and the L4 firmware that exercises exceptions.
- A change to a peripheral model: its L3 requirement tests.
- A change to a board: its L4 firmware runs.
- A change on the hot path: the L5 perf ratchet.
- A design may name mutation checks: deliberate breakages of a rule that its tests must catch. The reviewer
  checks that each one fails.

## Details and edge cases
- Failure output reports the first divergence and a short context around it. Test output stays terse; the gate
  writes full logs to `target/gate-logs/`.
- Areas where other simulators have known bugs are marked in the core's reference notes.
- A peripheral with an external line can be tested with a loopback partner on that line.

## Guarantees
- Unit tests cover 100 % of the code, measured as regions with `cargo llvm-cov` on stable Rust: every `if` and
  `match` arm is a region, not only every line.
- Exceptions only through explicit markers with a reason, listed in the protected allowlist
  `tools/gate/coverage-allowlist.toml`: unreachable defensive code and platform paths that the host cannot test.
- The coverage ratchet of the merge gate: coverage never drops.

## Limits
- Branch (condition-level) coverage is not measured: it needs a nightly toolchain.
- No hardware capture is stored yet; the queued disagreements wait for one.
- Comparing the output of test firmware with QEMU (L2 golden outputs) is not built; the harness compares single
  instructions (L1) only.
- Not built: QEMU-style assembly tests, transcribed Renode robot tests, the firmware tests that need an RTT reader
  and a defmt decoder, Tarmac and JSONL traces, and automated mutation testing.
- The Arm FVP is not an oracle: its license terms need armlm activation, require an Arm architecture license for
  building or testing software models of Arm IP, and ban disclosing performance or quality data and
  redistribution. This is the project's reading of the terms, not legal advice; it is revisited only with
  written permission from Arm.

## Decisions
- Exception logic is transcribed from the architecture's pseudocode, with its function names. Why: it is
  reviewable line by line against the specification.
- Two oracles, and hardware decides where they disagree. Why: neither oracle is ground truth for the exception
  model.
- The Arm FVP is dropped. Why: its license forbids this use.
- Coverage is measured as regions, not branches. Why: branch coverage needs a nightly toolchain.
- Only unit tests count for coverage; property tests run in an optimized profile and are sampled in the fast
  gate. Why: under instrumentation, the slowest tests are proptests, evaluator-against-JIT diffs, and edge sweeps.
