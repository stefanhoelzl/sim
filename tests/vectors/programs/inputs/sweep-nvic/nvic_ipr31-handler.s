@ NVIC_IPR31: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldr.w, NVIC_IPR31, 0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE str.w, NVIC_IPR31, 0, 0xB796A584
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldrh.w, NVIC_IPR31, 0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE strh.w, NVIC_IPR31, 0, 0xA584
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldrh.w, NVIC_IPR31, 2
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE strh.w, NVIC_IPR31, 2, 0xFFFF
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldrb.w, NVIC_IPR31, 0
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE strb.w, NVIC_IPR31, 0, 0x84
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldrb.w, NVIC_IPR31, 1
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE strb.w, NVIC_IPR31, 1, 0xA5
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldrb.w, NVIC_IPR31, 2
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE strb.w, NVIC_IPR31, 2, 0xFF
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    READ ldrb.w, NVIC_IPR31, 3
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_IPR31, 0, 0x2010
    WRITE strb.w, NVIC_IPR31, 3, 0xFF
    LOGREG NVIC_IPR31
    bx lr
