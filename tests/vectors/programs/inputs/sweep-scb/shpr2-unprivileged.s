@ SHPR2: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    READ ldr.w, SHPR2, 0
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    WRITE str.w, SHPR2, 0, 0xB796A584
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    READ ldrh.w, SHPR2, 0
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    WRITE strh.w, SHPR2, 0, 0xFFFF
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    READ ldrh.w, SHPR2, 2
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    WRITE strh.w, SHPR2, 2, 0xB796
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    READ ldrb.w, SHPR2, 0
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    WRITE strb.w, SHPR2, 0, 0xFF
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    READ ldrb.w, SHPR2, 1
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    WRITE strb.w, SHPR2, 1, 0xFF
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    READ ldrb.w, SHPR2, 2
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    WRITE strb.w, SHPR2, 2, 0xFF
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    READ ldrb.w, SHPR2, 3
    svc #0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    SPECIAL control, 1
    WRITE strb.w, SHPR2, 3, 0xB7
    svc #0
    LOGREG SHPR2
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
