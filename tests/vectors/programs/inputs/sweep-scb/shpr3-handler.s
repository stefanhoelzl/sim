@ SHPR3: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldr.w, SHPR3, 0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE str.w, SHPR3, 0, 0xB796A584
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldrh.w, SHPR3, 0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE strh.w, SHPR3, 0, 0xA584
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldrh.w, SHPR3, 2
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE strh.w, SHPR3, 2, 0xB796
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldrb.w, SHPR3, 0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE strb.w, SHPR3, 0, 0x84
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldrb.w, SHPR3, 1
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE strb.w, SHPR3, 1, 0xFF
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldrb.w, SHPR3, 2
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE strb.w, SHPR3, 2, 0x96
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    READ ldrb.w, SHPR3, 3
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x40300010
    WRITE strb.w, SHPR3, 3, 0xB7
    LOGREG SHPR3
    bx lr
