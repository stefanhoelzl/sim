@ ICSR: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x14000000
    READ ldr.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x14000000
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x14000000
    READ ldrh.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE strh.w, ICSR, 0, 0xFFFF
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x14000000
    READ ldrh.w, ICSR, 2
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE strh.w, ICSR, 2, 0x1400
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x14000000
    READ ldrb.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE strb.w, ICSR, 0, 0xFF
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x14000000
    READ ldrb.w, ICSR, 1
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE strb.w, ICSR, 1, 0xFF
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x14000000
    READ ldrb.w, ICSR, 2
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE strb.w, ICSR, 2, 0xFF
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x14000000
    READ ldrb.w, ICSR, 3
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE strb.w, ICSR, 3, 0x14
    LOGREG ICSR
    bx lr
