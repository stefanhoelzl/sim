@ SHPR2: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldr.w, SHPR2, 0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE str.w, SHPR2, 0, 0xB796A584
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldrh.w, SHPR2, 0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE strh.w, SHPR2, 0, 0xFFFF
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldrh.w, SHPR2, 2
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE strh.w, SHPR2, 2, 0xB796
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldrb.w, SHPR2, 0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE strb.w, SHPR2, 0, 0xFF
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldrb.w, SHPR2, 1
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE strb.w, SHPR2, 1, 0xFF
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldrb.w, SHPR2, 2
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE strb.w, SHPR2, 2, 0xFF
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    READ ldrb.w, SHPR2, 3
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE strb.w, SHPR2, 3, 0xB7
    LOGREG SHPR2
    bx lr
