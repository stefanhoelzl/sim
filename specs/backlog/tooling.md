# Milestone: tooling
Goal: the tools' own debt (`x`, `tools/`, `env/`). No milestone has it as its goal; a feature that changes a tool takes
the items it touches.

## Topic: gate
- `A-gate-stray-profraw`: verify against the rebuilt gate first: in legacy's gate, an ad-hoc `cargo llvm-cov` run over the trybuild compile tests left an instrumented proc-macro crate in `target/tests/trybuild/` whose fingerprint omits the wrapper's `-Cinstrument-coverage`; a later gate's statement 2 reused it, and each `rustc` that loaded it wrote `default_%m_%p.profraw` into crate directories, so the gate reported the tree dirty: run the gate's nextest commands with `LLVM_PROFILE_FILE` under `target/`, plus a gate test that checks it (reactive-state phase-2 checkpoint gate)
- `A-rustdoc-warnings`: the gate builds no docs since R65, so rustdoc warnings (a broken intra-doc link, a link from a public doc comment to a private item, an unclosed HTML tag) go unchecked: add a `cargo doc` run per workspace with the warnings denied, when the first crate has doc comments worth linking (reactive-state phase 1b part 5, phase-1 checkpoint, phase 3 part 3.6b)

- `A-mutants-linker-exec`: `./x mutants` failed its unmutated baseline: cargo-mutants' copy of the tree couldn't execute `tools/linker/cc-mold` (the relative linker of `.cargo/config.toml`; the copy apparently loses its exec bit), so every run needs `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=<tree>/tools/linker/cc-mold` (cortex-m-core feature 6): make the copy keep it, or point the linker at the source tree; no tool test, since it fails loudly

## Topic: build
- `A-container-cut-down`: the container image keeps its Rust and cargo tools only for the corpus build and `./x hw` (R56: its tag is the corpus key); when the last Rust user leaves it, cut the image down to what remains (milestone-process-tooling.md feature 3)
- `A-cargo-incremental`: decide whether `./x cargo` sets `CARGO_INCREMENTAL=0`: the native dev build's target was 20 GB against the spike's 14 GB, most likely from the incremental data; measure it, about 6 GB per worktree (specs/planned/process-tooling/measurements.md "What stayed open")

## Topic: vectors
- `A-vectors-it-positions`: the `it` class places an instruction only after its IT (any position for most, the last for branches) but never generated TST, TEQ, CMP, or CMN in a non-last position, so 8 500 vectors missed sim-isa-armv8m's `writes_pc` defect that 5 Embench kernels hit (cortex-m-core feature 4, c032c6ed7): the rebuild's generator covers every class in every IT position
- `A-vector-generator`: `./x vectors` runs the legacy `l1` tool, built once by `./x tools` from the tag legacy-final (R65): give the rebuild its own vector generator, natively (the vector half of A-vectors-bench-rewrite; the benchmark half is cortex-m-core feature 5)
