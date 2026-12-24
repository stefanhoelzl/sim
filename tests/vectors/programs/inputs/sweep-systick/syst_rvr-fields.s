@ SYST_RVR: word stores and loads of RELOAD.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_RVR, 0, 0xFFFFFFFF
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0xFFFFFF
    WRITE str.w, SYST_RVR, 0, 0x0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x0
    WRITE str.w, SYST_RVR, 0, 0xFFFFFF
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0xFFFFFF
    WRITE str.w, SYST_RVR, 0, 0x0
    LOGREG SYST_RVR
    END 0
