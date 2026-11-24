# Tooling guidelines

Rules for the tooling: the Python under `tools/` and the task runner `x`. The simulator's Rust code follows
`specs/architecture/coding-guidelines.md` instead.

- A tool is a short list of external commands. Logic of its own needs a reason: a check no external tool does.
- A tool fails loudly: one line on stderr, prefixed with the command name, and exit code 1; no traceback.
- A tool writes nothing outside `target/` and the session scratchpad, and its tests write only below `target/`.
- A tool test exists only where a tool bug would pass something wrong silently, and runs in seconds.
