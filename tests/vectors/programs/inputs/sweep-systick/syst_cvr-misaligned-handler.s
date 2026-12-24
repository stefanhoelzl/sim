@ SYST_CVR: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    STOP_TIMER
    END 0
    HANDLER h_svcall
    cpsid i
    HOLD_COUNT
    NONZERO SYST_CVR
    READ ldr.w, SYST_CVR, 1
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE str.w, SYST_CVR, 1, 0xB796A5
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    READ ldr.w, SYST_CVR, 2
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE str.w, SYST_CVR, 2, 0xB796
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    READ ldr.w, SYST_CVR, 3
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE str.w, SYST_CVR, 3, 0xFFFFFFFF
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    READ ldrh.w, SYST_CVR, 1
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE strh.w, SYST_CVR, 1, 0x96A5
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    READ ldrh.w, SYST_CVR, 3
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    WRITE strh.w, SYST_CVR, 3, 0xFFFF
    NONZERO SYST_CVR
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
