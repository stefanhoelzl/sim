# Feature 2: the layout and the plan

Status: agreed by the human (2026-12-06).
Milestone: [hw-oracle](README.md).

## Goal
Every access of every case stays inside the windows, on a layout that is RAM on the STM32U575 and on QEMU's AN521
alike. Done when `./x vectors gen` with Unicorn and QEMU gives no `-platform` line, Unicorn's access lists hold no
address outside the windows, and every other expected outcome is the one today's files give, but for its addresses.

## Why the 94 `-platform` lines escape
Each one is a load or store with SP as its base whose positive offset runs past the stack window's end, 0x2800_4000,
the end of the U575's SRAM4: an imm12 of 0x800 to 0xFFF (89 lines), or a register offset of 0x101 shifted by 3 (5
lines), for example `ldrb-immediate T2 008`, SP 0x2800_3840 + 0xFFF. MSP and PSP lie 0x840 and 0x984 into a 4 KB
window (crates/sim-vectors/src/plan/case.rs:24-29), and the plan has no rule for SP's headroom: the Offset and
Crossing columns skip SP (plan.rs:316-318), and `roles()` never moves it (case.rs:217). No other base, no access
across two windows, and no pc-relative load escapes today.

## The layout
| Window | Today | Proposed | U575 | AN521 (QEMU) |
|---|---|---|---|---|
| code | `0x2000_0000 + 128K` | `0x2000_0000 + 64K` | SRAM1 | SSE-200 SRAM, banks 0 and 1 |
| data | `0x2800_0000 + 12K` | `0x2001_8000 + 12K` | SRAM1 | bank 3 |
| stack | `0x2800_3000 + 4K` | `0x2001_B000 + 8K` | SRAM1 | bank 3 |

- All three lie in the 128 KB that are RAM on both (qemu-11.1.2 hw/arm/armsse.c:534-542; RM0456 r7 §2.3.2 Figure 4
  p.142), so both emulators keep running until feature 3 replaces them. The windows end at 0x2001_D000; the hardware
  oracle's own area stays at 0x2003_0000 in SRAM2 ([the spikes](spikes.md)).
- The 32 KB gap after the code window keeps an unmapped address right after it for the translator's runner and
  Unicorn (crates/sim-vectors/src/conformance.rs:300-313, crates/sim-isa-armv8m/tests/isa/main.rs:700-708).
- The code window halves: every pc, target, and pattern address of the plan lies below 0x2000_E000
  (plan/values.rs:378-396, format.rs:306); `PCS` keeps its 8 KiB from the window's end.
- The stack window doubles to 8 KB, and MSP and PSP keep their offsets 0x840 and 0x984: below SP 0x840 bytes, above
  it 0x1600 or more. The farthest SP-based access the T32 encodings reach above SP is imm12 0xFFF plus 4 bytes, and
  below it a register offset of −0x808 (the plan's `INDEXES` shifted by 3, values.rs:263-275) or exception stacking
  of 0x68 bytes.
- QEMU's setup: the SRAM's four banks are Non-secure already (crates/sim-vectors/src/qemu.rs:50-53); SSRAM1's LUT
  and `SEC_RESP` go, since no window lies there.

## Tests that decide "done"
- Oracle tests: Unicorn's access lists of every class lie inside the windows, and `expected/` has no `-platform`
  line; every other expected outcome is today's but for its addresses, which `expect`'s disagreements show.
- Unit tests (sim-vectors): the plan's SP headroom, MSP and PSP minus the farthest reach below and plus the farthest
  reach above inside the stack window; every value of `PCS`, `TARGETS`, and the `t` pattern inside the code window.
- The ISA tests of `sim-isa-armv8m` pass on the regenerated vectors.

## Public API
The vector files' format (tests/vectors/README.md, "Fixed context"), for the human word for word:
> Memory map (RAM on QEMU's AN521, Unicorn, and an STM32U575 alike): code window `0x2000_0000 + 64K`, data window
> `0x2001_8000 + 12K`, stack window `0x2001_B000 + 8K`; the oracles' prelude and vector tables lie outside them
> (`sim_vectors::oracle::layout`).

and in the `t` pattern, `0x2000_4000` stays (CODE + 0x4000). "MSP and PSP: multiples of 4 in the stack window" stays.

## What it changes and deletes
- `oracle::layout`'s window constants; its users follow them. The copies that don't follow them change by hand:
  crates/sim-isa-armv8m/tests/isa/main.rs:16-18, 50-55, 461, 468-477, 655-708, and its literals at 1187, 1218, 1223,
  1290, 1298-1314, 1383, 1427-1433; crates/sim-vectors/src/format/tests.rs:157-166; tests/vectors/README.md:41-44,
  92-99.
- `layout::SSRAM1_LUT` and its two setup writes (qemu.rs:56-57).
- Every inputs, results, expected, and disagreements file is regenerated with Unicorn and QEMU.

## Risks
- QEMU's SRAM continues past the stack window to 0x2002_0000, so an escape reads RAM there instead of faulting; only
  Unicorn's access lists show it, which the oracle test reads.
- Branch targets outside the code window (174 `b`, 60 `bl`, 10 `tbb-tbh` outcomes today) are pcs, not accesses: the
  step ends before the fetch. On the board the MPU faults only an executed fetch, so they stay valid.
- The format-2 files keep the AN505's map (main.rs:56-59, 711) until feature 4.
