@ WFI with nothing pending sleeps until SysTick's wrap; its handler runs before the next instruction's mark.
    .include "common.inc"
start:
    SET SYST_RVR, 9999
    SET SYST_CVR, 0
    SET SYST_CSR, 7
    MARK 1
    wfi
    MARK 2
    SET SYST_CSR, 4
    cpsid i
    SET ICSR, 0x10000000           @ pending and masked: WFI doesn't sleep, or wakes at once
    MARK 3
    wfi
    MARK 4
    cpsie i
    isb
    MARK 5
    bkpt #0
    .thumb_func
h_systick:
    MARK 0x15
    bx lr
    .thumb_func
h_pendsv:
    MARK 0x14
    bx lr
