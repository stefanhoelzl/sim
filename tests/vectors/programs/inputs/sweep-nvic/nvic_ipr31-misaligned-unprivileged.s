@ NVIC_IPR31: a load and a store of each width at each place that the width doesn't divide, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    READ ldr.w, NVIC_IPR31, 1
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    WRITE str.w, NVIC_IPR31, 1, 0xB796A5
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    READ ldr.w, NVIC_IPR31, 2
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    WRITE str.w, NVIC_IPR31, 2, 0xFFFFFFFF
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    READ ldr.w, NVIC_IPR31, 3
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    WRITE str.w, NVIC_IPR31, 3, 0xFFFFFFFF
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    READ ldrh.w, NVIC_IPR31, 1
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    WRITE strh.w, NVIC_IPR31, 1, 0x96A5
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    READ ldrh.w, NVIC_IPR31, 3
    svc #0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    SPECIAL control, 1
    WRITE strh.w, NVIC_IPR31, 3, 0xFFFF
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
