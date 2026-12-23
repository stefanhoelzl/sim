# Feature 3b: the report

What the author of [own-registers.md](own-registers.md) measured for part 3b, what each group of its tests showed, and
where the code leaves the note.

## The numbers
**The spike,** the turn in `refused` with one register that reads 0, on the bench machine: no number of the 65 windows
moved, not by one instruction, generated or Rust.

**The 65 windows,** `./x bench` against the numbers before the feature: no window's generated code moves.

| Windows | Rust | Window |
|---|---:|---:|
| `membench-registers-writes` | +3.68 % | +1.48 %, the largest move |
| the seven other `membench-registers` | -0.41 to +0.00 % | -0.15 to +0.00 % |
| the six of `sigbench` | +0.00 to +0.01 % | +0.00 to +0.01 % |
| the 51 others | +0.01 to +0.21 % | +0.00 to +0.03 % |

- `membench-registers-writes` pays one host instruction more per store, 20 in place of 19: a `jmp` in
  `write_at<…, 8, To<51>>`, the word store of the bench port, on its path of SETCLR, which jumps to the path of OUT for
  a store that it held itself before. The cause is `refused`: it answered a constant before, the fault, and now has a
  real result, so each helper tail-calls it, and the helper's layout changes.
- So the note's target, no number moves, held for the spike, whose architecture refused every store. The finished turn
  moves this one window, by 1.48 %.
- One try to get the instruction back, the architecture's answer in a cold function of its own, never inlined, which
  `refused` calls for an address of the range alone: `membench-registers-writes` stayed at 68 315 546, and other layouts
  moved, `sigbench-sampling` by +2.10 % and `membench-registers-timebase` by +1.87 %. The code stays without it.
- The flag's test at each `Ended` exit shows in `sigbench`, whose accesses end runs: at most +0.01 %.
- No stored guest cycle of an existing benchmark changes.

**Host instructions per switch of `irqbench-pendsv-switch`:** 1 966, over the 108 800 switches of the window (3 400
calls of 32), of which 629 are generated code and 1 337 Rust with the engine's stubs. A switch takes 94.6 guest cycles.

| Part, by one callgrind run | Host instructions | Share |
|---|---:|---:|
| generated: the handler | 259 | 13 % |
| generated: the exception block | 122 | 6 % |
| generated: the return block | 105 | 5 % |
| generated: the threads, the calls, the way out, and the copy | 143 | 7 % |
| the choice of the exception due, made twice: at the store and at the ask | 698 | 35 % |
| the way out and the copy's entry in the engine (`Engine::resume`) | 139 | 7 % |
| the run loop and the lookups of blocks | 235 | 12 % |
| the helper, its turn, and `write_own` without the choice | 95 | 5 % |
| the ask without the choice (`Engine::ended`, `Translate::execution`) | 72 | 4 % |
| the entry and exit stubs | 86 | 4 % |
| the rest of Rust | 12 | 1 % |

**The largest block,** 48 `STMDB` of 14 registers, on a chip of one read-write memory:

| | Before | After |
|---|---:|---:|
| the block | 124 800 | 159 808 |
| its stepping version | 127 285 | 162 252 |
| the two with the stubs | 252 736 | 322 752 |

- `CODE_BYTES` is 256 KiB, in place of 128 KiB.
- The arena's `MIN` stays 512 KiB, and the test of the largest block holds the three under three quarters of it
  ([below](#where-the-code-leaves-the-note)).

**The arena's bytes of the ISA tests,** the code placed by the 1 048 translators of the binary: 168 469 032, 5.9 % more
than the 159 128 218 without the end paths.

## The tests
34 tests are new: 30 in `crates/sim-arch-armv8m/tests/exceptions/registers.rs`, three in
`crates/sim-model-cortex-m/tests/unit/registers.rs`, and one in `crates/sim/tests/unit/apart.rs`. Beside them are two
cases of the engine's compile test, and the kernel's entry in the benchmark tests' pattern. Each scenario of
the first file runs to its halt in one run and again cut at every cycle, with the same state, cycles, and memory.

| Group of the note | What it showed |
|---|---|
| the board's answers | the lanes of each narrow load and store of ICSR and the SHPRs; a set and a clear bit toggle; RETTOBASE; VECTPENDING under PRIMASK and in a handler; the SHPRs' bits; an unprivileged access with its BFAR |
| the author's rules | 3 and 8 priority bits; the NMI bits refused whole; twelve addresses with no built register; a frame over SHPR1 and over ICSR is STKERR; the eight unprivileged forms in three modes, their cycles, and UNALIGNED first |
| several transfers | `LDM`, `STM`, `LDRD`, `STRD`, the exclusives, `LDA`, `STL`, `TBB`, and `TBH`; a first word that asks before a second that goes on, and before one that faults |
| on the engine | the entry after a store in a block's middle, at its end, and in an IT block, in one run; on a chip with a model the same, and the access that ends the run still ends it, before and after a store that asked |
| the public API item | the message, at a window over the last word of the space; windows that end and begin at its edges compile |
| the kernel | its verdict with the fast path on and off, and in slices |

**Breakages.** 22 breakages of the code, one at a time, each fail a test. Four of them failed none at first, and got
their tests: a store that asks where nothing is due, a narrow store's bits above its width, RETTOBASE in Thread mode
with an exception active, and an access behind an unprivileged form.

**A frame's store** at these registers is STKERR with the registers unchanged on the board too, by feature 2a's case
`frame` (2026-12-23): what the code does.

## Where the code leaves the note
- **The arena's `MIN` stays 512 KiB,** the human's decision (2026-12-23) on the author's question. At 1 MiB every test
  that asks for an arena of `512 << 10` fails, eleven of the engine's and all of the ISA vectors', and two of them need
  other expected values too. The bound of the largest block's test is three quarters of the smallest arena in place of
  half: a quarter, 128 KiB, stays for a chip's routines, of which the U585's take about 62 KB.
- **The unprivileged forms' test lies in the cold path of their access,** before the call of the engine's access, not
  before the inline test of the chip's memories. No memory holds these addresses, so it decides the same, and an access
  to a memory pays nothing.
- **The state's word of the implemented priority bits holds them in each of its four bytes,** so that a store of an SHPR
  is one mask.

## Left over
- **The choice of the exception due** scans the 30 numbers with a bit test each, twice per switch: 35 % of the kernel's
  host instructions. The scan is feature 3a's and correct. Exit 1, a decision: feature 4 widens the numbers to 511, so
  its note has to choose how to find the pending exception of the highest priority.
- **VECTPENDING under BASEPRI and FAULTMASK, and an unprivileged form,** have no answer of the board yet. The code reads
  no mask for VECTPENDING; feature 2's cases decide. Exit 1.
