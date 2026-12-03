# Milestone: tooling
Goal: the tools' own debt (`x`, `tools/`, `env/`). No milestone has it as its goal; a feature that changes a tool takes
the items it touches.

## Topic: gate
- `A-gate-stray-profraw`: verify against the rebuilt gate first: in legacy's gate, an ad-hoc `cargo llvm-cov` run over the trybuild compile tests left an instrumented proc-macro crate in `target/tests/trybuild/` whose fingerprint omits the wrapper's `-Cinstrument-coverage`; a later gate's statement 2 reused it, and each `rustc` that loaded it wrote `default_%m_%p.profraw` into crate directories, so the gate reported the tree dirty: run the gate's nextest commands with `LLVM_PROFILE_FILE` under `target/`, plus a gate test that checks it (reactive-state phase-2 checkpoint gate)
- `A-rustdoc-warnings`: the gate builds no docs since the process started over (human 2026-11-24), so rustdoc warnings (a broken intra-doc link, a link from a public doc comment to a private item, an unclosed HTML tag) go unchecked: add a `cargo doc` run per workspace with the warnings denied, when the first crate has doc comments worth linking (reactive-state phase 1b part 5, phase-1 checkpoint, phase 3 part 3.6b)
- `A-gate-layers`: the architecture check of the crate dependency layers (specs/architecture/coding-guidelines.md:18) isn't built: the gate has only `cargo deny`'s bans and `cargo machete` (tools/gate/gate.py:179-180), and specs/planned/process-tooling/gate-tiers.md:30 plans the rules as `layers.toml`'s content in the workspace data; when built, it knows machine crates (a core plus its peripherals, `sim-model-bench` the first) as a layer of their own above the core and peripheral crates (the human, 2026-12-03, the design read of memory-access feature 6b)
- `A-corpus-l4-pointer`: corpus/README.md:167 cites tools/gate/l4.py, which doesn't exist (found by the design read of vectors-and-speed feature 1)

## Topic: build
- `A-container-cut-down`: the container image keeps its Rust and cargo tools only for the corpus build and `./x hw` (its tag is the corpus key, human 2026-11-24); when the last Rust user leaves it, cut the image down to what remains (milestone-process-tooling.md feature 3)
- `A-cargo-incremental`: decide whether `./x cargo` sets `CARGO_INCREMENTAL=0`: the native dev build's target was 20 GB against the spike's 14 GB, most likely from the incremental data; measure it, about 6 GB per worktree (specs/planned/process-tooling/measurements.md "What stayed open")

## Topic: vectors
- `A-vectors-conformance-unmapped`: crates/sim-vectors/src/conformance.rs:30 `UNMAPPED`: only `./x vectors conformance` on QEMU can see a wrong value; Unicorn maps neither 0x2002_0000 nor 0x1FFE_0000, and the mutation run starts no QEMU (vector-pipeline's mutation run, 2026-12-06)
- `A-vectors-qemu-batch`: run QEMU once for many vector cases, from one ELF with a harness that loads each case's state and memory, runs its instruction at its pc, saves the result, and catches exceptions; spike it if `gen` is still too slow after vectors-and-speed feature 17 (QEMU's debugger round trips are about two thirds of `gen`'s CPU time; the human, 2026-12-02)

## Topic: bench
- `A-renode-lost-stop`: a Renode run sometimes exits without sending its final stop: in memory-access feature 7's third reference pass (2026-12-03), one Renode run of `membench-code-calls` ended with `bench-reference: membench-code-calls: stops 12, not 120` (`core.measure`'s verdict, tools/bench/core.py:164) after 729 logged runs, and since `reference.py` writes only after every run (tools/bench/reference.py:200), the pass's 729 runs were lost; find why Renode exits early (its UART flush at exit, or the stop's write racing its quit), and retry the one run or write the entries done so far (measurement-report.md, "Wall time")
