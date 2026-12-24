@ ICSR: a load of each width at each place, with interrupt 40 pending.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x4000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldr.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x4000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrh.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x4000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrh.w, ICSR, 2
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x4000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrb.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x4000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrb.w, ICSR, 1
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x4000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrb.w, ICSR, 2
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, ICSR, 0, 0x4000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrb.w, ICSR, 3
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldr.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrh.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrh.w, ICSR, 2
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrb.w, ICSR, 0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrb.w, ICSR, 1
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrb.w, ICSR, 2
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE str.w, NVIC_ISER1, 0, 0x100
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    READ ldrb.w, ICSR, 3
    LOGREG ICSR
    END 0
