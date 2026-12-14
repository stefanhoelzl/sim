# Feature 5: the speed check in CI
Status: built, after its design read and its diff read. Milestone: [ci](README.md), feature 5. No public API: the gate and the
workflow are process tooling.

The speed check (`tools/gate/speed.py`) compares `./x bench`'s callgrind counts with `bench/numbers.toml` and with
`main`'s. Feature 2 skips it on a host whose CPU model differs from the file's `cpu`, on the premise that callgrind
passes the host's CPUID through. That premise is wrong: under valgrind, glibc and Rust's feature detection see
valgrind's synthetic CPU (an Intel Haswell with fixed cache sizes: `target/bench-cpus/local/diag-valgrind.txt` against
`diag-native.txt` of the measuring session), so every host that gets the same synthetic CPU picks the same code paths.
Measured (2026-12-10, `target/bench-cpus/`): all 55 benchmarks gave identical counts, the generated code's and Rust's,
on an AMD Ryzen 7 7840U, an Intel Xeon Platinum 8573C, and two AMD EPYC 7763, with glibc 2.39, valgrind 3.22.0, and
rustc 1.99.0 on each. On the runner the check takes 27 s to 30 s inside the full gate (`target/gate-timing/`), and
apt installs valgrind 3.22.0 in 20 s to 40 s. The human decided (2026-12-10): the speed check runs in CI, inside the
one gate job, no parallel job; this changes the milestone's scope, which had "the speed check on a hosted runner" out.

## The changes
- `bench.tools()` (`tools/bench/bench.py:138-142`) and `TOOLS` (`:33`) keep rustc, libc, and valgrind; `cpu` goes
  from the key and from `bench/numbers.toml`, and `bench.cpu()` (`:133-135`), whose only other caller is the host skip,
  is deleted. `./x bench-reference` keys by `core.machine_key` (`tools/bench/reference.py:166`, `core.py:199`),
  unchanged. The `format` stays 2: `parse` reads only the `TOOLS` keys (`bench.py:164`), so `main`'s file, which still
  holds `cpu`, parses and compares.
- The guard: valgrind 3.22's VEX picks its synthetic CPUID by the host's capabilities and passes some host bits
  through. The author reads the CPUID case of `VEX/priv/guest_amd64_toIR.c` and its helpers at 3.22.0, cites them in
  `tools()`'s docstring, and `tools()` requires exactly the host flags that decide the synthetic CPU or reach it (by
  the design read's recollection, `avx2`, `f16c`, `rdrand`, `rdseed`), read through `common.cpuinfo(root)` so a test can
  feed it. A host without one fails in one line, in `./x bench` too.
- `speed.host_skip` (`tools/gate/speed.py:94-101`), the gate's `host_bound` mark, and `select`'s host branch
  (`tools/gate/gate.py:258-259`, `:277-293`, `:318`) are deleted: the check runs on every host, and fails "write it
  anew" when a pinned tool differs, as today.
- The workflow (`.github/workflows/gate.yml`): `actions/checkout` with `fetch-depth: 2`, so a push to `main` has
  `HEAD^` (`speed.main_text`, `speed.py:81`); on `pull_request` only, a step `git fetch --no-tags --depth=1 origin
  +refs/heads/main:refs/heads/main` (git refuses that fetch into a checked-out `main`, and the public repository needs
  no credentials); `sudo apt-get update && sudo apt-get install -y valgrind` before the gate. A `workflow_dispatch`
  run from another branch has no local `main`: its speed line says "not comparable (no local main)", and the check
  passes on the file.
- Docs, each with the fact it states: `specs/planned/vectors-and-speed/bench-tools.md` at `983c36404` (the risk "Counts on another
  machine are never equal", corrected with the measurement; "CPU" among the file's keys and in "not comparable",
  `:28`, `:30`, `:36`, `:39`); `specs/architecture/testing.md:144-145`; the process README's gate section (`:111`,
  `:126-129`), the end of a milestone (the pull request's workflow green and the human's approval, the speed line
  from the workflow's summary, without the local `./x bench`; the human, 2026-12-10), and the limit "numbers depend on
  the CPU model" (`:159`); `tools/gate/gate.py`'s docstring (`:24-26`); the milestone file ("done when" `:30-31`, out
  of scope `:39`, "Foreign host" `:63-65`, feature 2's `:116-117`, the decisions `:169`, `:176-177`), with the human's
  decision recorded.

## Tests that decide done
- Tool tests: `tools()` without `cpu`; a host missing a required flag fails with its one line; a file with an extra
  `cpu` key (as `main`'s) parses and is comparable; a differing valgrind still fails "write it anew".
- Test changes, named for the diff read (AGENTS.md rule 3): `tools/gate/test_limits.py:42` iterates `("tools", "cpu")`
  and goes to another tool key; `tools/bench/test_numbers.py:42`'s name ("tool cpu or elf") loses `cpu`;
  `tools/gate/test_scope.py:169-177` and `:185-204` (`HostTest`) and the host half of `:161-167` are deleted with the
  mechanism they test.
- `./x bench --write` locally rewrites `bench/numbers.toml` without `cpu`, every count unchanged.
- The workflow's run on the milestone's pull request: the speed line reports the rises against `main`, and the check
  passes.
- `./x gate` passes.

## Risks
- A valgrind release with another synthetic CPU changes the counts; the pinned version catches it.
- A host whose CPUID has AVX while its XSAVE leaf lacks the YMM state keeps Linux's `avx` flag, and valgrind gives it
  another CPU (diff read: arch/x86/kernel/fpu/xstate.c drops only YMM from XCR0); its counts differ, so the speed check
  fails "write it anew", loudly, unless such a host writes the file.
