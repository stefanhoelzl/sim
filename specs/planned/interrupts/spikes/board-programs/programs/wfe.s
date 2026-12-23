@ WFE: an event set by SEV is taken without sleep; SysTick's exception wakes the next one, which clears the event that the
@ handler's return set.
    .include "common.inc"
start:
    MARK 1
    sev
    wfe
    MARK 2
    SET SYST_RVR, 9999
    SET SYST_CVR, 0
    SET SYST_CSR, 7
    wfe
    isb
    MARK 3
    SET SYST_CSR, 4
    bkpt #0
    .thumb_func
h_systick:
    MARK 0x15
    bx lr
