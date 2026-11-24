# Milestone: coremark
Goal: the rebuilt core runs CoreMark, measured where the core gains performance.

## Topic: gate
The rebuilt gate's own debt (`tools/gate/`, `x`). A tool or gate item added later goes here.

- `A-gate-one-git-runner`: `git()` in tools/gate/docs.py and in tools/gate/mutants.py, and `x`'s own git calls (`git_common_dir`, the `git()` of the merge step), still run git through their own subprocess calls, beside the gate's one runner `change.checked_git` (one mechanism per concept): route them through it (rebuild feature 3 review, pre-existing)
- `A-tests-live-vale-ini`: tools/gate/test_docs.py (D73a, D73b) and test_vale.py read the live `.vale.ini` through `REPO / docs.VALE_INI`, but specs/tooling-guidelines.md says no test reads the live repository state: test a fixture copy instead (A-docs-py-dead-code plan review)
- `A-invariants-cfg-test`: verify against the rebuilt gate first: legacy's invariants check of gate statement 7 blanked everything from a `#[cfg(test)]` struct field to the end of the next block, so the check didn't read what follows (a `#[cfg(test)]` field of legacy's timer queue hid its `impl`); if tools/gate/invariants.py does the same: blank only the field, plus a test_invariants.py case (reactive-state phase 3, FREF)
- `A-gate-stray-profraw`: verify against the rebuilt gate first: in legacy's gate, an ad-hoc `cargo llvm-cov` run over the trybuild compile tests left an instrumented proc-macro crate in `target/tests/trybuild/` whose fingerprint omits the wrapper's `-Cinstrument-coverage`; a later gate's statement 2 reused it, and each `rustc` that loaded it wrote `default_%m_%p.profraw` into crate directories, so the gate reported the tree dirty: run the gate's nextest commands with `LLVM_PROFILE_FILE` under `target/`, plus a gate test that checks it (reactive-state phase-2 checkpoint gate)
- `A-rustdoc-warnings`: gate statement 9's doc build doesn't deny rustdoc warnings, so a broken intra-doc link, a link from a public doc comment to a private item, or an unclosed HTML tag goes uncaught, and a crate outside the doc build isn't checked at all: deny the warnings in that build, consider a private-items doc build (`cargo doc --document-private-items`) beside it, and build the docs of every crate (merges A-machine-doc-private-links, A-private-doc-links, and A-crate-private-doc-links, whose broken links in legacy's crates go with legacy; reactive-state phase 1b part 5, phase-1 checkpoint, phase 3 part 3.6b)
- `A-docs-bare-fences`: when the Markdown examples run as doctests of the root workspace's `doc-examples` crate (tools/gate/checks/rust.py), the docs check must pick the rust blocks as rustdoc does: rustdoc also compiles fences with an empty info or only attributes (`no_run`, `no_run,ignore`); audit the tree and cover them (A-docs-checks step 5 FIXUP)
- `A-capture-queue-name`: two files are called the hardware-capture queue: the L1 disagreements in tests/vectors/hw-capture-queue/*.jsonl (tests/vectors/README.md) and the questions for silicon in specs/hardware/capture-queue.md; testing.md "Concepts" defines the term once: settle which holds what, or rename one (feature 5 review, pre-existing)
- `A-vectors-bench-rewrite`: `./x vectors` and `./x bench` still run legacy's tools in the container (`./x vectors` the `l1` tool of legacy's `oracle-unicorn`, `./x bench` from legacy/bench/): rewrite both for the rebuilt workspace, natively where they can (R61; milestone-process-tooling.md feature 3)
- `A-container-cut-down`: the container image keeps its Rust and cargo tools only for the corpus build, `./x hw`, `./x vectors`, and `./x bench` (R56: its tag is the corpus key); when the last Rust user leaves it, cut the image down to what remains (milestone-process-tooling.md feature 3)
- `A-cargo-incremental`: decide whether `./x cargo` sets `CARGO_INCREMENTAL=0`: the native dev build's target was 20 GB against the spike's 14 GB, most likely from the incremental data; measure it, about 6 GB per worktree (specs/planned/process-tooling/measurements.md "What stayed open")

## Topic: workspace
The rebuilt root workspace's layout, decided when CoreMark brings it.

- `A-test-binaries-profiles`: fewer test binaries per crate, the larger lever on build time and disk, and the profile set of the root `Cargo.toml`: design items of the root workspace (milestone-process-tooling.md feature 2)

## Topic: benchmarks
- `A-coremark-embench-port`: take back `coremark-port` and `embench-port` from legacy/bench/ for the rebuilt workspace, with the `./x bench` rewrite (A-vectors-bench-rewrite); what no milestone takes back is deleted with legacy/ (R61, R62)

## Topic: run-loop
- `A-idle-run-granules`: a run with nothing due goes to its end or its next due entry at once; legacy's `Machine::run_for` on a machine with nothing due still stopped at the end of every 1 ms stop granule, so a run's host time grew with its simulated time (an empty `Harness` with a crystal: 0.2 s per 2^52 ps), and a `Harness` `advance` to `Instant::MAX` never ended: the run loop's tests assert that a run to `Instant::MAX` on an idle machine ends (reactive-state phase 3, HFIX2 defect 2 and T6a1)
