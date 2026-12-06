# Spike report: Non-secure state on QEMU and Unicorn

Status: a spike's report for [feature 2](../machine-and-layout.md), measured on 8984cf547 with the feature's oracle
changes uncommitted.

## Question
(a) Does QEMU's Non-secure path on `mps2-an521` work through the gdbstub: the setup after reset, both prelude parts,
one step, a Non-secure fault and a Secure one, and the step after each; and what does it cost per case? (b) Can
Unicorn run Non-secure: a newer release, or the security state set through its saved context, without `unsafe` in
the project's crates and without new build dependencies?

## What was built
- **QEMU:** the session of [the note](../machine-and-layout.md#qemu-in-non-secure-state) in
  `crates/sim-vectors/src/qemu.rs`: after each `system_reset` the debugger writes SAU_CTRL.ALLNS, VTOR_NS, and word 0 of
  the LUTs of the memory protection controllers of the SRAM's four banks, SSRAM1, and SSRAM0; the prelude's Secure
  part (MOVW, MOVT, BXNS R8) at 0x1000_0800 enters Non-secure state at the Non-secure part, at 0x0000_1800. The windows
  are those of [the layout spike](layout.md). A debugger script (`scratch/g2.gdb`, `scratch/g3.gdb`, run by the pinned
  `arm-none-eabi-gdb` against `qemu-system-arm -M mps2-an521 -global sse-200.CPU0_DSP=on -global
  sse-200.CPU0_FPU=on -S`) did the same steps by hand and read the banked registers.
- **Unicorn:** the ARM register lists and `v8m_security_lookup` of Unicorn 2.1.3, 2.1.4 (the newest release,
  2025-09-09), and the `dev` branch; a throwaway unit test that runs a BXNS on Unicorn 2.1.3.

## Numbers: QEMU
- The gdbstub shows one thread (`Thread 1.1`): the held second core is in a process of its own, so the session needs
  no `Hg` or `Hc`.
- SSRAM0's memory protection controller reads BLK_CFG 5, so a block is 1 KiB (hw/misc/tz-mpc.c:163-168), not the
  4 KiB first assumed: with the wrong LUT bit, the Non-secure fetches of the prelude read as zero (the controller's
  RAZ/WI, `MOVS r0, r0`) and every conformance case failed silently. With blocks 4 to 7 Non-secure, all pass.
- After the Secure part, the pc is 0x1800 and the Non-secure part's MSR MSP writes `msp_ns`, `msp_s` stays the
  reset's 0x2800_4000.
- A Non-secure fault, UDF: the Secure `HardFault` (IPSR 3, EXC_RETURN 0xFFFF_FFB9, ES 1, S 0), UNDEFINSTR in CFSR's
  Non-secure view (0xE002_ED28 reads 0x1_0000), the Secure view 0. A Secure one, a load from 0x2002_0000 (unmapped):
  the Secure `HardFault`, BFSR 0x82 in the Secure view (0xE000_ED28 reads 0x8200), the Non-secure view 0, BFAR
  0x2002_0000. SVC goes to the Non-secure handler (0x142C, EXC_RETURN 0xFFFF_FFB8). After a reset, the setup, and
  both parts, an ADDS steps as expected in Non-secure state.
- `./x vectors conformance`: 0 failures on both oracles, the UDF, SVC, and privilege cases and their next steps
  included.
- Cost: `./x vectors gen --class C --root <empty dir> --jobs 1` (`scratch/timing.sh`), three rounds interleaved with
  today's tree (AN505, Secure) and with today's tree on `mps2-an521` alone; the fastest of each, load average 12 to
  14 on 16 cores. Each time includes about 0.5 s of `cargo run` and conformance, which the rate leaves out (`bx-bxns`'s
  98 cases subtracted).

| Class (cases) | AN505, Secure | AN521, Secure | AN521, Non-secure |
|---|---|---|---|
| `bx-bxns` (98) | 0.60 s | 0.63 s | 0.64 s |
| `ldr-immediate` (351; 400 with its `again` rows) | 0.96 s | 1.10 s | 1.36 s |
| `add-register` (1 248) | 2.61 s | 3.14 s | 3.36 s |
| `undefined` (1 956, each a fault) | 2.61 s | 2.96 s | 3.71 s |
| `add-register`, cases per second | 572 | 457 | 423 |
| `undefined`, cases per second | 921 | 796 | 605 |

The AN521 alone costs about a fifth per case; the Non-secure path adds the most where a case faults, since each fault
costs a reset, eight writes of the setup, and the Secure part's three steps. On the baseline's 308 cases per second
on one thread (both oracles and the plan), a factor of 1.35 to 1.5 on QEMU's share gives roughly 210 to 230.

## Numbers: Unicorn
- 2.1.4 and `dev` add one ARM register (`UC_ARM_REG_ESR`) over 2.1.3 and none for the security state or the SAU.
- `v8m_security_lookup` is compiled out (`#if 0`) in 2.1.3 (qemu/target/arm/helper.c:10491-10556), 2.1.4, and `dev`:
  every address is Secure. A Non-secure fetch from a Secure address is a SecureFault (helper.c:10765-10769).
- The rust binding's `Context` is an opaque pointer; changing its bytes needs `unsafe`.
- The test: BXNS R1 to 0x2000_0100 on Unicorn 2.1.3 enters Non-secure state, and the fetch there raises Unicorn's
  interrupt 3 (prefetch abort) before the NOP runs.

## Verdict
(a) **QEMU works in Non-secure state** through the gdbstub, as the note states, with one correction: the memory
protection controllers' blocks are 1 KiB. It costs 1.35 to 1.5 times today's time per QEMU case.

(b) **Unicorn stays Secure.** No release has a register for the security state or an SAU, every address is Secure to
it, so even a Non-secure state set through its context (which needs `unsafe`) would fault on its first fetch.
