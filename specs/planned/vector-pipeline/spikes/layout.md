# Spike report: the common layout

Status: a spike's report for [feature 1](../spikes.md), measured on 123f4611a.

## Question
Which addresses are RAM on QEMU's AN505 and on the STM32U585, in which security state; how large the code, data, and
stack windows must be; and a layout of the windows that fits both, or the smallest change that makes one fit.

## What was built
The instrumentation of [the stop spike](stop.md) records, per case, the accesses of Unicorn's trace and the listed
next pcs (`crates/sim-vectors/src/spike.rs`, uncommitted); `scratch/analysis/layout.py` sums them. A guest probe
(`scratch/harness/probe.c`) writes and reads back every word of each candidate range from Secure state.

## The RAM on both
| Range (Non-secure, Secure alias) | AN505 in QEMU 11.1.2 | STM32U585 |
|---|---|---|
| 0x2000_0000, 0x3000_0000 | 32 KB IoTKit SRAM (hw/arm/armsse.c:515-516, hw/arm/mps2-tz.c:1335); the next word faults | SRAM1 to SRAM3, 768 KB (specs/hardware/stm32u585/ref/memory-map.md:14-18) |
| 0x2800_0000, 0x3800_0000 | SSRAM1, 2 MB (hw/arm/mps2-tz.c:217-220) | SRAM4, 16 KB |

So 48 KB are RAM on both: 32 KB at 0x2000_0000 and 16 KB at 0x2800_0000, or their Secure aliases. The AN505's
IDAU makes an address Secure where bit 28 is set (hw/arm/mps2-tz.c:1219-1235). The probe, run by
`qemu-system-arm -M mps2-an505 -kernel scratch/harness/out/probe505.elf -semihosting-config enable=on,target=native`,
reads back every word of 0x3000_0000 to 0x3000_7FFF, 0x3800_0000 to 0x3800_3FFF, and the first 256 bytes of both
Non-secure aliases from Secure state; 0x3000_8000 raises a precise BusFault.

## The windows the plan needs
Over all 64 537 cases of `SPIKE_DIR=$PWD/scratch/spike1 ./x vectors gen --class all --root scratch/spike1/root
--jobs 14` (`uv run --no-project python -I scratch/analysis/layout.py scratch/spike1/steps.txt`):

| Window | Today | Touched | Relative to its anchor |
|---|---|---|---|
| code | 128 KB at 0x1010_0000 | 0x1010_1005 to 0x1011_F001; listed next pcs 0x1010_0000 to 0x1011_FFFE | pc -0xFFD to +0x1007 |
| data | 64 KB at 0x1020_0000 | 0x1020_7250 to 0x1020_8A5E, 6 KB | middle -0xDB0 to +0xA5E |
| stack | 4 KB at 0x1030_0000 | 0x1030_017C to 0x1030_0FEE | SP -0x808 to +0x66A |

The plan puts the pc at eight addresses from 0x1010_2000 to 0x1011_DFFE and its near branch targets at the code
window's ends, so the code window needs all of its 128 KB. The data window needs 8 KB, the stack window its 4 KB.
The plan's far targets (outside the code window) aren't windows' business: [the stop spike](stop.md) counts them.

## A layout that fits
Today's windows don't fit the 48 KB. Two changes make one fit:
- **QEMU's machine `mps2-an521` instead of `mps2-an505`** (no change to the plan). The AN521 is the SSE-200: two
  Cortex-M33s, the second held at reset, and four 32 KB SRAM banks, 128 KB contiguous at 0x2000_0000
  (hw/arm/armsse.c:534-542). Its first core has no FPU and no DSP extension by default (hw/arm/armsse.c:99-100);
  `-global sse-200.CPU0_DSP=on -global sse-200.CPU0_FPU=on` gives it both, as the AN505's has. The probe on
  `-M mps2-an521` reads back all 128 KB at 0x3000_0000 and the 16 KB at 0x3800_0000. With both options,
  `scratch/harness/cmp521.sh` runs every class's cases through the harness on both machines (today's addresses):
  the results of 215 classes are byte-identical, and the other 3 (`cps`, `msr-register`, `undefined`) lock up on
  both (the stop spike's SVC landing). Without the options, GE[0] of xPSR differs already in `add-register`.
  Layout, Secure aliases: code 0x3000_0000 to 0x3001_FFFF, data 0x3800_0000 to 0x3800_2FFF (12 KB, its middle 0x3800_1800), stack 0x3800_3000 to 0x3800_3FFF. The STM32U585
  keeps SRAM1's last 64 KB and SRAM2 and SRAM3 for its harness, the AN521 its SSRAM0 at 0x1000_0000.
- **The plan's code window shrunk to at most 28 KB** (QEMU stays on the AN505): code and stack in the 32 KB, data in
  the 16 KB. Its pcs and its window's-end targets move closer, so the branch offsets the window's ends test shrink from
  about 120 KB to about 20 KB; the far targets keep the large ones.

## The security state: the human's choice
QEMU's AN505 and AN521 run Secure, with the Security Extension. Each choice for the hardware oracle:
- **Secure on both** (the layout above): the STM32U585 needs TZEN = 1, and the windows are at its Secure aliases from
  0x3000_0000. The core then has the Security Extension, as QEMU's has. TZEN is an option bit, set at RDP level 0
  (specs/hardware/cortex-m33/ref/tzen0.md:32).
- **Non-secure on both:** the STM32U585 keeps TZEN = 0, and the windows are at 0x2000_0000 and 0x2800_0000. QEMU's
  harness configures the SAU and the memory protection controllers and enters Non-secure state. The STM32U585 then
  behaves as a Cortex-M33 without the Security Extension (specs/hardware/cortex-m33/ref/tzen0.md:9-13), QEMU's core
  as one with it in Non-secure state: they differ where the Security Extension shows (TT, SG, banked registers,
  SecureFault, the EXC_RETURN values). One gain: with AIRCR.BFHFNMINS 0, FAULTMASK_NS raises the execution priority
  only to 0, so a fault still reaches the Secure HardFault (DDI0553 rB.z §E2.1.128 p.1978-1979). On QEMU, a
  Non-secure case with FAULTMASK 1 returns to a Secure harness without a lockup ([the stop spike](stop.md)'s open
  point).
- **Secure on QEMU, TZEN = 0 on hardware** gives two address sets, which the milestone's one layout excludes.

## Verdict
No layout of today's windows fits the 48 KB that are RAM on both. The smallest change is QEMU's machine `mps2-an521`
with its first core's DSP extension and FPU switched on, and the data window shrunk to 12 KB; the plan keeps its pcs
and targets. The other is a code window of at most
28 KB, a plan change.

## Open points for the human
- The security state: Secure on both (TZEN = 1 on the board), or Non-secure on both (TZEN = 0, QEMU's core in
  Non-secure state).
- The machine: `mps2-an521` with today's plan, or `mps2-an505` with a smaller code window.
