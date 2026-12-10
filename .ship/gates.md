## Gate
```bash
./x gate
```
The scoped gate (specs/process/README.md, "The gate"): every check the change against the merge-base with `main` can
reach, per Cargo workspace fmt, clippy, the test classes, bench, doctests, coverage, deny, and machete; the speed check
on the machine that wrote `bench/numbers.toml`; the tool tests; links and Vale. It exits 1 when any check fails, and
`target/gate-summary.txt` names each check with its result. CI runs the same gate with `--full`. A docs-only change
runs only links and Vale, in seconds; a Rust change takes about 2 to 3 minutes.
