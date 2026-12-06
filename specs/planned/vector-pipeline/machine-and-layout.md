# Feature 2: the machine and the layout

Status: done (gate passed on 9dddb0eaf): QEMU on the AN521 runs Non-secure, Unicorn stays Secure ([the
spike](spikes/non-secure.md)). Milestone: [vector-pipeline](README.md).

## Goal
The ISA vectors run unchanged on QEMU, Unicorn, and later an STM32U585 with TZEN = 0. QEMU moves to `mps2-an521`,
every case runs in Non-secure state on QEMU, and the code, data, and stack windows move to addresses that are RAM on
the AN521 and on the STM32U585 ([the layout spike](spikes/layout.md)). Every vector is regenerated, still in format
A; the three steps are feature 3's. Done when `./x vectors gen --class all` writes every class with the new layout,
`./x vectors conformance` passes on both oracles, the ISA tests pass on the new vectors, and `./x gate` passes.

## The layout
| Window | Address | AN521 in QEMU | STM32U585 |
|---|---|---|---|
| code | `0x2000_0000 + 128K` | the SSE-200's SRAM, four 32 KB banks (hw/arm/armsse.c:534-542) | SRAM1 |
| data | `0x2800_0000 + 12K` | SSRAM1 (hw/arm/mps2-tz.c:217-220) | SRAM4, 16 KB |
| stack | `0x2800_3000 + 4K` | SSRAM1 | SRAM4 |

- `oracle::layout` (crates/sim-vectors/src/oracle.rs:9-34) holds the three windows and, apart, the oracles' own
  area in the AN521's SSRAM0, whose Secure alias at 0x1000_0000 and Non-secure alias at 0x0000_0000 are the same
  bytes, each block passing only the security its memory protection controller's LUT bit gives (hw/misc/tz-mpc.c:445,
  483). Secure blocks from offset 0: the Secure vector table (the reset VTOR, hw/arm/mps2-tz.c:1368), the Secure
  handlers, and the prelude's Secure part. Non-secure blocks above them: the Non-secure vector table, its handlers,
  and the prelude's Non-secure part. The author names the offsets and the LUT bits. `RAM` and `RAM_SIZE` go.
- The plan's anchors keep their offsets within a 4 KiB page: `MIDDLE` and `PAGE_END` (crates/sim-vectors/src/plan/
  case.rs:21-24) move to `DATA + 0x1A58` and `DATA + 0x1FFC`. The touched data span, `DATA + 0x7250` to
  `DATA + 0x8A5E` in [the layout spike](spikes/layout.md), becomes `DATA + 0x1250` to `DATA + 0x2A5E`. `MSP`, `PSP`,
  the pcs, and the targets (plan/values.rs:378-396) keep their offsets from their windows. `rules/reads.rs:186`'s
  base moves into the data window the same way.
- `windows()` (crates/sim-vectors/src/generate.rs:528-535), the memory a case may touch: around the pc within the
  code window, the whole data window, and around R13 within the stack window; today's reaches of ±0x2400 and 0x1100
  would leave the 12 KB and the end of SRAM4 at 0x2800_4000.

## QEMU in Non-secure state
```text
 reset (Secure) ──► the debugger writes the setup ──► prelude, Secure part
                                                             │ BXNS
                                                             ▼
                      case completed, still Non-secure ──► prelude, Non-secure part ──► step
                                    ▲                                                     │
                                    └──────────────── completed ◄─────────────────────────┤
 reset ◄──────────────────────── a fault, or the privilege dropped ◄──────────────────────┘
```
- `Qemu::spawn` (crates/sim-vectors/src/qemu.rs:295-310) starts `-M mps2-an521 -global sse-200.CPU0_DSP=on -global
  sse-200.CPU0_FPU=on`; without the two options GE[0] already differs in `add-register` ([the layout
  spike](spikes/layout.md)).
- After each reset (`Session::reset`, qemu.rs:80-91), Secure, the debugger writes the setup: SAU_CTRL.ALLNS 1, so
  every address the IDAU doesn't make Secure (bit 28 clear) is Non-secure; the LUT bits of the SRAM banks, SSRAM1, and
  SSRAM0's Non-secure blocks; VTOR_NS; AIRCR.BFHFNMINS stays 0, so HardFault and BusFault stay Secure.
- `Session` tracks the security state. The debugger's accesses take the core's current state (QEMU
  target/arm/ptw.c:4115-4122), and a Non-secure access to Secure memory fails (ptw.c:3290-3305); qemu.rs:154-157
  resets only after a fault or a dropped privilege. So after a reset the prelude runs both parts; after a case that
  completed, only its Non-secure part, which the debugger writes at its Non-secure address.
- `Prelude` (oracle.rs:139-181) splits into the Secure part, which ends in the BXNS, and the Non-secure part, which
  sets the special registers and the monitor as today's prelude does; each has its own end, and the run loop
  (qemu.rs:166-188) runs to the end of the part it started.
- The debugger reads the special registers of the current state (target/arm/gdbstub.c:413-416). `classify` reads
  UFSR and MMFSR from CFSR's Non-secure view (0xE002_ED28), BFSR from its Secure view (0xE000_ED28: the Non-secure view
  masks BFSR while BFHFNMINS is 0, hw/intc/armv7m_nvic.c:2350-2356), and HFSR and SFSR Secure.

Neither spike built this path: the layout spike's probe and its comparison ran Secure. The author spikes it first on
the AN521 through the gdbstub: the setup, both prelude parts, one step, a Non-secure fault and a Secure one, and the
step after each (the human, 2026-12-06).

## Unicorn: Non-secure if the spike finds a way, else Secure
Unicorn 2.1.3 has no system control space, so no SAU, and no register for the security state; its core resets Secure
(unicorn-engine-2.1.3 qemu/target/arm/cpu.c:209-210) and has the Security Extension (cpu.c:1484). The spike first
tries to run it Non-secure: a newer Unicorn release, or the security state set through its saved context, either
without `unsafe` in the project's crates. Where one works, both oracles run Non-secure and this section's rest goes.
Otherwise Unicorn stays Secure (the human, 2026-12-06), as follows. It runs only the
prelude's Non-secure part (crates/sim-vectors-unicorn/src/lib.rs:144-150), so it never takes the BXNS and stays
Secure; without an IDAU or an enabled SAU every address is Secure. `uc.rs:79-85` maps the windows and the oracles'
area instead of one RAM, and `in_ram` (lib.rs:187-191) follows. The oracles then differ where the Security Extension
shows: BXNS and BLXNS, MRS and MSR of the `_NS` registers, TT, the banked stack limits. Such a case is a disagreement
unless a ruling of the vector rules (crates/sim-vectors/src/rules/rulings.rs) sets its outcome; the regeneration's
report names each class whose disagreements change.

## Format A's text (public API, word for word)
tests/vectors/README.md:73-76 becomes:

> Fixed context (not stored): Thread mode, Non-secure state on QEMU (Unicorn stays Secure: it has no SAU, so every
> address is Secure to it), the event register set, MSPLIM and PSPLIM 0, no FP context, CCR at reset (`UNALIGN_TRP`
> and `DIV_0_TRP` 0), no MPU regions. Memory map (RAM on QEMU's AN521, Unicorn, and an STM32U585 alike): code window
> `0x2000_0000 + 128K`, data window `0x2800_0000 + 12K`, stack window `0x2800_3000 + 4K`; the oracles' prelude and
> vector tables lie outside them (`sim_vectors::oracle::layout`).

Where the spike runs Unicorn Non-secure, the text reads "Non-secure state" without the parenthesis.

The protected-path line (:16-18) adds "and vector-pipeline feature 2" to the regenerations, and the queue's naming
(:25) adds `<class>-an521.jsonl`, where this regeneration's disagreements go; feature 3 removes the queue.

## What else follows
- The conformance cases (crates/sim-vectors/src/conformance.rs:24-28) follow the layout, and gain a load from an
  unmapped address (`bus_fault`, DDI0553 rB.z) followed by a normal step.
- The ISA tests' memory (crates/sim-isa-armv8m/tests/isa/main.rs:12-16, 41-43, 571-609, `zeros()` included): the
  windows read-write, the code window read-only, the rest unmapped; the format-2 files (`fp_nocp.json`,
  `fp_nocp2.json`), out of the milestone's scope, keep the AN505 map.
- Tests that follow the layout: oracle/tests.rs:51, qemu/tests.rs:222-244, generate/tests.rs:126, :396-433, and
  :449, tests_rows.rs:137.
- `qemu.rs:1` and the crate descriptions name the AN521.

## Risks
- The AN521 has two cores; the second is held at reset ([the layout spike](spikes/layout.md)). The gdbstub may show it
  as a second thread: the session selects the first for every step and register access (`Hg`, `Hc`).
- `system_reset` resets the SAU and the memory protection controllers: the setup runs after every reset.

## Tests that decide "done"
- The spike's report: QEMU's Non-secure path works through the gdbstub, with its cost per case; Unicorn Non-secure,
  or why not.
- The QEMU oracle's unit tests and Unicorn's: a case in each window, the prelude's parts, the reset's setup.
- `./x vectors conformance` on both oracles, the BusFault case included.
- `./x vectors gen --class all` into the tree: per class, the vectors and disagreements before and after; each class
  whose disagreements rise is named with its cause, the Security Extension's where Unicorn stays Secure (the human,
  2026-12-06).
- The ISA tests of `sim-isa-armv8m` on the regenerated vectors, and `./x gate`.
