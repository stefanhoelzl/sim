# RCC conflict list, acceptance-boot amendment

The reconciler's conflict list for the acceptance-boot amendment (step S2, 2026-10-29).
Spec: [spec-acceptance-boot.md](spec-acceptance-boot.md) (RCC-090-bdcr-dbp-gate..RCC-118-lseon-clear-sysrdy and Amendments). One planner (A), so "A" is the planner's claim and
"B" is the alternative (planner option, other source or reconciler finding). The numbering continues [conflicts.md](conflicts.md)
(CONFLICT-RCC-01..12; that file is accepted and not edited). Sources as in the spec header; RM0456 r7 page = PDF page.

CONFLICT-RCC-13  OPEN-T-RCC-1/-2 (start-up, lock, flag-clear and SWS instants: RCC-092-lserdy-set, RCC-096-lsesysrdy-clear..RCC-099-pll1rdy-set, RCC-101-pll1rdy-clear, RCC-103-pll1-r-off, RCC-106-switch-to-pll1, RCC-108-switch-to-msis)
A: `t_w` + 1 hc where the RM gives no instant; LSE cycle counts where it does [spec "Timing rule"]
B: datasheet typical start-up and lock times [DS13086 r10 HSI48/LSE/PLL tables, typ/max]
Evidence: the RM gives no instant [§11.4.4 p.492, §11.4.6 p.494, §11.4.7 p.497, §11.4.9 p.498]. The DS values are
typ/max ranges, not instants. The human-approved timing convention item 1b applies wherever the RM leaves an instant
open ("next kernel-clock cycle after the write"; only documented RM delays take precedence). Precedents: RCC-052-clock-disable-latency, RCC-063-msi-range.
Resolution: A. Hardware captures may override it (convention item 6). Not a human item.

CONFLICT-RCC-14  RCC-114-usart3-uart4-kernel (USART3EN/UART4EN gate `usart3_ker_ck`/`uart4_ker_ck`)
A: extend the orchestrator decision of CONFLICT-RCC-08 (2026-10-20) to these instances   B: leave open per instance
Evidence: the RM text that left RCC-053-usart1-kernel-gate open (§11.4.24 p.503, §11.4 p.486) is generic for every peripheral clock; the
CCIPR1 USART3SEL/UART4SEL bits (§11.8.46 p.591) have the same "00: PCLK1" structure as USART1SEL. No source makes the
instances differ.
Resolution: A (same decision, same UNCLEAR mark). Not a new human item.

CONFLICT-RCC-15  HW-CHECK  RCC-116-zephyr-clock-sequence / RCC-084-msi-pll-mode (MSIS frequency with MSIPLLEN = 1; OPEN-RCC-S12, reconciler finding)
A: MSIS stays 4 MHz after the boot sets MSIPLLEN (RCC-084-msi-pll-mode stub), PLL1 gives exactly 160 MHz [rcc_116]
B: in PLL mode the MSIS locks to the LSE: range 4 = 3.998 MHz typ (= 122 x 32 768 Hz), so PLL1 = 159.9 MHz
   [DS13086 r10 Table 83 p.221 "PLL mode, XTAL = 32.768 kHz"; RM0456 r7 §11.4.3 p.491]
Evidence: the RM gives no PLL-mode multiplier; the DS gives only typ values. The firmware assumes 160 MHz
(CONFIG_SYS_CLOCK_HW_CYCLES_PER_SEC). B would put a sub-0.1 % offset into every time base (SysTick, BRR).
Resolution: decided: nominal 4 MHz (human 2026-10-29, unclear-source rule: the reading the firmware relies on,
deviation documented in RCC-116-zephyr-clock-sequence). HW-CHECK (confirm the PLL1/SYSCLK frequency on hardware). Test: rcc_116.

CONFLICT-RCC-16  OPEN-RCC-S8/S9 (reserved PLL1R/PLL1N codes; reference or VCO out of range)
A: (a) formula plus trace warning   B: (b) silent formula (S8) or PLL1RDY stays 0 (S9)
Evidence: the RM calls the codes "reserved" / "Only division by one and even division factors are allowed"
[§11.8.12 pp.530-531] and says only "the PLL output frequency is not guaranteed" [§11.4.6 p.494]; it never says the
PLL does not lock. The accepted policy P9 (usart/decisions.md: invalid configuration = "formula as given, warning")
is the project pattern for configurations the RM forbids but does not define.
Resolution: A. Tests assert only the formula (in-range boundaries 128 and 544 MHz), never the warning.

CONFLICT-RCC-17  HW-CHECK  RCC-090-bdcr-dbp-gate / OPEN-RCC-S6 (BDCR.LSIRDY bit 27 access)
A: read-only status flag   B: read-write storage
Evidence: SVD "read-write"; RM bit table "rw" [§11.8.49 p.597]; RM bit text "set and cleared by hardware ... set when
the LSI is used by IWDG or RTC" [p.598]. The RM contradicts itself, and the SVD agrees with the table. D-RCC-4 used RM
text over the SVD only where the RM was consistent ("rs" in both table and text).
Resolution: A, decided 2026-10-29 by the unclear-source rule (human): bit 27 read-only (writes ignored; reads 0
while LSI is stub), by the RM function text; a documented deviation from the SVD (RCC-090-bdcr-dbp-gate). HW-CHECK (write bit 27
on hardware with LSI off). OPEN-RCC-S6 closed. Test: rcc_090 writes bit 27.

CONFLICT-RCC-18  HW-CHECK  RCC-117-lsesysen-before-lserdy, RCC-118-lseon-clear-sysrdy (OPEN-RCC-S5 and OPEN-RCC-S11: LSESYSRDY edge cases, not on the traced boot)
S5: LSESYSEN set while LSERDY = 0: (a) LSESYSRDY sets two `lse` cycles after LSERDY sets, (b) never
S11: LSEON cleared while LSESYSEN = 1: (a) LSESYSRDY clears with LSERDY (six `lse` cycles), (b) stays 1
Evidence: §11.8.49 bit 11 p.598 states a software precondition ("must be already enabled and stable") and, inside the
LSESYSRDY text, "When the LSEON bit is cleared, LSERDY goes low after six ... cycles". HAL OscConfig and Zephyr set
LSESYSEN only after LSERDY = 1 (hal_rcc.c:936-964), but the HAL macro `__HAL_RCC_LSE_CONFIG(RCC_LSE_ON)` sets LSEON
and LSESYSEN in one write (stm32u5xx_hal_rcc.h:4280-4282: S5 reachable). FIXUP correction: HAL OscConfig with LSE off
clears LSEON while LSESYSEN = 1, polls LSERDY = 0, then clears LSESYSEN and polls LSESYSRDY = 0 (hal_rcc.c:925-926,
978-992: S11 reachable; both readings pass that flow).
Resolution: (a) for both, decided 2026-10-29 by the unclear-source rule (human): LSESYS is derived from a running LSE;
S5 = RCC-117-lsesysen-before-lserdy, S11 = RCC-118-lseon-clear-sysrdy, each with one trace warning. HW-CHECK (both orders on hardware). Tests: rcc_117, rcc_118
([skeleton]).

CONFLICT-RCC-19  HW-CHECK  RCC-102-pll1-r-output (OPEN-RCC-S7, PLL1 reference changes or disappears while locked)
A: `pll1_r_ck` follows the new reference at once (PLL1RDY stays 1)   B: PLL1RDY drops (and relocks)
Evidence: the RM only requires a stable reference before enabling the PLL [§11.4.6 p.494 note] and documents no unlock
flag behavior for PLL1. Not on any traced path (the boot changes the MSIS range only before PLL1ON, and to the same 4 MHz).
Resolution: A plus one trace warning (the P9 pattern), decided 2026-10-29 by the unclear-source rule (human); text in
RCC-102-pll1-r-output. HW-CHECK (change the MSIS range on hardware while PLL1 is locked). OPEN-RCC-S7 closed.
Test: rcc_102_pll1_follows_reference_change_while_locked ([code]).

CONFLICT-RCC-20  RCC-027-bdcr-privcfgr-power-on amended, RCC-090-bdcr-dbp-gate, OPEN-RCC-S10 (how PWR state reaches RCC: architecture/interface)
A (planner): RCC input `dbp: Input<Level>` (high = PWR_DBPR.DBP = 1, unconnected = low), driven by the PWR model (S3)
B: a PWR Guard on the RCC_BDCR word, the decided pattern for BKPSRAM (specs/architecture/memory-access.md:278 "BKPSRAM write
   protection until DBP is set: PWR Guard on the BKPSRAM placement")
Also: PLL1MBOOST is writable only while the EPOD boost is off [§11.8.9 p.526]; that needs a second PWR -> RCC signal
(e.g. `epod_boost: Input<Level>`) or stays out of v1 (the boot writes MBOOST = 0 = its reset value).
Evidence: both give the same observable result (writes ignored while DBP = 0). A keeps the model tests single-model and
puts the rule in the RCC; B keeps one mechanism for all DBP-protected targets (BDCR, BKPSRAM, RTC, TAMP).
Resolution: A, decided 2026-10-29 (human: "input signal"): `dbp: Input<Level>` driven by PWR; the boost signal waits
for S3. Tests: rcc_027 and the `[skeleton]` BDCR tests.

CONFLICT-RCC-21  RCC-111-extra-clock-gating..RCC-115-zephyr-backup-sequence, Amendments "Ports" (new output port names: interface proposal)
A (planner): outputs `pwr_hclk`, `gpiob_hclk` .. `gpioi_hclk`, `aes_hclk`, `usart3_pclk`, `uart4_pclk`,
`usart3_ker_ck`, `uart4_ker_ck`; `pll1_r_ck` now driven; `lse` input now used
Evidence: the names follow the decided naming rule in decisions.md "Ports" (`<periph>_hclk`/`_pclk`/`_ker_ck`, from the
builder example). The board wiring (RCC-054-board-clock-wiring widened) is S7.
Resolution: A, accepted as proposed (human 2026-10-29: "accept").

CONFLICT-RCC-22  RCC-091-lse-config-lock (which state the LSE configuration lock checks)
A: "While LSEON = 1 or LSERDY = 1" (not said whether before or after the write)   B (reconciler): the state before the write
Evidence: §11.8.49 pp.598-599 "can be written only when ... LSEON = 0 and LSERDY = 0" describes the register state when
the write arrives; HAL sets LSEBYP in a separate write before LSEON (hal_rcc.c:915-916), Zephyr writes LSEDRV before LSEON.
Resolution: B (wording clarified, two test cases added to rcc_091).

CONFLICT-RCC-23  Amendments to accepted requirements (RCC-009-plain-storage, RCC-027-bdcr-privcfgr-power-on, RCC-050-bus-clock-gating, RCC-054-board-clock-wiring, RCC-067-pll-lock, RCC-068-pll-vco-frequency, RCC-069-sysclk-switch, RCC-070-clear-in-use-oscillator, RCC-085-hsi48-shsi-stub, RCC-086-bdcr-controls;
decisions.md D-RCC-9 superseded)
A: as listed in spec-acceptance-boot.md "Amendments"   B: keep the accepted text
Evidence: each amendment is backed by the requirements of this spec (citations checked; 0 failed).
Resolution: A, approved 2026-10-29 (human: "yes, such changes should not need my approval"); the orchestrator applies
the list to spec.md/decisions.md/tests.md in its own commit.

## Human decisions 2026-10-29 (journal s2-rcc-conflicts)
All seven items decided; no conflict is open. -20, -21, -23 by the human's answers; -15, -17, -18, -19 by the standing
unclear-source rule (the most conservative reading firmware relies on, documented as a deviation with evidence, a
model trace warning where firmware could hit it). HW-CHECK (confirm on hardware): CONFLICT-RCC-15, -17, -18, -19.

## Source note
RM0456 r7 §11.8.49 p.597 says "DBP must be set in PWR_BDCR1", but DBP is in PWR_DBPR [§10.10.11 p.458]. The spec
cites PWR_DBPR (correct); the RM's register name is a typo.
