@ SYST_CSR: word stores and loads of COUNTFLAG, CLKSOURCE, TICKINT, ENABLE.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x4
    WRITE str.w, SYST_CSR, 0, 0x10007
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x4
    WRITE str.w, SYST_CSR, 0, 0x6
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x7
    WRITE str.w, SYST_CSR, 0, 0x5
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x4
    WRITE str.w, SYST_CSR, 0, 0x5
    LOGREG SYST_CSR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_CVR, 0, 0x0
    WRITE str.w, SYST_CSR, 0, 0x7
    WRITE str.w, SYST_CSR, 0, 0x6
    LOGREG SYST_CSR
    STOP_TIMER
    END 0
