@ SYST_CSR: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    READ ldr.w, SYST_CSR, 0
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    WRITE str.w, SYST_CSR, 0, 0x5
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    READ ldrh.w, SYST_CSR, 0
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    WRITE strh.w, SYST_CSR, 0, 0x5
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    READ ldrh.w, SYST_CSR, 2
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    WRITE strh.w, SYST_CSR, 2, 0xFFFF
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    READ ldrb.w, SYST_CSR, 0
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    WRITE strb.w, SYST_CSR, 0, 0x5
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    READ ldrb.w, SYST_CSR, 1
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    WRITE strb.w, SYST_CSR, 1, 0xFF
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    READ ldrb.w, SYST_CSR, 2
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    WRITE strb.w, SYST_CSR, 2, 0xFF
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    READ ldrb.w, SYST_CSR, 3
    svc #0
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x6
    SPECIAL control, 1
    WRITE strb.w, SYST_CSR, 3, 0xFF
    svc #0
    LOGREG SYST_CSR
    STOP_TIMER
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
