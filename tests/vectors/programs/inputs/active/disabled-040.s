@ Interrupt 40, disabled in its handler, stays active until its return.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR10, 0, 0x8080
    WRITE str.w, NVIC_ISER1, 0, 0x300
    MARK 1
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    MARK 2
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    MARK 3
    WRITE str.w, NVIC_ICER1, 0, 0x100
    LOGREG NVIC_ISER1
    LOGREG ICSR
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    WRITE str.w, NVIC_ISPR1, 0, 0x200
    MARK 4
    LOGREG ICSR
    bx lr
    HANDLER h_irq41
    MARK 5
    LOGREG ICSR
    bx lr
