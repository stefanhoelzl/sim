//! Passes the git commit the binaries are built from to the profile's context (`SIM_GIT_COMMIT`,
//! profiling.md "Concepts"); `unknown` where there is no git or no repository.
//!
//! Cargo scopes a build script to the package, not to a target: whatever it emits (`rustc-env`, or a file in
//! `OUT_DIR` that only the binaries include; tried, same result) re-runs the script on a new commit and marks the
//! library and its dependents stale. Measured: a commit alone rebuilds this package and its test binaries in
//! about 3 s (test profile, `sccache`). Keeping the library out would take the two binaries into a package of
//! their own, which breaks `CARGO_BIN_EXE_*` in `tests/` and the `-p sim-board-stm32u585 --bin` calls of the
//! gate and benchmark tools.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| text.trim().to_owned())
}

fn main() {
    // The reflog of HEAD grows with every commit and checkout of this worktree.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo:rerun-if-changed={log}");
    }
    let commit = git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    println!("cargo:rustc-env=SIM_GIT_COMMIT={commit}");
}
