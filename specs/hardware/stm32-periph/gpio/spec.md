# GPIO requirements

Model: `sim_periph_stm32::gpio::Gpio`
Sources: RM0456 Rev 7 ch. 13 (pp.622-642) plus §2.3.2 Table 6 (p.147); SVD `CMSIS/SVD/STM32U585.svd` (Keil
STM32U5xx_DFP 3.2.0; GPIOD..GPIOG derivedFrom GPIOC); ES0499 Rev 12; DS13086 Rev 10 (pinout); STM32CubeU5 HAL
d88042d (`stm32u5xx_hal_gpio.c`) as second opinion
Instances: GPIOA..GPIOI. GPIOJ does not exist on the U585 (Table 6 p.147) and is excluded.
Read first: [pin interface](../../../../legacy/docs/reference/interfaces/pin.md),
[timing convention](../../stm32u585/ref/timing-convention.md),
[USART decisions](../usart/decisions.md) (policies P2, P5, and P8), [RCC requirements](../rcc/spec.md) (status words
and tags)

The GPIO ports drive the pins of the machine and read their levels back. What the bench needs is real:
`stm32_gpio_uart_init` does one GPIOA MODER read-modify-write (PA5 to output, 0xABFF_FFFF → 0xABFF_F7FF); S2 writes
`BSRR = 1<<5`, `BSRR = 1<<21`, `ODR = i & (1<<5)`; S3-timdma lets GPDMA1 write BSRR words; IDR follows the pins.
All other registers are storage. This spec leaves out electrical behavior (speed, slew, drive strength, HSLV
voltage, Fm+, 5 V tolerance); oscillator and RTC domain pin overrides (§13.3.13-14); PH3/BOOT0 (§13.3.15); OPAMP
pins (§13.3.17); I/O compensation (§13.3.21); LPGPIO1; and pin contention reporting (a net behavior of pin.md, not
of the GPIO). Decisions (RM over SVD, port names) are in [decisions.md](decisions.md), conflicts in
[conflicts.md](conflicts.md), and the planners' extractions in
`archive/extractions/gpio/` at `922dd838`.

```text
 bus write ──► MODER, OTYPER, PUPDR, ODR, BSRR, BRR ──► drive at t_w + 1 c ──► pin_drive[y] ──┐
                                                                                             ▼
 bus read  ◄── IDR ◄─────────────────────────────────────── pin_level[y] (Resolved) ◄──── pin net
```

## Terms
- `c`: one cycle of the port's clock line (`gpioa_hclk` for GPIOA; 250 ns at reset clocks).
- `t_w`: the write instant.
- Status words and tags: as in [RCC requirements](../rcc/spec.md).
- Pin model: each pin has one drive output and one resolved-level input with the vocabulary of
  [pin.md](../../../../legacy/docs/reference/interfaces/pin.md) (`Drive::Strong/Weak/Released`,
  `Resolved.digital: DigitalLevel`); reading a non-clean level returns the last clean level plus a trace warning
  (pin.md [Resolution](../../../../legacy/docs/reference/interfaces/pin.md#resolution)). Port names: [decisions.md](decisions.md).
- TrustZone: TZEN = 0 in v1.

## Ports
The ports are in [decisions.md](decisions.md) "Ports". Each input takes a change of its source as the
[input sampling](../README.md#input-sampling) rule says:

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `clock` | polled (clock) | GPIO-006-clock-timing, RCC-054-board-clock-wiring | none |
| `reset` | framework-sampled, root clock, `k = 1` | model decision ([input sampling](../README.md#input-sampling)); GPIO-015-reset-input | later by 1 ps: the reset instant `t_r` (the registers and the reset drives) is 1 ps after the line asserts. `gpio_015_reset_input` reads after the release, and its pin part waits on the pin kinds: unchanged. |
| `pin_level[y]` (the pin's polled level) | polled | GPIO-046-idr-pin-level, GPIO-047-idr-sampling-delay: an `IDR` read takes the pin's level at the read instant; a read in a change's own instant comes before that instant's commit, where the wire resolves, so it shows the old level [RM0456 r7 §13.3.9 p.627] | none |

## Instances, layout, access

## GPIO-001-port-windows Port register windows
Status: in (v1)
The GPIO ports A..I shall be at 0x4202_0000 + 0x400 × n (n = 0..8), 1 KB each, with secure aliases at base +
0x1000_0000.
Cite: [RM0456 r7 §2.3.2 Table 6 p.147]  SVD: GPIOA..GPIOI, SEC_GPIOx baseAddress  Src: A-001, B-001 agreed.

## GPIO-002-register-offsets Register offsets
Status: in (v1)
Each port shall place its registers at MODER 0x00, OTYPER 0x04, OSPEEDR 0x08, PUPDR 0x0C, IDR 0x10, ODR 0x14, BSRR 0x18,
LCKR 0x1C, AFRL 0x20, AFRH 0x24, BRR 0x28, HSLVR 0x2C and SECCFGR 0x30, with the SVD field layout.
Cite: [RM0456 r7 §13.4.14 Table 129 pp.641-642; §13.4.1-§13.4.13 headers]  SVD: GPIOx.* addressOffset  Src: A-002,
B-002 agreed.

## GPIO-003-access-widths Word, half-word and byte accesses
Status: in (v1)
The GPIO shall accept word, half-word and byte accesses to every register; a sub-word write shall act only on the
addressed byte lanes (for BSRR: byte 0x18 = BS7..0, 0x19 = BS15..8, 0x1A = BR7..0, 0x1B = BR15..8).
Cite: [RM0456 r7 §13.3 p.623 ("accessed as 32-bit words, half-words, or bytes"); §13.4 p.633; §13.4.7 p.636]
Src: A-021, B-003, B-038 agreed. Policy P8.

## GPIO-004-reserved-bits Reserved bits read zero
Status: in (v1)
The GPIO shall read reserved bits as 0 and ignore writes to them: bits 31:16 of OTYPER, IDR, ODR, BRR, HSLVR and
SECCFGR, bits 31:17 of LCKR, and on port I every bit of pins 8..15 (decisions.md D-GPIO-3).
Cite: [RM0456 r7 §13.4.2 p.634, §13.4.5 p.635, §13.4.6 p.636, §13.4.8 p.637, §13.4.11 p.639, §13.4.12 p.640, §13.4.13
p.641; §13.4 note p.633 ("If not present, consider the associated bits as reserved")]  SVD: field widths  Src: A-020,
B-004 agreed; port I pins resolved (CONFLICT-GPIO-08). Policy P2.

## GPIO-005-access-privilege Access privilege irrelevant
Status: in (v1)
Privileged and unprivileged, secure and non-secure accesses shall all read and write the GPIO registers.
Cite: [RM0456 r7 §13.3.19 p.631 ("All GPIO registers can be read and written by privileged and unprivileged accesses,
whatever the security state")]  Src: A-022 one-sided. (TZEN = 1 pin security: GPIO-067-secure-pin-access, stub.)

## GPIO-006-clock-timing Timing in clock cycles
Status: in (v1)
The GPIO shall time its register-driven pin changes and its input sampling in cycles of its clock input, the AHB2 clock
line of its port from the RCC (`gpioa_hclk` for GPIOA).
Cite: [RM0456 r7 §13.3.9 p.627 ("sampled into the input data register every AHB clock cycle"); §13.2 p.622]
Src: A-003, B-045 (timing base) agreed.

## Reset

## GPIO-010-moder-reset MODER reset values
Status: in (v1)
On reset, MODER shall read 0xABFF_FFFF on port A, 0xFFFF_FEBF on port B, 0xFFFF_FFFF on ports C..H and 0x0000_FFFF on
port I (U575/585 value; the SVD gives 0xFFFF_FFFF for port I).
Cite: [RM0456 r7 §13.4.1 p.633; §13.3.1 p.624 (debug pins in AF after reset)]  SVD: GPIOI 0xFFFFFFFF (decisions.md
D-GPIO-1)  Src: A-004..A-007, B-010 agreed.

## GPIO-011-ospeedr-reset OSPEEDR reset values
Status: in (v1)
On reset, OSPEEDR shall read 0x0C00_0000 on port A, 0x0000_00C0 on port B and 0 on the other ports.
Cite: [RM0456 r7 §13.4.3 p.634]  SVD: agree  Src: A-009, B-011 agreed.

## GPIO-012-pupdr-reset PUPDR reset values
Status: in (v1)
On reset, PUPDR shall read 0x6400_0000 on port A, 0x0000_0100 on port B and 0 on the other ports.
Cite: [RM0456 r7 §13.4.4 p.635; §13.3.1 p.624]  SVD: agree  Src: A-010, B-012 agreed.

## GPIO-013-other-reset-zero Other registers reset to zero
Status: in (v1)
On reset, OTYPER, ODR, LCKR, AFRL, AFRH and HSLVR of every port shall read 0.
Cite: [RM0456 r7 §13.4.2 p.634, §13.4.6 p.636, §13.4.8 p.637, §13.4.9 p.638, §13.4.10 p.638, §13.4.12 p.640]  SVD: 0
Src: A-008, A-011, B-013 agreed.

## GPIO-014-seccfgr-tzen0 SECCFGR with TZEN 0
Status: in (v1)
While TZEN = 0, SECCFGR shall read 0 and ignore bus writes.
Cite: [RM0456 r7 §13.4.13 p.641 ("When the system is not secure (TZEN = 0), this register is RAZ/WI")]  SVD: reset
0x0000FFFF (decisions.md D-GPIO-2)  Src: A-012, B-015 agreed.

## GPIO-015-reset-input Reset input restores registers
Status: in (v1)
When the port's reset input is asserted at `t_r`, the GPIO shall return every register to its reset value; its pin
drives shall follow the reset values from `t_r` itself (GPIO-041-push-pull-drive..GPIO-048-idr-idle-value). The reset reaction replaces the whole model
state (`*self = Self::new()`, builder-and-ports.md "Power and reset"), including the applied drive state, so there is
no 1 c lag as after a register write (GPIO-042-drive-timing); at power-on the reset drives are the initial outputs at t = 0.
Cite: [RM0456 r7 §13.3.6 p.626 ("until the next MCU reset or peripheral reset"); §11.3.2 p.484]  Src: B-050
one-sided (A uses `sys_reset()` in its harness). v1 wiring: system reset; the RCC peripheral reset (GPIOARST) is
RCC-077-rstr-assert (stub).

## Configuration registers (storage)

## GPIO-020-moder-storage MODER two bits per pin
Status: in (v1)
MODER shall hold two read/write bits per pin (00 input, 01 output, 10 alternate function, 11 analog); a
read-modify-write of one field shall leave the other fields unchanged.
Cite: [RM0456 r7 §13.4.1 p.633]  SVD: MODE0..15  Src: A-014, B-020 agreed. Bench: 0xABFF_FFFF → 0xABFF_F7FF.

## GPIO-021-otyper-storage OTYPER storage
Status: in (v1)
OTYPER bits 15:0 shall be read/write (0 push-pull, 1 open-drain).
Cite: [RM0456 r7 §13.4.2 p.634]  Src: A-015, B-021 agreed.

## GPIO-022-ospeedr-storage OSPEEDR storage
Status: in (v1)
OSPEEDR shall be 32 bits of read/write storage without effect on the pin drive.
Cite: [RM0456 r7 §13.4.3 p.634; docs/reference/interfaces/pin.md "Not modeled: output speed"]  Src: A-016, B-022 agreed.

## GPIO-023-pupdr-storage PUPDR storage
Status: in (v1)
PUPDR shall hold two read/write bits per pin (00 none, 01 pull-up, 10 pull-down); the reserved code 11 shall be stored
as written; its pin effect is no pull (GPIO-045-pull-drive; CONFLICT-GPIO-09, decision 2026-10-20).
Cite: [RM0456 r7 §13.4.4 p.635]  SVD: PUPD0..15 read-write  Src: A-017, B-023 agreed on storage.

## GPIO-024-afr-storage AFRL and AFRH storage
Status: in (v1)
AFRL (AFSEL0..7) and AFRH (AFSEL8..15) shall be 32 bits each of read/write storage, 4 bits per pin.
Cite: [RM0456 r7 §13.4.9 p.638, §13.4.10 pp.638-639]  Src: A-018, B-024, B-025 agreed.

## GPIO-025-hslvr-storage HSLVR storage
Status: in (v1)
HSLVR bits 15:0 shall be read/write storage without effect on the pin drive.
Cite: [RM0456 r7 §13.4.12 p.640; §13.3.20 p.631]  Src: A-019, B-026 agreed. The option-byte condition of §13.3.20
("can be set only when the corresponding option bit is activated") is not modeled (option bytes are not in v1).

## Data registers

## GPIO-030-odr-readback ODR readback
Status: in (v1)
ODR bits 15:0 shall be read/write, and a read shall return the value last written to each bit, by ODR, BSRR or BRR.
Cite: [RM0456 r7 §13.4.6 p.636; §13.3.10 p.628]  Src: A-023, B-030 agreed.

## GPIO-031-bsrr-set BSRR set bits
Status: in (v1)
When BSRR bit y (BSy, y = 0..15) is written 1, the GPIO shall set ODR bit y.
Cite: [RM0456 r7 §13.3.5 p.626; §13.4.7 p.636]  Src: A-024, B-031 agreed. Bench: `BSRR = 1<<5`.

## GPIO-032-bsrr-reset BSRR reset bits
Status: in (v1)
When BSRR bit 16 + y (BRy) is written 1, the GPIO shall clear ODR bit y.
Cite: [RM0456 r7 §13.3.5 p.626; §13.4.7 p.636]  Src: A-025, B-032 agreed. Bench: `BSRR = 1<<21`.

## GPIO-033-bsrr-set-wins BSRR set wins over reset
Status: in (v1)
When one BSRR write sets both BSy and BRy, ODR bit y shall be set.
Cite: [RM0456 r7 §13.4.7 p.636 ("BSy has priority")]  Src: A-026, B-033 agreed.

## GPIO-034-bsrr-zero-no-effect BSRR zero bits no effect
Status: in (v1)
BSRR bits written 0 shall leave the corresponding ODR bits unchanged.
Cite: [RM0456 r7 §13.3.5 p.626]  Src: A-027, B-034 agreed.

## GPIO-035-bsrr-no-odr-lock BSRR does not lock ODR
Status: in (v1)
A BSRR write shall not lock ODR: a later ODR write shall change those bits.
Cite: [RM0456 r7 §13.3.5 p.626 ("one-shot effect that does not lock the GPIOx_ODR bits")]  Src: A-027, B-035 agreed.

## GPIO-036-bsrr-brr-read-zero BSRR and BRR read zero
Status: in (v1)
BSRR and BRR shall read 0.
Cite: [RM0456 r7 §13.4.7 p.636 ("A read to these bits returns the value 0x0000"); §13.4.11 p.639]  SVD: write-only
Src: A-028, A-029, B-005 agreed.

## GPIO-037-brr-clear BRR clear bits
Status: in (v1)
When BRR bit y is written 1, the GPIO shall clear ODR bit y; BRR bits 31:16 shall have no effect.
Cite: [RM0456 r7 §13.4.11 p.639]  Src: A-029, B-036 agreed.

## GPIO-038-odr-all-modes ODR writes in every pin mode
Status: in (v1)
`derived:` ODR, BSRR and BRR writes shall change ODR in every pin mode, including input and analog.
Cite: [RM0456 r7 §13.3.5 p.626, §13.4.6 p.636 (no mode condition)]  Src: B-037 one-sided.

## GPIO-039-dma-writes Non-CPU master writes
Status: in (v1)
A write by a bus master other than the CPU (GPDMA1) to BSRR, BRR or ODR shall have the same effect as a CPU write.
Cite: [RM0456 r7 §13.3.5 p.626 ("modified in a single atomic AHB write access"); bench S3-timdma]  Src: A-030
one-sided.

## GPIO-040-idr-read-only IDR read-only
Status: in (v1)
IDR shall be read-only: bus writes to it shall have no effect.
Cite: [RM0456 r7 §13.4.5 p.635]  SVD: IDR read-only  Src: A-039, B-006 agreed.

## Pins

## GPIO-041-push-pull-drive Push-pull output drive
Status: in (v1)
While MODER[y] = 01 and OTYPER[y] = 0, the GPIO shall drive pin y `Strong(High)` while ODy = 1 and `Strong(Low)` while
ODy = 0.
Cite: [RM0456 r7 §13.3.10 p.627 (push-pull: 0 activates the N-MOS, 1 the P-MOS)]  Src: A-031, B-040 agreed.

## GPIO-042-drive-timing Drive change timing
Status: in (v1)
When a write at `t_w` changes what the port drives on a pin (MODER, OTYPER, PUPDR, ODR, BSRR or BRR), the new drive
shall appear at `t_w` + 1 c and not before; two writes 2 c apart give two drive changes 2 c apart.
Cite: [timing convention item 1; RM0456 r7 §13.2 p.622 ("fast toggle capable of changing every two clock cycles")]
Src: A-032, A-033, B-045 agreed.

## GPIO-043-open-drain-drive Open-drain output drive
Status: in (v1)
While MODER[y] = 01 and OTYPER[y] = 1, the GPIO shall drive pin y `Strong(Low)` while ODy = 0 and shall not drive it
strongly while ODy = 1 (pull per GPIO-045-pull-drive, else `Released`).
Cite: [RM0456 r7 §13.3.10 p.627 ("Open-drain mode: a 0 in the output register activates the N-MOS whereas a 1 in the
output register leaves the port in Hi-Z")]
Src: B-041, A-034 resolved (CONFLICT-GPIO-02: A tagged stub).

## GPIO-044-no-drive-non-output No drive in non-output modes
Status: in (v1)
While MODER[y] is 00 (input), 11 (analog) or 10 (alternate function), the GPIO shall not drive ODy onto pin y: no
`Strong` drive from the port (pull per GPIO-045-pull-drive, else `Released`). The peripheral drive in AF mode is GPIO-060-alternate-output (stub).
Cite: [RM0456 r7 §13.3.9 p.627 ("The output buffer is disabled"); §13.3.12 p.629; §13.3.11 p.628 (AF: output buffer
driven by the peripheral)]  Src: B-042, B-043, A-035 resolved (CONFLICT-GPIO-02).

## GPIO-045-pull-drive Pull-up and pull-down drive
Status: in (v1)
While the port does not drive pin y strongly, PUPDR[y] = 01 shall drive `Weak(High)`, 10 `Weak(Low)` and 00
`Released`; in analog mode the pull-up is disabled (01 gives `Released`), the pull-down still applies. The reserved code
11 shall act as no pull (`Released`) in every mode (CONFLICT-GPIO-09: UNCLEAR, the RM only says "Reserved";
orchestrator decision 2026-10-20).
Cite: [RM0456 r7 §13.3.1 p.624; §13.3.9 p.627; §13.3.12 p.629 ("The weak pull-up resistors are disabled by hardware.
The weak pull-down is configurable")]  Src: B-043, A-040 resolved (CONFLICT-GPIO-02). Code 11: CONFLICT-GPIO-09 (decided).

## GPIO-046-idr-pin-level IDR reads resolved pin level
Status: in (v1)
While MODER[y] is 00, 01 or 10, IDR bit y shall read the resolved digital level of pin y; while MODER[y] = 11 it shall
read 0 whatever the pin. While MODER[y] is not 11, if the resolved level is not clean (floating, undefined,
contention), the bit shall read the last clean level (initially low) and the GPIO shall emit a trace warning for that
read; while MODER[y] = 11 the GPIO shall emit no warning for pin y, since it samples no level of the pin. A sub-word
read of IDR shall emit the warning only for the pins whose bits lie in the byte lanes it reads (GPIO-003-access-widths,
policy P8).
Cite: [RM0456 r7 §13.3.9 p.627, §13.3.10 p.628, §13.3.11 p.628 (input, output and AF modes sample the pin); §13.3.12
p.629 ("The Schmitt trigger input is deactivated ... The output of the Schmitt trigger is forced to a constant value
(0)"; "Read access to the input data register gets the value 0"); docs/reference/interfaces/pin.md "Resolution";
lanes: [USART decisions](../usart/decisions.md) P8, [decisions.md](decisions.md) D-GPIO-7]
Src: A-036, A-037, A-038, B-044 agreed; non-clean read: B OPEN-G1, A-040 resolved by pin.md (CONFLICT-GPIO-10);
warning clause restated (D-GPIO-7).

## GPIO-047-idr-sampling-delay IDR sampling delay
Status: in (v1)
When the resolved level of pin y changes at `t_e`, a read of IDR at `t_e` + 1 c or later shall show the new level; a
read before `t_e`, or in the instant of the change at `t_e` itself, shall show the old one (OPEN-T-GPIO-1, decided
2026-10-20: value changes commit at the end of the instant; the bus read runs in the instant's single pass, and the
pin net resolves the change in the commit after it).
Cite: [RM0456 r7 §13.3.9 p.627 ("sampled into the input data register every AHB clock cycle");
[instants](../../../../legacy/specs/architecture/instants.md#concepts) "Single pass", "Commit";
[pin nets](../../../../legacy/specs/architecture/instants.md#pin-nets)]
Src: A-037 (bound 2 c), B-047 (bound 1 c) resolved (CONFLICT-GPIO-03); same-instant read decided (OPEN-T-GPIO-1).

## GPIO-048-idr-idle-value IDR value with nothing connected
Status: in (v1)  Conflicts: CONFLICT-GPIO-04  Test: `gpio_048_idr_after_reset` (tests/gpio/pins.rs)
`derived:` with nothing connected after reset, IDR shall read 0x0000_A000 on port A (PA15, PA13 pulled up, PA14 pulled
down, other pins analog) and bit 4 = 1 on port B (PB4 pulled up; PB3 has no pull and floats: last clean level 0 and a
warning); 0 on ports C..I. A pin that no external party drives resolves the port's own drive alone (D-GPIO-4).
Premise: GPIO-010-moder-reset, GPIO-012-pupdr-reset, GPIO-045-pull-drive, GPIO-046-idr-pin-level.
Cite: [RM0456 r7 §13.4.5 p.635 ("0x0000 XXXX"); §13.3.1 p.624 (debug pins: PA15, PA13, PB4 pull-up, PA14 pull-down,
"PB3: JTDO/TRACESWO in floating state"); §13.4.1 p.633 (MODER 0xABFF FFFF, 0xFFFF FEBF); §13.4.4 p.635 (PUPDR
0x6400 0000, 0x0000 0100); §13.3.12 p.629 (analog reads 0)]
SVD: IDR resetValue 0 (decisions.md D-GPIO-4)  Src: B-014, A-013 resolved (CONFLICT-GPIO-04: A tagged stub).

## Stub behavior (v1: stub)

## GPIO-060-alternate-output Alternate function output
Status: stub (v1)
While MODER[y] = 10, the pin shall be driven by the output of the peripheral selected by AFSELy (push-pull or open-drain
per OTYPER), routed by the framework (specs/architecture/external-interfaces.md §3b).
Cite: [RM0456 r7 §13.3.2 p.625, §13.3.7 p.626, §13.3.11 p.628; AF map: DS13086 r10]  Src: A-045, B-048 agreed.

## GPIO-061-alternate-input Alternate function input
Status: stub (v1)
While MODER[y] = 10, the resolved pin level shall be delivered to the peripheral input selected by AFSELy.
Cite: [RM0456 r7 §13.3.11 p.628]  Src: B-049, A-045 agreed.

## GPIO-062-lock-sequence LCKR lock sequence
Status: stub (v1)
When LCKR is written LCKK = 1 | LCK, then LCKK = 0 | LCK, then LCKK = 1 | LCK (same LCK, word accesses), followed by a
read, LCKK shall read 1.
Cite: [RM0456 r7 §13.3.6 p.626; §13.4.8 p.637]  Src: A-043, B-060 agreed.

## GPIO-063-lock-persists Lock persists until reset
Status: stub (v1)
After a successful lock sequence LCKR shall keep LCKK = 1 and its LCK bits until the next reset.
Cite: [RM0456 r7 §13.4.8 bit 16 p.637]  Src: B-061, A-043 agreed.

## GPIO-064-locked-writes Writes ignored for locked pins
Status: stub (v1)
While locked, writes to the bits of pins with LCKy = 1 in MODER, OTYPER, OSPEEDR, PUPDR, AFRL, AFRH and HSLVR shall be
ignored.
Cite: [RM0456 r7 §13.3.6 p.626 ("The frozen registers are GPIOx_MODER, ..., and GPIOx_HSLVR"); §13.4.8 p.637]
Src: A-044, B-062 resolved (CONFLICT-GPIO-05: HSLVR included).

## GPIO-065-lock-abort Lock sequence abort
Status: stub (v1)
If LCK[15:0] changes during the sequence, or a step is not a word access, the lock shall abort (LCKK stays 0).
Cite: [RM0456 r7 §13.3.6 p.626 (word access); §13.4.8 p.637 ("Any error in the lock sequence aborts the lock")]
Src: B-063, A-043 agreed.

## GPIO-066-seccfgr-tzen1 SECCFGR with TZEN 1
Status: stub (v1)
While TZEN = 1, SECCFGR shall reset to 0x0000_FFFF on ports A..H and 0x0000_00FF on port I, and accept only secure
writes.
Cite: [RM0456 r7 §13.4.13 p.641; §13.3.18 pp.630-631]  SVD: 0x0000FFFF all ports (D-GPIO-2)  Src: B-016 one-sided.

## GPIO-067-secure-pin-access Non-secure access to secure pins
Status: stub (v1)
While TZEN = 1 and SECCFGR.SECy = 1, non-secure accesses to pin y's bits in MODER, OTYPER, OSPEEDR, PUPDR, IDR, ODR,
BSRR, LCKR, BRR, AFRL, AFRH and HSLVR shall read 0 and be ignored, without a bus error.
Cite: [RM0456 r7 §13.3.18 pp.630-631 Table 128]  Src: B-070 one-sided.

## GPIO-068-analog-exti-input Analog mode EXTI input
Status: stub (v1)
While MODER[y] = 11, the digital input of pin y towards the EXTI shall be 0 (Schmitt trigger off).
Cite: [RM0456 r7 §13.3.8 p.627 (not in analog mode); §13.3.12 p.629 ("The output of the Schmitt trigger is forced to a
constant value (0)")]  Src: A-046 resolved (CONFLICT-GPIO-06: B excluded EXTI).

## Errata
See [errata.md](errata.md) (ES0499 r12): 0 reflected, all excluded with a reason.

## HAL and bench flag sequences
Every step of these flows is checked and covered by a requirement.

| Flow | Steps | Requirements |
|---|---|---|
| bench `stm32_gpio_uart_init` | MODER RMW (word) | 010, 020, (RCC-054-board-clock-wiring clock on) |
| bench S2 loop | BSRR set, BSRR clear, ODR write | 030, 031, 032, 041, 042 |
| bench S3-timdma | GPDMA1 writes BSRR words | 039, 031, 032 |
| `HAL_GPIO_Init` | AFR RMW, MODER RMW, OSPEEDR, OTYPER, PUPDR RMW | 020..024 |
| `HAL_GPIO_WritePin` / `TogglePin` | BSRR = pin / pin<<16; read ODR then BSRR | 030..033 |
| `HAL_GPIO_ReadPin` | IDR & pin | 046, 047 |
| `HAL_GPIO_LockPin` | LCKR ×3, read, read LCKK | 062, 063, 065 (stub) |
| `HAL_GPIO_DeInit` | MODER = analog, AFR/OSPEEDR/OTYPER/PUPDR cleared | 020..024 |
The HAL header calls pins "input floating" after reset; RM §13.4.1 and the SVD say analog: the RM wins.
USART1 TX (PA9) is never set to AF7 by the bench, so once the planned
[pin multiplexing](../../../../legacy/specs/planned/external-interfaces.md#pin-multiplexing) is built, its frames are dropped
with a trace entry; it is not built, and no scenario result depends on them.

## Open items for promotion
Stub requirements only.

- OPEN-GPIO-S1 re-lock after a successful lock (HAL calls LockPin per pin): RM says locked until reset (rec.: further
  LCKR writes ignored).

## ID mapping
Planner IDs (A, B) → reconciled IDs.

A: 001→001, 002→002, 003→006, 004..007→010, 008→013, 009→011, 010→012, 011→013+036, 012→014, 013→048, 014→020, 015→021,
016→022, 017→023, 018→024, 019→025, 020→004, 021→003, 022→005, 023→030, 024→031, 025→032, 026→033, 027→034+035,
028→036, 029→037+036, 030→039, 031→041, 032→042, 033→042, 034→043, 035→044, 036→046, 037→046+047, 038→046, 039→040,
040→045, 041→043+046, 042 dropped (contention is net behavior, pin.md; reading it: 046), 043→062+065, 044→064,
045→060+061, 046→068.
B: 001→001, 002→002, 003→003, 004→004, 005→036, 006→040, 010→010, 011→011, 012→012, 013→013, 014→048, 015→014,
016→066, 020→020, 021→021, 022→022, 023→023, 024→024, 025→024, 026→025, 030→030, 031→031, 032→032, 033→033, 034→034,
035→035, 036→037, 037→038, 038→003, 040→041, 041→043, 042→044, 043→044+045, 044→046, 045→042, 047→047, 048→060,
049→061, 050→015, 060→062, 061→063, 062→064, 063→065, 070→067.
