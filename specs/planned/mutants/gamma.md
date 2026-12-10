# Feature 1: the mutation run on cargo-gamma

Status: agreed by the human (2026-12-10). Milestone: [mutants](README.md). Evidence: [the spike](spikes/gamma.md).

## Goal
`./x mutants --base REF` runs cargo-gamma 0.9.0 once per Cargo workspace on the Rust changed since REF, with the ISA,
the engine, and the model in scope, and a triage agent sorts its survivors for the diff read. cargo-mutants, the
mutant groups, and the tool's own job and timeout logic go. Done when the tests below pass, a run on a real diff
reports its counts and its survivor list, and `./x gate` passes.

## What changes
- **`gamma.toml`** at the root and at `hardware/fw/`, cargo-gamma's own configuration, which it reads from the
  directory it runs in; it replaces `[workspace.metadata.gate.mutant-groups]` (Cargo.toml:39-54,
  hardware/fw/Cargo.toml:27-47). Each names `packages` (what to mutate), `test-packages` (whose tests decide;
  cargo-gamma runs only the tests that reach a mutant), `profile = "mutants"`, and
  `mutators = ["@default", "!literal.str_to_empty", "!literal.str_to_xyzzy"]`.
  - Root: sim, sim-isa-armv8m, sim-engine, sim-model-cortex-m, sim-vectors, sim-vectors-format, sim-model-bench;
    the same seven as test packages.
  - `hardware/fw/`: fw-protocol, fw-core, fw-host, vectors-protocol, vectors-oracle; the same five as test packages.
- **`[profile.mutants]`** in both workspace manifests: `inherits = "release"`, `lto = false`, `codegen-units = 16`,
  `debug = false`, `debug-assertions = true`, `overflow-checks = true`; the root's equals `[profile.fuzz]`
  (Cargo.toml:158-164), which the spike measured. A profile of its own, since the fuzzer's may change for fuzzing,
  and `hardware/fw/`'s `release` (fat LTO, one codegen unit, debug info) is the firmware image's.
- **tools/gate/mutants.py**, rewritten: for each workspace with a `gamma.toml` (workspace.py's `discover`), the
  workspace's `git diff --relative REF`, cut to the files below the `src/` of the packages `gamma.toml` names
  (cargo-gamma refuses a diff that names Rust source outside its selection, and code outside `src/` is tests and
  examples); an empty cut prints `<ws>: no changed code` and runs nothing. Otherwise one
  `cargo-gamma gamma run --in-diff <cut> --artifact-dir target/mutants/<ws> --color never --progress never`,
  in the workspace's directory, with the absolute linker of `.cargo/config.toml` in the environment (cargo-gamma
  builds in a copy below the target directory, where the relative path doesn't resolve). Then, from
  `gamma-report.json`, one line per workspace with the killed, survived, timeout, out-of-memory, and unviable
  counts, and `target/mutants/<ws>/survived.txt`: one line per survivor, `file:line:column: description
  [mutator]`. Exit 1 when cargo-gamma fails or a mutant survives. `<ws>` is `root` or the workspace's directory with
  `/` as `-`.
- **`./x mutants --base REF`** loses `--group` (no groups); `x`'s help line (x:23-24) and `mutants_run`
  (x:1010-1014) say cargo-gamma.
- **The install:** env/versions.toml's cargo-mutants download (:116-120) becomes cargo-gamma's crate,
  `https://static.crates.io/crates/cargo-gamma/cargo-gamma-0.9.0.crate` with its sha256; `./x tools` unpacks it and
  runs `cargo install --path <unpacked> --locked --root <CACHE>/native/cargo-gamma-0.9.0`, the program linked from
  `~/.cache/sim-dev/bin` like the native builds. `--locked` holds the crate's own Cargo.lock, so every dependency is
  pinned by checksum; cargo fetches them from crates.io at install time. cargo-mutants leaves NATIVE_TOOLS (x:197)
  and the container (env/Containerfile:75-77); cargo-gamma doesn't enter the container, since `./x mutants` runs
  natively.
- **workspace.py** drops `mutant-groups` (:7, :16, :42, :186-193), so old data fails loudly as an unknown key;
  host.py's docstring (:2) loses `./x mutants`.
- **The triage agent**, `.claude/agents/mutant-triage.md`, read-only but for its output: given the run's
  `survived.txt` files, the reports, and the diff, it writes `target/mutants/triage.md` with three lists, missing
  tests, equivalent mutants, and noise (a `Debug` impl, a log text), one reason each at `file:line`. The lead starts
  it after the run, before the last diff read.
- **The reviewer** (reviewer.md:64-66): item 7 reads the triage's three lists; it moves a mutant between lists where
  the reason doesn't hold. A missing test goes to the author; an equivalent mutant the read accepts gets a comment
  directive beside its code, `// #[gamma::skip(<mutator>, reason = "...")]` (the comment form needs no dependency),
  written by the author; one only an oracle can catch becomes a backlog item.
- **Docs:** testing.md "Mutation testing" (:155-175, :235) and its glossary entry (:62-63); process README step 4
  (:72-73) and the roles table (the triage agent); AGENTS.md's command row (:70) and its agents row;
  FAILED_APPROACHES.md: cargo-mutants' rebuild per mutant, and cargo-gamma in the dev profile or under nextest
  (the watchdog), each with the spike's numbers.

## Public API
None: a tool's internals and the workspace data. `./x mutants --base REF` keeps its form; `--group` goes.

## Tests that decide "done"
tools/gate/test_mutants.py, rewritten, where a tool bug would pass something wrong silently:
- the diff cut: a diff with files below a named package's `src/`, below its `tests/`, and in an unnamed package keeps
  only the first, whole hunks intact; an empty cut is empty;
- the verdict from a `gamma-report.json` written in the test: the counts, the survivor lines in file order, exit 1
  with one survivor, exit 0 with none, and a failed cargo-gamma (a missing report) is a failure, not a pass;
- the usage: `--base` required, `--group` rejected, each with one stderr line and exit 1.

Then `./x test-tools tools/gate`, a real `./x mutants --base <ref>` on a diff that changes `sim` and one workspace
without changed code, and `./x gate`.

## Risks
- cargo-gamma is three months old; a release may change its report's schema. The tool reads only `files`, each
  mutant's `status`, `location`, `description`, and `mutatorName` (the spike's report), and a missing key is one
  error line.
- cargo-gamma's memory control relaunches it in a systemd user scope; without a user manager it runs unbounded and
  says so.
- The install fetches crates from crates.io; `./x tools` already needs the network for its downloads.
- A survivor costs a minute or more, so a milestone that leaves hundreds runs near an hour; the spike's 295 were
  untested new exception code.

## Deletes
cargo-mutants (download, install, container layer), the `mutant-groups` data and its reader, mutants.py's job count
(`jobs`, `JOB_MEMORY`), test timeout (`test_timeout`, the timed run), build timeout, and tree copy (`copy_dir`,
`links`, `copy_env`), and their tests.
