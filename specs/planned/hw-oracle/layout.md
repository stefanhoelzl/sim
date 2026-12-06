# The new layout, a part of feature 2

Status: agreed by the human (2026-12-06), built by [feature 2](oracle.md) together with the hardware oracle; its
design read's findings are folded in.
Milestone: [hw-oracle](README.md).

## Goal
Every access of every case stays inside the windows, in the STM32U575's SRAM1. Done when the board records every
class with no access outside the windows (the MPU guard of [A case on the board](README.md#a-case-on-the-board)), and
`expected/` has no `-platform` line: the 94 become outcomes.

## Why the 94 `-platform` lines escape
Each one is a load or store with SP as its base whose positive offset runs past the stack window's end, 0x2800_4000,
the end of the U575's SRAM4: an imm12 of 0x800 to 0xFFF (89 lines), or a register offset of 0x101 shifted by 3 (5
lines), for example `ldrb-immediate T2 008`, SP 0x2800_3840 + 0xFFF. MSP and PSP lie 0x840 and 0x984 into a 4 KB
window (crates/sim-vectors/src/plan/case.rs:24-29), and the plan has no rule for SP's headroom: the Offset and
Crossing columns skip SP (plan.rs:312, 318), and `roles()` never moves it (case.rs:217). No other base, no access
across two windows, and no pc-relative load escapes today.

## The layout
| Window | Today | New | U575 |
|---|---|---|---|
| code | `0x2000_0000 + 128K` | `0x2000_0000 + 64K` | SRAM1 |
| data | `0x2800_0000 + 12K` | `0x2001_8000 + 12K` | SRAM1 |
| stack | `0x2800_3000 + 4K` | `0x2001_B000 + 8K` | SRAM1 |

- All three lie in SRAM1 (RM0456 r7 §2.3.2 Figure 4 p.142) and end at 0x2001_D000; the oracle's own area, the runner
  and its vector table, stays at 0x2003_0000 in SRAM2 ([the spikes](spikes.md)).
- The 32 KB gap after the code window keeps an unmapped address right after it for the translator's runner
  (crates/sim-isa-armv8m/tests/isa/main.rs:700-708) and for the MPU guard on the board.
- The code window halves: every pc, target, and pattern address of the plan lies inside it, the last, `TARGETS[2]`,
  at 0x2000_FFFC (plan/values.rs:378-396, format.rs:306); `PCS` keeps its 8 KiB from the window's end.
- The stack window doubles to 8 KB, and MSP and PSP keep their offsets 0x840 and 0x984: below SP 0x840 bytes, above
  it 0x1600 or more. The SP-based accesses the plan generates reach 0xFFF plus 4 bytes above SP and 0x808 below it
  (the plan's `INDEXES` shifted by 3, values.rs:263-275); exception stacking takes 0x20 bytes, since no case sets FPCA.

## Tests that decide "done"
- A new unit test in the style of plan/tests.rs:419-437, over every case of the SP-based load and store encodings:
  SP plus `Plan::added()` and the access size stay inside the stack window. It fails on today's tree.
- The tests that keep pcs, targets, and the `t` pattern inside the code window exist and stay
  (plan/tests.rs:563-583, 763-767; values.rs:513-519).
- The board's MPU guard: no access outside the windows in any class, or `record` fails with the case's id.

## What it changes
- `oracle::layout`'s window constants; its users follow them. The copies that don't follow them change by hand:
  crates/sim-isa-armv8m/tests/isa/main.rs:16-18, 50-55, 461, 468-477, 655-708, and its literals at 1187, 1218, 1223,
  1290, 1298-1314, 1383, 1427-1433; crates/sim-vectors/src/format/tests.rs:157-166; tests/vectors/README.md:41-44,
  92-99.
- Tests the layout breaks, which the lead hands the author (AGENTS.md rule 3): plan/tests.rs:1571-1574 and
  oracle/tests.rs:166-174 fail; isa/main.rs:1171-1175, 1242-1249 and format/files/tests.rs:10-20, 231-263 keep the
  old addresses in their strings. Their hand-worked bytes come again from the README's formula, never from a run.
- Stale comments: oracle.rs:37-53, conformance.rs:29, 298-310, plan/case.rs:26-27.
- The `f<k>` bytes depend on the absolute address (format.rs:300-302), so every load's value changes with the layout.

## Risks
- Branch targets outside the code window (174 `b`, 60 `bl`, 10 `tbb-tbh` outcomes today) are pcs, not accesses: the
  step ends before the fetch, and the MPU faults only an executed fetch, so they stay valid.
- The format-2 files keep the AN505's map (main.rs:56-59, 711) until feature 3.
