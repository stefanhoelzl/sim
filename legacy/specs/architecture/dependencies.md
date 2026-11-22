# Dependencies

Crates: every crate of the workspace
Read first: [crates](crates.md)

The reuse policy: which code the simulator writes itself, which crates it reuses, and what a new crate needs. The
simulator writes its own code where the design is the point: the decoders and the IR, the time model, the
peripheral API and the register DSL, the NVIC and exception model, the semihosting host side, and the GDB
protocol layer. Everything else comes from mature crates. `Cargo.toml` and `Cargo.lock` list the crates and their
versions.

```text
 product crates ───► product dependencies (license allowlist, no duplicate versions)
 harness crates ───► unicorn-engine (GPLv2, oracle-unicorn only), QEMU 11 as an external process
```

## Development harness only
These are never linked into the product:
- `unicorn-engine` (GPLv2), only in the harness crate `oracle-unicorn`.
- QEMU 11 as an external process, built in the env image.
- `cargo-mutants`, a dev tool installed in the env image and pinned in `env/versions.toml` (`./x mutants`); never a
  product dependency.

## Not reused
- Unicorn, Capstone, and dynarmic in the product: the GPL, or C and C++, and a design mismatch.
- Icicle, Styx, zmu, and Renode: reference and porting sources only, permissive, with attribution.

## Details and edge cases
- `postcard` is compact and not self-describing; a machine checks its description's fingerprint before it
  restores a snapshot.
- The build uses `prost` without `prost-build` and `protoc`: the structs of the vendored `profile.proto` live in the repository.
  Its proc-macro `prost-derive` uses `syn` 2, the only `syn` 2 user besides `svd2regs`; no `prost` release uses
  `syn` 3.
- `foldhash` runs at a fixed seed (`fast::FixedState`), so the recorder stays deterministic.
- `ctrlc` with `termination` handles SIGTERM like SIGINT: the first signal sets a flag the run loop checks, the
  second exits with 130.
- The build-id of a profile's mapping is the ELF's GNU build-id note, or the SHA-256 of the file where it has
  none. It's hashed once per `--profile` run, not on the load path.
- `quanta` and `sysinfo` run with `default-features = false`, so `sim-host` holds no `unsafe` and no per-OS code.
- The icache crate has a pin on the exact version `cranelift-jit` uses and moves with Cranelift.

## Guarantees
Gate statement 10 runs `cargo deny check licenses bans` for all six supported host targets:
- The allowed licenses are MIT, Apache-2.0 (also with the LLVM exception), BSD-2-Clause, BSD-3-Clause, ISC, Zlib, and
  Unicode-3.0. GPL only for `unicorn-engine`. MPL-2.0 only for `serialport`, which probe-rs needs in the internal host
  tool `fw-host`; it never ships with the simulator.
- No duplicate versions in the product tree. The justified skips in `deny.toml`: `bitflags` 1 (through
  `region`), `hashbrown` 0.16 (through `gimli`), and `windows-sys` 0.52 (through `region`), all pulled in by
  Cranelift, and `syn` 2 (through `prost-derive`). Build tools may carry duplicates through a justified
  `skip-tree`: `svd-parser`.
- The repository holds `Cargo.lock`.
- The last reviewer runs `cargo deny check advisories` against the RustSec database: a vulnerability, an unsound or
  unmaintained crate, or a yanked version is a finding, handled as [the process](../process/README.md) states. An
  `ignore` entry names the advisory and its reason, and needs the human's approval.

## Performance
The standard SipHash over the stack key was about 70 % of the profile recorder's overhead (42 % to 61 % more time
on the S3, S4, and S5 rows); `foldhash` hashes the packed `u128` key in a few instructions.

## Policy
- A new dependency needs a justification in its commit: purpose and alternatives. A dependency on the hot path,
  or one that replaces a listed part, needs the human's approval; a small utility crate doesn't.
- Minimal features: `default-features = false` where sensible.

## Decisions
- An own RSP layer in `sim-gdb`, not `gdbstub`. Why: its target must own the system between events, and its
  dependency `managed` is `0BSD` only. The GDB server serves its own Cortex-M33 target description with the FPU.
- `postcard` for snapshots. Why: compact; the alternatives were `bincode` and JSON.
- `prost` with checked-in structs for pprof. Why: a stable, small format without code generation at build time;
  the alternative was hand-written encoding.
- `foldhash` for the recorder. Why: fast, deterministic at a fixed seed, and already in the lock; `rustc-hash` is
  weak on keys whose low bits repeat, `ahash` has a random seed by default, and an own multiply-fold hasher is
  own code for a solved problem.
- `ctrlc` for Ctrl-C. Why: `signal-hook` needs more setup, and `libc::signal` needs `unsafe` outside
  `sim-engine`.
- `sha2` for the firmware identity. Why: an own SHA-256 is security-adjacent code for no gain, and a
  non-cryptographic hash is no recognizable firmware ID.
- `quanta` and `sysinfo` for the host ports. Why: own `asm!` and `/proc` readers need `unsafe` or per-OS code.
