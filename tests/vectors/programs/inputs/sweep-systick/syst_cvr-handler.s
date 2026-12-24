@ SYST_CVR: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    STOP_TIMER
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, SYST_CVR, 0, 0x0
    READ ldr.w, SYST_CVR, 0
    LOGREG SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0xB796A584
    LOGREG SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0x0
    READ ldrh.w, SYST_CVR, 0
    LOGREG SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE strh.w, SYST_CVR, 0, 0xA584
    LOGREG SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0x0
    READ ldrh.w, SYST_CVR, 2
    LOGREG SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE strh.w, SYST_CVR, 2, 0xB796
    LOGREG SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0x0
    READ ldrb.w, SYST_CVR, 0
    LOGREG SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE strb.w, SYST_CVR, 0, 0x84
    LOGREG SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0x0
    READ ldrb.w, SYST_CVR, 1
    LOGREG SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE strb.w, SYST_CVR, 1, 0xA5
    LOGREG SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0x0
    READ ldrb.w, SYST_CVR, 2
    LOGREG SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE strb.w, SYST_CVR, 2, 0x96
    LOGREG SYST_CVR
    WRITE str.w, SYST_CVR, 0, 0x0
    READ ldrb.w, SYST_CVR, 3
    LOGREG SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE strb.w, SYST_CVR, 3, 0xFF
    LOGREG SYST_CVR
    bx lr
