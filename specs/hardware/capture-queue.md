# Hardware capture queue (one-off session on a real STM32U585 board)

Questions only real silicon can settle; collected until a capture session is worthwhile.

1. TZEN=0 behavior: does the U585 behave as a core without Security Extension or as Secure-only
   TrustZone core? Decides valid EXC_RETURN values, NSACR, AIRCR.BFHFNMINS, 0xE002xxxx alias, reset
   security state, VLLDM/VLSTM. (Also check RM0456/PM0264 once available.)
   **Answered** on the NUCLEO-U575ZI-Q: a core without the Security Extension
   (report (`specs/planned/hw-oracle/spikes/tzen0.md` at `983c36404`)).
2. Instruction cycle costs: DWT_CYCCNT microbenchmarks per instruction class (+ FOLDCNT/LSUCNT/CPICNT
   split, [cortex-m33/ref/timing-notes.md](cortex-m33/ref/timing-notes.md)); replaces the `approx:m4` cost table.
3. Implementation-defined exception behavior: late arrival of async IRQs, partial stacking after a
   fault, ICI resume vs restart, HFSR.FORCED on vector-fetch fault, UNKNOWN register values on
   entry/lockup.
4. Constrained-UNPREDICTABLE outcomes: MRS/MSR invalid SYSm, IT firstcond=1111, should-be bits,
   CP0–7 → NOCP vs UNDEFINSTR.
   **Answered** on the NUCLEO-U575ZI-Q by the rows of hw-oracle feature 4 (`unpredictable-*`, `it-*`, `should-be-*`
   in tests/vectors/expected/): a reserved SYSm reads as zero in MRS and is ignored by MSR; an MSR of another mask than
   10 writes a register other than the APSR whatever the mask, 00 and 11 among them, privileged (msr-register.txt, T1
   unpredictable-mask-0, unpredictable-SYSm-8, and unpredictable-SYSm-8-mask-3, MSP written; unprivileged nothing,
   their `-unprivileged` rows), and the APSR the fields the mask selects, none of 00 (T1 unpredictable-mask-0-SYSm-0
   and its `-unprivileged` row); IT of firstcond 1111 or AL with more than one mask
   bit executes as an IT, and raises UNDEFINSTR in an IT block whatever its condition; a should-be bit at its other
   value raises UNDEFINSTR in 53 encodings and is ignored in the others; CP0–7 as feature 2 found (`nocp`)
   [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x2001_6482, `./x vectors record --verify`]. The simulator follows each.
5. Any Unicorn ≠ QEMU disagreement from the ISA tests (appended by triage-divergence).
   **Answered**: the board decides every ISA vector since hw-oracle feature 2, so no emulator disagreement is left to
   settle; the UNPREDICTABLE cases the emulators disagreed on are rows of feature 4, each with the board's outcome
   (tests/vectors/expected/).
6. TZEN=0 confirmation ([cortex-m33/ref/tzen0.md](cortex-m33/ref/tzen0.md), 11 items): most decisive = LR on exception entry
   (expect 0xFFFFFFBC); do Secure peripheral aliases 0x5xxx_xxxx respond with TZEN=0?
   **Answered** on the NUCLEO-U575ZI-Q, all 11 items: LR 0xFFFFFFBC; the Secure aliases read the Non-secure data;
   NSACR reads 0, not 0xCFF (report (`specs/planned/hw-oracle/spikes/tzen0.md` at `983c36404`)).
7. USART-116 (ES0499 2.21.2 DMAT lock-out) trigger details: DMA transfer needed first? TE influence?
   Does clearing TE re-arm?
8. Core config reads after power-on reset, no debugger ([cortex-m33/ref/u585-core-config.md](cortex-m33/ref/u585-core-config.md) §7): SYST_CALIB, SYST_CSR
   (+ try CLKSOURCE=0), CPUID @0xE000ED00, all ID_* / MVFR / CTR registers, FPCCR, MPU_TYPE.
   **Answered with a debugger attached** (after a halt at reset) on the NUCLEO-U575ZI-Q: every value as modeled, and
   SYST_CALIB, which was UNCLEAR, reads 0x001003E8 (report (`specs/planned/hw-oracle/spikes/board.md` at `983c36404`)). Open, outside
   the hw-oracle milestone: the same reads after a power-on without a debugger, with the backlog item
   `A-hw-capture-design` ([hardware-captures](../backlog/hardware-captures.md)).
9. BKPT without debugger (power-cycled board): expect HardFault, HFSR=0x80000000 (DEBUGEVT), stacked PC = BKPT,
   DFSR.BKPT; repeat inside HardFault to observe lockup.
   **Answered** on the NUCLEO-U575ZI-Q, without a flash image: the runner of hw-oracle feature 2 runs the BKPT with
   halting debug and DebugMonitor off (DHCSR.C_DEBUGEN 0, DEMCR.MON_EN 0). It escalates to a HardFault with HFSR
   0x8000_0000 (DEBUGEVT), CFSR 0, and the stacked pc the BKPT's; DFSR reads 0, not BKPT. A BKPT inside the HardFault
   handler locks the core up (DHCSR.S_LOCKUP) [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x2001_6482, the self-test of `./x vectors record`].
10. STREX misaligned with an open monitor and FAULTMASK 0 (no ISA vector: the generator lists the case as `unexpected`,
    vectors-and-speed feature 16): QEMU-derived expectation is status 1, no
    fault; DDI0553 §E2.1.125 checks alignment first (UNALIGNED UsageFault). Capture which happens on the M33.
    **Answered** on the NUCLEO-U575ZI-Q: STREX misaligned by 1, 2, or 3 and STREXH by 1 or 3 raise UNALIGNED with
    the monitor open and with it in Exclusive state at that address (set by an LDREXB), STLEX and STLEXH alike;
    rows `unaligned<k>` and `unaligned<k>-monitor` of tests/vectors/expected/strex*.txt and stlex*.txt
    [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x2001_6482, `./x vectors record --verify`].
11. BKPT in Thread mode without debugger vs Unicorn/QEMU disagreement (excluded from the ISA vectors' exceptions class).
    **Answered** on the NUCLEO-U575ZI-Q: every input of the class `bkpt` runs on the runner's BKPT route (item 9) and
    gives `!bkpt`, a HardFault with HFSR.DEBUGEVT; tests/vectors/expected/bkpt.txt [NUCLEO-U575ZI-Q, DBGMCU_IDCODE
    0x2001_6482, `./x vectors record`].
12. USART TE cleared mid-character (RM p.2765 vs p.2809): does the current character complete (spec: UNCLEAR, assumes yes, no Abort)?
13. USART DDRE=0 outside smartcard with FIFO off and on: is the bad character dropped (C3; p.2819)?
14. USART erratum ES0499 2.21.2: exact trigger conditions (OPEN-E1).
15. UART4 ISR value after reset (C1 decided RM 0x0080_00C0 over SVD).
16. USART RTOEN re-enabled after the line was idle longer than RTO (cleared mid-count or never enabled): is RTOF set immediately (counter runs independently, as the RM states for RE p.2831; spec assumes this, `derived`), or does the count restart?
17. TIM2–4 gap decisions ([stm32-periph/tim/conflicts.md "Gap decisions"](stm32-periph/tim/conflicts.md#gap-decisions-derived-in-specmd-for-specshardwarecapture-queuemd-human-may-veto), `derived:` in [stm32-periph/tim/spec.md](stm32-periph/tim/spec.md); signed off 2026-10-21):
    G-TIM-1 first increment at E0 + P·k (none at E0); G-TIM-2 CEN = 0: tick at or before t_w + 1 k still happens;
    G-TIM-3 prescaler counter holds while stopped; G-TIM-4 ARR = 0 blocks only the counter, first tick after ARR ≠ 0;
    G-TIM-5 CNT write while running: value at t_w, next tick increments it; G-TIM-6 CNT > ARR counts to 0xFFFF_FFFF and
    wraps without UEV; G-TIM-7 DMAR outside a burst uses index 0; G-TIM-8 an ack at t does not lower a request raised
    by a UEV at t; G-TIM-9 clearing UDE drops a held request, setting it again does not restore it; G-TIM-10 a UEV
    while the request is held adds no second request.
18. GPDMA1 gap decisions ([stm32-periph/gpdma/conflicts.md "Gap decisions"](stm32-periph/gpdma/conflicts.md#gap-decisions); signed off 2026-10-21): G-GPDMA-1 one bus access per
    hclk slot over the whole GPDMA, beat = read slot + write slot (measure S3-dma cycles per word); G-GPDMA-2 a channel's
    ready write before its read; G-GPDMA-3 first access / request seen at next(t); G-GPDMA-4 round-robin start at the
    lowest index, pointer moves only on grant; G-GPDMA-5 a failed access does not advance address/BNDT; G-GPDMA-6 enable
    after DTEF without RESET accepted; G-GPDMA-7 IDLEF reads 0 again on resume; G-GPDMA-8 RESET on an active channel
    waits for steady state; G-GPDMA-9 BNDT = 0 is USEF also with UB1 = 1; G-GPDMA-10 ack in the write instant, none for
    a failed write; G-GPDMA-11 LLR = 0: every TCEM value gives the block events. Also: TRIGSEL width (6 vs 7 bits,
    RM p.746/747 vs p.763; spec follows SVD).
19. TIM ARR with ARPE = 0 while UDIS = 1 (tim_048, gap G-TIM-11 pending): does ARR_act follow the write (TIM-041) or keep its value (§55.5.1 UDIS "shadow registers keep their value")? And after UDIS 1→0 with a pending ARR write: immediate or only at the next UEV?
20. GPDMA-096 / G-GPDMA-12: after a refused destination write (DTEF, channel disabled), is the FIFO flushed (FIFOL = 0, as modeled by analogy with the end of a transfer) or does the refused item stay (FIFOL unchanged)?
21. TIM G-TIM-12: after UDIS returns to 0 (or ARPE goes 1 → 0) with ARR ≠ ARR_act, does ARR_act follow immediately or only at the next UEV (modeled: next UEV)? UDIS sampled at t_w + 1 k.
22. RCC OPEN-T-RCC-3 (RCC-077/087, draft 44581b86): instant a peripheral reset asserts after an RSTR bit is set and releases after it is cleared (modeled: t_w + 1 hc for both, human 2026-10-31); measure with DWT CYCCNT around RSTR set/clear and a register read of the reset peripheral. Also: does an RSTR bit reset a peripheral whose clock enable is 0 (modeled: yes, human 2026-10-31)?
23. STKOF writeback (A-stack-limit-P2, fp-and-stack-limit.md §7.2): for pre/post-indexed increments the modeled min(old, new) check differs from the pseudocode final-value check only after a limit was raised above SP; which one does the core use?
    **Answered** on the NUCLEO-U575ZI-Q: the final value. The writeback increments of STR, STRB, STRH, LDRB, LDRH,
    LDRSB, LDRSH, LDRD, and STM complete with old < limit <= new; LDM and POP on SP fault there, by the IMPLEMENTATION
    DEFINED check of SP before the loads; rows `limit-between-*` of tests/vectors/expected/, in
    [registers-and-modes.md](cortex-m33/ref/registers-and-modes.md#7-stack-limit-registers-msplim--psplim-and-stkof)
    [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x2001_6482, `./x vectors record --verify`].
24. USART reserved TXFTCFG/RXFTCFG codes 110/111 with FIFOEN=1: which threshold applies (model: as 101, warns; A-usart-debt 2).
25. USART TDR write while UE=0: accepted into the queue, and do ISR flags change before UE=1 (model: flags stay at reset, value takes effect at UE=1; A-usart-debt 2).
26. USART PRESC>1: position of the first usart_ker_ck_pres cycle after UE 0->1 (model: the enabling write's kernel cycle; A-usart-debt 2).
27. USART smartcard (SCEN=1): is TCBGT set for a frame cut by a kernel clock change (model: TC only; A-usart-debt 2).
28. USART SBKRQ written while SBKF=1 (low part of a break): one break or two (model: one; A-usart-debt 3).
29. USART RE=0 in the middle of a character: does the RTO count restart at the next character only (model: rx_begin cleared the count, RTOF waits for the next character; A-usart-debt 3).
30. USART a start edge (line_start) while a character is still being received: is the second character lost, sampled as data bits, or a framing error (model: lost with a warning; A-usart-debt 3).
31. Read and clear at an edge (reactive-state): TIM2 on the bus clock, the CPU reads CNT and SR, and clears UIF, at
    known cycle offsets around a wrap (DWT_CYCCNT). Does a read on the wrap edge see the old or the new value, and does a
    clear on that edge keep UIF? Does a CR1 write of UDIS (or a DIER write of UDE) on the wrap edge decide that wrap's
    update event (model: yes, the access comes first, TIM-049-overflow-udis, TIM-064-ude-gating)? Sets the
    simulator's one-edge offset of the access instant.
32. DMA acknowledge with "last transfer" (reactive-state): ADC1 one-shot (DMNGT = 01) and HASH (MDMAT = 0) react to the
    end of the DMA transfer (RM0456 r7 §33.4.26, §51.4.5), but the GPDMA chapter names no such signal. Run ADC1 one-shot
    into a GPDMA channel with BNDT = n and check that conversions stop exactly after the n-th DMA read, also with
    LPDMA1 and ADC4 (DMACFG = 0).
33. ICACHE miss timing (reactive-state): miss sequences from flash measured with DWT_CPICNT and DWT_CYCCNT (sequential
    lines, a branch to a new line, a loop larger than the cache). Checks the model decisions "miss = LATENCY + 1 HCLK"
    (RM0456 §8.4.8, Table 54) and "the M33's fetch-ahead hides nothing".
34. USART kernel-clock change inside the start bit (reactive-state, USART-138-clock-change-rx): a partner sends one
    character while the CPU switches the USART kernel clock (for example HSI16 to MSIS) at known offsets inside the
    first half bit. Is the character received with FE, or received on the new clock from the change, or lost (model:
    FE and RXNE, at the start-bit middle)? The same with the kernel clock gated off, and gated on, at those offsets
    (USART-141-clock-off-rx; model: a stop keeps it in flight, ended with FE at the resume; a clock that comes on at or
    after the falling edge never sees the character). The same with two or more stops and resumes inside one half
    bit (model limit: the last stop and the last resume are taken as the only ones, with a warning).
35. GPDMA register access width (reactive-state, GPDMA-006-byte-lane-access): RM0456 r7 §17.8 p.734 requires aligned
    32-bit accesses and states no consequence. From the CPU, write a byte and a half-word into GPDMA_C0SAR
    (offsets 0x9D, 0x9E) and read back a byte and a half-word (0x9F, 0x9C); check for a BusFault (CFSR, BFAR) and the
    word value. Model: each access acts on its byte lanes, no bus error.
36. RCC PLL fractional register byte access (reactive-state, RCC-005-access-widths): RM0456 r7 §11.8.13 p.531,
    §11.8.15 p.533, and §11.8.17 p.535 list only word and half-word access for RCC_PLL1FRACR, RCC_PLL2FRACR, and
    RCC_PLL3FRACR and state no consequence. From the CPU, write a byte into RCC_PLL1FRACR (offsets 0x038, 0x039) and
    read back a byte at each; check for a BusFault (CFSR, BFAR) and the word value. Model: each access acts on its
    byte lane, no bus error.
37. Wait-state overlap in a multi-access instruction (reactive-state, latency "max" rule): the model completes an
    instruction at the later of its own cycles and its last access's completion, each access starting when the one
    before completed, so a wait state that a zero-wait access already fits in costs nothing. With FLASH_ACR.LATENCY
    at 0 to 4 wait states and ICACHE off, measure DWT_CYCCNT around `LDR`, `LDRD`, and `LDM` of 2 and 4 words from
    flash data, and around `LDR` of an APB register with PCLK below HCLK; compare with the instruction cost plus the
    wait states under "max" (the later of the two) and under "add" (their sum).
38. Register access with the bus clock off (reactive-state, RCC-119-gated-access-answer): RM0456 r7 §11.4.24 p.503
    says only that a register access while the peripheral clock is off is "not supported". From the CPU with
    USART1EN = 0, read USART1_ISR and write USART1_BRR, then set USART1EN, wait 2 PCLK2 cycles, and read both; check
    for a BusFault (CFSR, BFAR), a stall (DWT_CYCCNT around the access), the value read, and whether the write landed.
    Repeat for an AHB peripheral (GPIOA with GPIOAEN = 0) and with the access in the first PCLK cycle after the
    enable write. Model: reads 0, writes ignored, no bus error, no wait.
15. LDRD (literal) from a pc whose bits 1:0 aren't 00 (DDI0553 §C2.4.86 p.686, CONSTRAINED UNPREDICTABLE; 100230
    Appendix C names no outcome): the translator executes it, as Unicorn, QEMU and the interpreter did (handler-tier
    feature 3). The generator of vectors-and-speed feature 3 draws LDRD (literal) only at a word-aligned pc, its rule
    from DDI0553, so no stored vector holds the case any more. Capture whether the M33 executes it or raises
    UNDEFINSTR.
16. A 32-bit STM or STMDB with an empty register list: 100230 r1p0-08 §C.4 p.122 makes a load of zero registers a
    NOP; the translator reads it for stores too (handler-tier L24). Capture whether the M33 runs it as a NOP or
    raises UNDEFINSTR.
17. ISA vector ldrd-immediate/0031 `e8d0 ecff`, P 0 and W 0 in the load-acquire/store-release group with op 1 and sz
    11, which DDI0553 §C2.3.2.2.3 leaves unallocated (UNDEFINED): both oracles raise UNALIGNED, the ISA runner overrides
    it with UNDEFINSTR (vectors-and-speed feature 3, the human). Capture which the M33 raises.
