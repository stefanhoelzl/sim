@ SYST_CVR: word stores and loads of CURRENT.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0x0
    LOGREG SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0xFFFFFFFF
    LOGREG SYST_CVR
    STOP_TIMER
    END 0
