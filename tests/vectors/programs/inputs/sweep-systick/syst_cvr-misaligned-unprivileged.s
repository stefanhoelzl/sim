@ SYST_CVR: a load and a store of each width at each place that the width doesn't divide, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    READ ldr.w, SYST_CVR, 1
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    WRITE str.w, SYST_CVR, 1, 0xB796A5
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    READ ldr.w, SYST_CVR, 2
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    WRITE str.w, SYST_CVR, 2, 0xB796
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    READ ldr.w, SYST_CVR, 3
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    WRITE str.w, SYST_CVR, 3, 0xFFFFFFFF
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    READ ldrh.w, SYST_CVR, 1
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    WRITE strh.w, SYST_CVR, 1, 0x96A5
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    READ ldrh.w, SYST_CVR, 3
    svc #0
    NONZERO SYST_CVR
    HOLD_COUNT
    NONZERO SYST_CVR
    SPECIAL control, 1
    WRITE strh.w, SYST_CVR, 3, 0xFFFF
    svc #0
    NONZERO SYST_CVR
    STOP_TIMER
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
