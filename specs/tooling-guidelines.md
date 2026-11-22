# Tooling guidelines

Rules for the test and process tooling: the Python under `tools/` and the task runner `x`. The simulator's Rust code
follows `specs/architecture/coding-guidelines.md` instead.

- Every command-line error is one line on stderr, prefixed with the command name, and exit code 1; no traceback
  reaches the user.
- A command that writes refuses before its first change, or completes; it never leaves a half-written state.
- Tools read git through plumbing commands (`diff-index`, `rev-parse`, `ls-tree`, ...), never through porcelain
  output that user configuration can change.
- Tests run on temporary repositories and on fixture copies of real data; no test reads or writes the live
  repository state, and no new test skips itself.
- A closed output pipe ends the command quietly.
