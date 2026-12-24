@ SYST_CSR: a load and a store of each width at each place that the width doesn't divide, in privileged Thread mode.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    READ ldr.w, SYST_CSR, 1
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE str.w, SYST_CSR, 1, 0xFFFFFFFF
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    READ ldr.w, SYST_CSR, 2
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE str.w, SYST_CSR, 2, 0xFFFFFFFF
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    READ ldr.w, SYST_CSR, 3
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE str.w, SYST_CSR, 3, 0xFFFFFFFF
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    READ ldrh.w, SYST_CSR, 1
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE strh.w, SYST_CSR, 1, 0xFFFF
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    READ ldrh.w, SYST_CSR, 3
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE strh.w, SYST_CSR, 3, 0xFFFF
    LOGREG SYST_CSR
    STOP_TIMER
    END 0
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
