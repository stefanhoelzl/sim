@ SYST_CSR: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    STOP_TIMER
    END 0
    HANDLER h_svcall
    cpsid i
    WRAP
    READ ldr.w, SYST_CSR, 0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE str.w, SYST_CSR, 0, 0x5
    LOGREG SYST_CSR
    WRAP
    READ ldrh.w, SYST_CSR, 0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE strh.w, SYST_CSR, 0, 0x5
    LOGREG SYST_CSR
    WRAP
    READ ldrh.w, SYST_CSR, 2
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE strh.w, SYST_CSR, 2, 0xFFFF
    LOGREG SYST_CSR
    WRAP
    READ ldrb.w, SYST_CSR, 0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE strb.w, SYST_CSR, 0, 0x5
    LOGREG SYST_CSR
    WRAP
    READ ldrb.w, SYST_CSR, 1
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE strb.w, SYST_CSR, 1, 0xFF
    LOGREG SYST_CSR
    WRAP
    READ ldrb.w, SYST_CSR, 2
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE strb.w, SYST_CSR, 2, 0xFF
    LOGREG SYST_CSR
    WRAP
    READ ldrb.w, SYST_CSR, 3
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    WRITE strb.w, SYST_CSR, 3, 0xFF
    LOGREG SYST_CSR
    bx lr
