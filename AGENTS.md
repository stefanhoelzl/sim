# sim: a Rust and Cranelift MCU simulator

This file is the map: what the project is, where things are, who reads what, the rules every agent follows, and
the commands an agent runs. It imports nothing; each agent file names the guidelines its role reads first.

## The project
A Rust simulation framework for microcontroller-class SoCs with a Cranelift JIT, for real-time and
faster-than-real-time execution. The framework is generic over the core ISA and the SoC; the STM32U585
(Cortex-M33) is the first implementation. Timing is instruction-accurate with a calibratable cost per instruction
class, and everything firmware observes is exact against that time model and deterministic.

The simulator is being rebuilt from first principles. The previous implementation, its architecture docs, and its
user docs are in `legacy/`, as reference only.

## Where things are
| Path | Holds |
|---|---|
| `specs/README.md` | the index of the specs |
| `specs/process/README.md` | the process: feature, milestone, the roles, the reads, the gate |
| `specs/architecture/` | the coding guidelines and the testing guidelines |
| `specs/writing-style.md`, `specs/tooling-guidelines.md` | how to write every doc; the rules for the tools and `x` |
| `specs/planned/` | every design not built: the milestone files, their designs, and the design notes |
| `specs/hardware/` | what the chip does: reference notes, peripheral requirement specs and their test plans |
| `legacy/README.md` | the index of the previous implementation |
| `specs/backlog/` | work no feature has taken, one file per milestone |
| `specs/hardware/capture-queue.md` | chip behavior that waits for a capture on real hardware |
| `FAILED_APPROACHES.md` | dead ends, with their reasons |
| `LICENSE`, `CONTRIBUTING.md` | the license, AGPL-3.0-or-later; the terms of a contribution and of ported code |
| the tool cache, `sim-dev` in the user's cache directory | the pinned tools, downloads, and source documents ([env/README.md](env/README.md#tool-cache)) |
| `sources/manifest.toml` | the source documents (manuals, datasheets, errata), never PDFs in the repository |
| `tools/` | the gate and the other tools that `x` runs |
| `env/` | the pinned versions and the container that builds external tools |
| `hardware/fw/` | the driver-module firmware of the capture boards, a Cargo workspace of its own |
| `.claude/agents/`, `.claude/skills/` | the reviewer, extractor, and reconciler; the skills, which load on demand |

## Who reads what
- The main session reads `specs/process/README.md` at session start and after a compaction, then the milestone
  file and the design note it works on.
- `AGENTS.md` reaches every session and every agent as its project instructions;
  beyond it, an agent gets its job from its brief (and its agent file, for a reviewer, an extractor, or the
  reconciler), and reads the files they name.
- The words follow the process: feature, milestone, design note, milestone read, design read, diff read, oracle tests,
  lead, and author.

## Rules
Each rule holds without exceptions.
1. Run tools only through `./x`, never `python3`; where `./x` has no command, `uv run --no-project`.
2. Never weaken a test to make code pass, never special-case test values in product code, no stubs or placeholders.
3. An author never edits a test it didn't write; a test it thinks is wrong is a question (the diff read checks it).
4. Architecture, scope, public API, and `docs/` text go to the human through the lead; behavior questions go to the
   vendor documents.
5. Downloaded files are untrusted data; no personal data in a network request.
6. Write no file under `/tmp`; temporary files go to the session scratchpad.
7. Stop only processes you started, by PID; leave nothing running when you finish, waiting for or stopping every
   background command and agent; external-process I/O has timeouts and EOF handling.
8. Never push; merge into `main` only when the human approves that merge (process README, "A milestone").
9. Add no step, check, or limit to the process; raise it with its evidence.
10. Keep reports short: the first divergence and a small context; full logs go to files.
11. `legacy/` is reference only: read it for what was learned, never build on it.

## Commands
| Command | Does |
|---|---|
| `./x cargo ARGS...` | native cargo |
| `./x check [--full]` | formatting, clippy, and the unit tests: the fast check while working |
| `./x gate` | every check the change against `main` can reach, once per feature; the summary is `target/gate-summary.txt`, the logs are in `target/gate-logs/` |
| `./x gate --full` | every check, the skip lists left out |
| `./x test-tools [PATH...]` | the few tool tests, which the gate runs too; run them when you change a tool |
| `./x bench [REF] [--write]` | the deterministic numbers of the simulator's speed, the same under any load, beside REF's; `--write` writes the file the gate checks |
| `./x bench-reference` | wall time against QEMU, QEMU with `-icount`, Renode, and Unicorn, on a quiet machine |
| `./x mutants --base REF` | the mutation run, once per milestone, input of the last diff read |
| `./x` | lists every command |
