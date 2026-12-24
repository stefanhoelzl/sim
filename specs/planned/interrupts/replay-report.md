# Feature 3c: the report

What the author of [own-registers.md](own-registers.md#the-replay-feature-3c) found with part 3c, the replay of the
board's cases: the cases that run and wait, each difference between the board and sim, what the replay alone reaches of
feature 3b's code, and where the code leaves the note.

"2a" is the 29 cases of 243ffa5b0, alone in the repository when the replay was built. "2b" is the 721 cases of
b954b9f79, 2a's among them, which the gate replays.

## The cases
| Waits for | 2a | 2b |
|---|---:|---:|
| nothing: runs | 5 | 130 |
| `nvic` | 6 | 450 |
| `nvic`, `line` | 5 | 5 |
| `nvic`, `sleep` | 0 | 24 |
| `systick` | 6 | 57 |
| `systick`, `sleep` | 2 | 2 |
| `sleep` | 5 | 53 |
| all | 29 | 721 |

- **Every case that runs gives the board's whole outcome,** 5 of 5 and 130 of 130, after the one fix below.
- `every_case_runs_or_waits` prints the row of numbers with `--nocapture`, and holds that each case is in one test,
  once.
- **The time,** the whole binary of 80 tests with 2b, on a loaded machine: 0.3 s under `cargo test`, and 0.5 s under
  coverage with a process per test, the slowest test 0.16 s. The diff read measured about 30 ms of CPU under coverage
  for a test with 12 cases that run.
- **Every case that runs ends at BKPT 0 in privileged Thread mode.** So programs by hand, in the replay's own tests, show
  an outcome's other parts, by the manual: an end in a handler and one with an exception pending (IPSR, RETTOBASE,
  SHCSR), in unprivileged Thread mode, in lockup, and in an IT block with GE set.

## The differences
One, which the note knew: six cases of 2b, `sweep-scb/icsr-unprivileged`, `sweep-scb/shpr1-unprivileged` to
`shpr3-unprivileged`, `unprivileged/thread`, and `unprivileged/handler`.

| | |
|---|---|
| the board | BFAR holds the address of the case's first fault, for example 0xE000_ED04 |
| sim, before | BFAR held the last fault's, 0xE000_ED07 |
| the rule | where BFARVALID is still set by an earlier fault, BFAR takes the new address or keeps the first: IMPLEMENTATION DEFINED [DDI0553 rB.z §B3.12 p.88, RTSCP] |
| wrong | the simulator |
| the fix | both places that write BFAR keep it while BFARVALID is set: `Translate::fault`, and the code of the unprivileged forms at the core's own registers, which the note didn't name |
| its tests | `crates/sim-arch-armv8m/tests/exceptions/fault_address.rs`: loads and stores that the bus, an address without a built register, and an unprivileged form refuse, with BFARVALID set and clear |

No existing test broke. The two points that [feature 3b left open](own-registers-report.md#left-over) agree with the
code as it was: VECTPENDING under BASEPRI and FAULTMASK, by the cases of `due` and `levels`, and the unprivileged forms.

## What the replay alone reaches
By `cargo llvm-cov` over the replay's binary alone, the regions that some case reaches; 2b's figures without the
replay's own tests, whose programs by hand are no case:

| Code | 2a | 2b |
|---|---:|---:|
| `crates/sim-arch-armv8m/src/scs.rs` | 109 of 115 | 111 of 115 |
| the turn, `refused` and `own` in `crates/sim-engine/src/native.rs` | 42 of 51 | 50 of 51 |
| the bus fault of the unprivileged forms, in `crates/sim-arch-armv8m/src/translate/memory.rs` | 0 of 40 | 40 of 40 |

The regions that 2b doesn't reach:

| Region | Reason |
|---|---|
| `scs.rs:65`, no register is built at the address | the board can't record sim's answer: the M33 has registers there that sim doesn't, so a program names the built ones alone |
| `scs.rs:80`, `:107`, and `:147`, a write of 1 to PENDNMISET or PENDNMICLR is refused | the board can't record it: it pends the NMI, where sim refuses the write by decision |
| `native.rs:1282`, a bus fault at an address outside the space | the board can't record it: its MPU fences make such an access a MemManage fault, which ends the record |

2a reaches none of these either, and none of: an unprivileged access refused (`scs.rs:93`, `:105`), and the bus fault
that follows the turn (`native.rs:1281-1285`). 2b's unprivileged cases reach both. No case is missing.

Two limits of the measurement:
- **The replay reads the registers itself** at each end, through `read_own`. So the arms of a load of ICSR and of an
  SHPR count as reached with any case. The cases of 2b load both in their programs; 2a's never load an SHPR.
- **A condition's operand counts once it's evaluated,** not once it decides. So the refusal of a frame's store, the
  word `exception` in `scs::write`, counts as reached, and no case that runs shows it: `frame/svc` waits for `nvic`.
  Feature 3b's tests hold the rule.

## Where the code leaves the note
- **`CortexM::state_mut`, behind the feature `testing`,** sets the start state's R10, R11, and PSP, which the core's reset
  leaves 0, and the other registers with them. The note names only the seam that reads the state. The lead decided it on
  2026-12-24, in place of a prelude in the code window: a prelude changes the image, and the replay must run the bytes
  that the board ran. The replay then compares every register with the start state's.
- **The tests don't bear the groups' names:** the cases are split over 64 tests by their number, so that 2b's files run
  with no change here. A failure names its cases, each with the words that differ.

## Left over
- A narrow store that also writes the register's bits above its width passes the replay: the sweep stores from a register
  without such bits. Feature 3b's tests hold the rule. Exit 3, the board's next record, which takes narrow stores of ICSR
  and of an SHPR from a register with bits above the width.
- The refusal of a frame's store, shown by `frame/svc`: exit 3, feature 4, whose block the case waits for.
- `sleep` as an end, and the line's register on the chip: exit 3, features 5 and 4, which add their blocks to `BUILT`.
  A sleeping core fails its case today, by "no end within 300 ms".
