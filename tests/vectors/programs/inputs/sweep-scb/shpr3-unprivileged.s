@ SHPR3: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    READ ldr.w, SHPR3, 0
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    WRITE str.w, SHPR3, 0, 0xB796A584
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    READ ldrh.w, SHPR3, 0
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    WRITE strh.w, SHPR3, 0, 0xA584
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    READ ldrh.w, SHPR3, 2
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    WRITE strh.w, SHPR3, 2, 0xB796
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    READ ldrb.w, SHPR3, 0
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    WRITE strb.w, SHPR3, 0, 0x84
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    READ ldrb.w, SHPR3, 1
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    WRITE strb.w, SHPR3, 1, 0xFF
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    READ ldrb.w, SHPR3, 2
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    WRITE strb.w, SHPR3, 2, 0x96
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    READ ldrb.w, SHPR3, 3
    svc #0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    SPECIAL control, 1
    WRITE strb.w, SHPR3, 3, 0xB7
    svc #0
    LOGREG SHPR3
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
