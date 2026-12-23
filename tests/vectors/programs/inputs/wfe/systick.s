@ WFE, the event register clear, sleeps until SysTick's exception, whose handler runs before the next mark.
    .include "common.inc"
    PROGRAM
    CLEAR_EVENT
    STORE SYST_RVR, 9999
    STORE SYST_CVR, 0
    STORE SYST_CSR, 7
    MARK 1
    wfe
    MARK 2
    STOP_TIMER
    END 0
    HANDLER h_systick
    MARK 0x15
    STORE SYST_CSR, 4
    bx lr
