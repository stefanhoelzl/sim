@ NVIC_IPR31: a single fault, which alone shows BFAR.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    WRITE strh.w, NVIC_IPR31, 2, 0xF0F0
    svc #0
    LOGREG NVIC_IPR31
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
