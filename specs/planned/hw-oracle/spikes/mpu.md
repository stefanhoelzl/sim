# Spike report: the MPU

Status: a spike's report for [feature 1](../spikes.md#spike-4-the-mpu), measured on 966ea64cd with the spike crate
uncommitted, on the attached NUCLEO-U575ZI-Q (DBGMCU_IDCODE 0x2001_6482).

## Question
Does the MPU confine a case to the windows without changing its result? What does an escape show, with FAULTMASK 0
and with FAULTMASK 1? What does a store into the system control space do to the MPU's setup, and what must the
oracle read back after each case?

## What was built
- The loop of [the cost spike](cost.md), with the MPU set up after every reset:
  - MAIR0 Attr0 0xFF, Normal Write-Back with read and write allocate, the default map's attributes for SRAM
    [DDI0553 rB.z §B8.1 p.265].
  - Region 0 is the code window (0x2000_0000 to 0x2001_FFFF), region 1 the data and stack windows (0x2800_0000 to
    0x2800_3FFF), region 2 the spikes' area (0x2003_0000 to 0x2003_1FFF). Each is Non-shareable, AP 0b01 (read and
    write at any privilege), and XN 0 [DDI0553 rB.z §D1.2.171 pp.1747-1748].
  - Regions 3 to 7 are off. MPU_CTRL is 0x3: ENABLE and HFNMIENA, PRIVDEFENA 0. SHCSR enables MemManage.
- After each run, the debugger reads back the setup and compares it with the setup's own readback: MPU_CTRL, MAIR0,
  the eight regions' RBAR and RLAR (two block reads through the RBAR/RLAR aliases), VTOR, SHCSR, and CCR. A
  difference resets the core.
- `add-immediate` and `strb-immediate` ran in full, and their results were compared with the run without the MPU.
- The 15 `-platform` inputs of `strb-immediate` ran again with FAULTMASK 1 (their PRIMASK their own), with the MPU
  and without it.
- A stepped `str r1, [r0]` from the code window stored into the system control space, privileged and unprivileged:
  MPU_CTRL 0, VTOR 0x2000_0000, and MPU_RBAR 0.

## Numbers
- **Results:** every run that stays inside the windows gives the same result as without the MPU:
  - all 736 of `add-immediate` and 416 of `strb-immediate`;
  - none of 1959 pairs differs;
  - every expected outcome matches.
- **Escapes with FAULTMASK 0:** the 15 `-platform` inputs raise MemManage instead of BusFault: CFSR 0x0000_0082
  (DACCVIOL, MMARVALID), MMFAR the escaping address. For example `T2 008`: MMFAR 0x2800_483F, the byte past the stack
  window and SRAM4. The step ends halted on the MemManage handler's first instruction, IPSR 4. VC_MMERR fires: a
  second run gives DFSR 0x9 (VCATCH, HALTED) with it and 0x1 without it, both halted at the same place.
- **Escapes with FAULTMASK 1:** all 15 lock up, with the MPU and without it. The halting step ends halted with:
  - DHCSR 0x0503_000F (S_HALT, no S_LOCKUP), the pc 0xEFFF_FFFE (the lockup address), IPSR 0;
  - DFSR 0x1 (HALTED only: no vector catch fires, since no exception entry happens);
  - HFSR 0, no FORCED;
  - CFSR the original fault: 0x82 with the MPU (MemManage, MMFAR the address), 0x8200 without it (BusFault, BFAR
    the address).

  A halt (DHCSR then 0x0003_000B, no S_LOCKUP) and a reset by SYSRESETREQ with VC_CORERESET recover the core every
  time; the next case runs normally.

  This is the documented result of a halting step. In lockup, S_LOCKUP reads 1 and the pc reads 0xEFFF_FFFE; entry
  to Debug state ends lockup and clears S_LOCKUP [DDI0553 rB.z §B3.33 p.146, RMBTM, RXQSR, RHJNP]
  [DDI0553 rB.z §D1.2.39 p.1534]. A step that enters lockup resolves it before it halts [DDI0553 rB.z §B13.4.2
  p.328]. Running into the same lockup without a step shows S_LOCKUP 1 (DHCSR 0x0508_0009), with the vector
  catches on or off. The halt then clears it, leaving the pc at 0xEFFF_FFFE.
- **Stores into the system control space**, MPU on:
  - A privileged store of 0 to MPU_CTRL completes and turns the MPU off (MPU_CTRL reads 0).
  - A privileged store to VTOR completes and changes VTOR.
  - The SCS isn't subject to the MPU; an unprivileged store to it raises a BusFault (CFSR 0x8200) and changes
    nothing but SHCSR's active bit.
  - A store of 0 to MPU_RBAR goes to the region RNR selects (7 after the setup), which already reads 0, so the
    readback shows nothing.
- **The readback's cost:**
  - Six transactions per run in the class runs (RBAR and RLAR of regions 0 to 3 only): 9.95 ms per input of
    `add-immediate`, 3.5 runs, so 2.8 ms per run.
  - The full readback of the eight regions adds two transactions.
  - Per input, `add-immediate` took 410 ms with the MPU and 375 ms without it; `strb-immediate` was faster with the
    MPU, 343 ms against 366 ms. Beyond the readback, the difference is variance in the register writes (68 against
    55 ms, 58 against 80 ms per input).
- **Faults and the readback:** the readback differed after 224 runs of `strb-immediate`, the 112 inputs whose
  first run faulted, twice each. Every one is SHCSR's active bit after the fault's entry, not a change by the case.

## Verdict
- **The MPU confines a case without changing its result.** Every run inside the windows is the same with and
  without it. Every escape with FAULTMASK 0 is a MemManage with the address in MMFAR, which the oracle can report
  with the case's id.
- An escape with FAULTMASK 1 locks the core up, as DDI0553 predicts for a fault that can't escalate at the current
  priority [DDI0553 rB.z §B3.33 p.146, IRKJB]. The oracle detects
  it by the pc 0xEFFF_FFFE after the step, not by S_LOCKUP or the vector catch. MMFAR (or BFAR) holds the address,
  and a reset recovers.
- A store into the system control space passes the MPU and can turn it off or move VTOR. The oracle reads back
  after each completed case: MPU_CTRL, MAIR0, RNR, the eight regions' RBAR and RLAR, VTOR, SHCSR without its active
  bits, and CCR. That is about 3.5 ms per run on this probe. After a fault the oracle resets anyway, so the
  readback matters only for completed runs.

## First divergence
None from the hardware: every observation is DDI0553's.
- The spike's own first loop expected S_LOCKUP after a halting step into lockup. DDI0553 says the step ends with
  S_LOCKUP clear and the pc at 0xEFFF_FFFE, so that loop read such a step as a completed instruction; the rerun
  detects it by the pc.
- Feature 3's oracle must check the pc after every step, since neither S_LOCKUP nor a vector catch shows a lockup
  the step resolved.
