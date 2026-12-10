# Tooling guidelines

Rules for the tooling: the Python under `tools/` and the task runner `x`. The simulator's Rust code follows
`specs/architecture/coding-guidelines.md` instead.

- Three layers: `x` calls only stage modules, one per command (its table `COMMANDS`); a stage module reaches a pinned
  tool only through that tool's module in `tools/tool/`, and only when it uses it, never at import. Host programs
  (podman, git, uv, cc, cmake, valgrind) stay as they are.
- A tool is a short list of external commands. Logic of its own needs a reason: a check no external tool does.
- A tool fails loudly: one line on stderr, prefixed with the command name, and exit code 1; no traceback.
- A tool writes nothing outside `target/`, the session scratchpad, and the
  [tool cache](../env/README.md#tool-cache), and its tests write only below `target/`.
- A tool test exists only where a tool bug would pass something wrong silently, and runs in seconds.
