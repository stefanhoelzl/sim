# Feature 1: the mutation run on cargo-gamma

Status: agreed by the human (2026-12-10); revised after the design read, the survivors to the author (the human,
2026-12-10); revised after the diff read (the human, 2026-12-10). Milestone: [mutants](README.md). Evidence: [the spike](spikes/gamma.md).

## Goal
`./x mutants --base REF` runs cargo-gamma 0.9.0 once per Cargo workspace on the Rust changed since REF, with the ISA,
the engine, and the model in scope; the author of the milestone's last feature sorts and fixes the survivors, and the
diff read checks the sorting. cargo-mutants, the mutant groups, and the tool's own job and timeout logic go. Done when
the tests below pass, a real run reports its counts and survivors in both workspaces, a survivors-only run after a
fix shows the fix, and `./x gate` passes.

## What changes
- **`gamma.toml`** at the root and at `hardware/fw/`, cargo-gamma's own configuration, which it reads from the
  directory it runs in; it replaces `[workspace.metadata.gate.mutant-groups]` (Cargo.toml:39-54,
  hardware/fw/Cargo.toml:27-47). Each names `packages` (what to mutate), `test-packages` (whose tests decide;
  cargo-gamma runs only the tests that reach a mutant), `profile = "mutants"`,
  `mutators = ["@default", "!literal.str_to_empty", "!literal.str_to_xyzzy"]`, and `build-timeout = 1200.0`
  (seconds of one compiler invocation: a mutant of the compile-time tables can loop the compiler, handler-tier
  feature 6; the spike's whole builds took 2 to 7 min). The job count stays cargo-gamma's default, one more than the
  cores.
  - Root: sim, sim-isa-armv8m, sim-engine, sim-model-cortex-m, sim-vectors, sim-vectors-format, sim-model-bench;
    the same seven as test packages.
  - `hardware/fw/`: fw-protocol, fw-core, fw-host, vectors-protocol, vectors-oracle; the same five as test packages.
- **`[profile.mutants]`** in both workspace manifests: `inherits = "release"`, `lto = false`, `codegen-units = 16`,
  `debug = false`, `debug-assertions = true`, `overflow-checks = true`; the root's equals `[profile.fuzz]`
  (Cargo.toml:158-164), which the spike measured. A profile of its own, since the fuzzer's may change for fuzzing,
  and `hardware/fw/`'s `release` (fat LTO, one codegen unit, debug info) is the firmware image's.
- **tools/gate/mutants.py**, rewritten. For each workspace with a `gamma.toml` (workspace.py's `discover`):
  1. empty `target/mutants/<ws>/` (with `--survivors`, only its `rerun/` and `survived-rerun.txt`, so the full run's
     report and survived.txt stay for the diff read);
  2. cut the workspace's `git diff --relative --src-prefix=a/ --dst-prefix=b/ REF` (the prefixes fixed against a
     user's `diff.noprefix`) to the files below the `src/` of the packages `gamma.toml` names, a file by its new
     path, a deleted file by its old one (cargo-gamma refuses a diff that names Rust source outside its selection;
     code outside `src/` is tests and examples); an empty cut prints `<ws>: no changed code` and runs nothing;
  3. run `cargo-gamma gamma run --in-diff <cut> --artifact-dir target/mutants/<ws> --cache-dir
     target/mutants/cache/<ws> --color never --progress never` in the workspace's directory. cargo-gamma copies the
     tracked tree and keeps the copy, its build, its lock, and its campaign state in the cache directory, its
     all-in-one layout, which it allows inside the source tree; not `XDG_CACHE_HOME`, the default layout's scratch
     directory, which cargo-gamma refuses inside the workspace ("Configure the platform cache home outside the
     workspace or pass --cache-dir", cargo-gamma-lib's exec/workspace.rs:2120-2137). The cache persists between runs,
     so a rerun reuses the build; deleting the directory starts cold. The subprocess has a timeout of 3 h;
  4. a cargo-gamma exit other than 0 is the workspace's failure, reported before any report is read;
  5. from `gamma-report.json`: one line per workspace with the counts of killed, survived, timed out, out of memory,
     no coverage, pending, not built, flaky, unviable, and suppressed mutants, every mutant in one count, telling the
     exported `Survived` and `Ignored` statuses apart by their `statusReason` prefixes (`timed out: `,
     `out of memory: `, `not built: `, `flaky: `; cargo-gamma-lib's report.rs; the rest of `Ignored` is a
     suppression), and `target/mutants/<ws>/survived.txt`, one line per mutant of every count but killed, unviable,
     and suppressed: `file:line:column: <statusReason or description, where present> [mutator]`. A status cargo-gamma
     0.9 doesn't write is one error line.
  `./x mutants` exits 1 when cargo-gamma fails or any mutant is in the run's list. `<ws>` is `root` or the
  workspace's directory with `/` as `-`. The linker needs no environment of its own: the root's copy holds
  `.cargo/config.toml` and `tools/linker/` alike. `hardware/fw/`'s copy holds only that workspace's tracked tree, no
  rust-toolchain.toml and no `.cargo/config.toml`: it builds with the root's toolchain, target directory, and linker
  only because its cache lies below the root's `target/`, where rustup and cargo find the root's files by walking up.
  The real runs confirm both.
- **`./x mutants --base REF [--survivors]`**: `--group` goes (no groups). `--survivors` reruns, with `--mutant <id>`
  once for every mutant the full run's survived.txt lists (their IDs from the full run's kept report), so each gets a
  fresh verdict; cargo-gamma's `--only-survivors` would rerun only the plain survivors, none with a `statusReason`
  (cargo-gamma-lib's elements/digest.rs:144). The rerun's artifacts go to `target/mutants/<ws>/rerun/`, its list to
  `target/mutants/<ws>/survived-rerun.txt`; the full run's survived.txt stays untouched; the rerun's line and exit
  code are the rerun's. `x`'s help line says cargo-gamma. The stage installs cargo-gamma and mold through their tool
  modules on first use, and a tool it can't install is one line, `x mutants: <tool>: <reason>`, as main's stages do.
- **The install:** a tool module, tools/tool/gamma.py, replaces cargo-mutants' (tools/tool/mutants.py, which goes);
  env/versions.toml's cargo-mutants download becomes cargo-gamma's crate,
  `https://static.crates.io/crates/cargo-gamma/cargo-gamma-0.9.0.crate` with its sha256. On first use the module
  fetches the crate into the tool cache, unpacks it in a scratch directory, and runs `cargo install --path <unpacked>
  --locked --root <unpacked>` with `RUSTUP_TOOLCHAIN` from rust-toolchain.toml, under the module's lock; the unpacked
  tree, with its VERSION stamp, replaces `<cache>/native/cargo-gamma-0.9.0/` once complete, and the program is linked
  from `<cache>/bin`. A matching stamp builds nothing. `--locked` holds the crate's own Cargo.lock, so every
  dependency is pinned by checksum; cargo fetches them from crates.io at install time. `./x cargo gamma` finds it as
  `./x cargo mutants` found cargo-mutants (tools/cargo/cargo.py). cargo-mutants leaves the container
  (env/Containerfile); cargo-gamma doesn't enter it, since `./x mutants` runs natively.
- **workspace.py** drops `mutant-groups` (:2, :7, :16, :42, :185-188, :193, :196), so old data fails loudly as an
  unknown key; host.py's docstring (:2) loses `./x mutants`; the comments at Cargo.toml:13-15 and
  hardware/fw/Cargo.toml:16 lose `./x mutants` and the mutant group.
- **The survivors, at the milestone's last feature:** `./x mutants` runs beside `./x gate`, before the diff read. The
  author sorts every line of survived.txt: a missing test it writes; an equivalent mutant gets
  `// #[gamma::skip(<mutator>, reason = "...")]` beside its code (the comment form needs no dependency; cargo-gamma's
  README, "The comment form"); noise (a `Debug` impl, a log text) goes in a list with a reason; a gap only an oracle
  can catch becomes a backlog item. Then `./x mutants --base REF --survivors` shows the new tests kill their mutants.
  The author's sorting, with the full run's survived.txt and the rerun's survived-rerun.txt, goes to the diff read.
- **The reviewer** (reviewer.md:64-66): item 7 checks the author's sorting: each skip's reason holds, each noise item
  is noise, each missing test's mutant is gone from survived-rerun.txt.
- **Docs:** testing.md "Mutation testing" (:155-175, :235) and its glossary entry (:62-63); process README step 4
  (:72-73); AGENTS.md's command row (:70); FAILED_APPROACHES.md: cargo-mutants' rebuild per mutant, and cargo-gamma in
  the dev profile or under nextest (the watchdog), each with the spike's numbers.

## Public API
None: a tool's internals and the workspace data. `./x mutants --base REF` keeps its form; `--group` goes,
`--survivors` comes.

## Tests that decide "done"
tools/gate/test_mutants.py, rewritten, where a tool bug would pass something wrong silently:
- the diff cut: a diff with files below a named package's `src/`, below its `tests/`, and in an unnamed package keeps
  only the first, its hunks intact; an empty cut is empty;
- the verdict from a `gamma-report.json` written in the test: the counts, with `Survived` and `Ignored` told apart by
  their reasons; survived.txt lists a survivor, a timeout, an out-of-memory mutant, a `NoCoverage`, a `Pending`, and
  a not-built mutant, in file order, and not a kill, an unviable mutant, or a suppression; exit 1 with any listed,
  exit 0 with none; a mutant without `description` is read;
- a failed cargo-gamma (exit 3) with an earlier report in the directory is a failure, and that report is not read;
- a rerun passes `--mutant` with exactly the IDs of the listed mutants, a timeout and a `NoCoverage` one included,
  and the full run's survived.txt survives the rerun, whose list goes to survived-rerun.txt.

Then `./x test-tools tools/gate`; a real `./x mutants --base <ref>` on a range that changes `sim` and an fw crate, so
both workspaces run; one survivor fixed by a test and `./x mutants --base <ref> --survivors` showing it killed; and
`./x gate`.

## Risks
- cargo-gamma is three months old; a release may change its report. The tool reads `files`, and of each mutant
  `status`, `location`, `mutatorName`, and the optional `statusReason` and `description`; a missing required key is
  one error line.
- cargo-gamma's memory control relaunches it in a systemd user scope; without a user manager it runs unbounded and
  says so. Its default job count uses every core, so the machine is busy for the run.
- The install fetches crates from crates.io; the tool modules already need the network for their downloads.
- A survivor costs a minute or more, so a milestone that leaves hundreds runs near an hour; the spike's 295 were
  untested new exception code.
- The author judges its own code's mutants; the diff read is the check.

## Deletes
cargo-mutants (download, install, container layer), the `mutant-groups` data and its reader, mutants.py's job count
(`jobs`, `JOB_MEMORY`), test timeout (`test_timeout`, the timed run), build timeout, and tree copy (`copy_dir`,
`links`, `copy_env`), and their tests; workspace.py's `outside` field and `outside_paths`, which only the tree copy
read.
