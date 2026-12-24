@ Interrupt 125, disabled in its handler, stays active until its return.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR31, 0, 0x8080
    WRITE str.w, NVIC_ISER3, 0, 0x30000000
    MARK 1
    WRITE str.w, NVIC_ISPR3, 0, 0x20000000
    MARK 2
    LOGREG NVIC_ISPR3
    LOGREG ICSR
    END 0
    HANDLER h_irq125
    MARK 3
    WRITE str.w, NVIC_ICER3, 0, 0x20000000
    LOGREG NVIC_ISER3
    LOGREG ICSR
    WRITE str.w, NVIC_ISPR3, 0, 0x20000000
    LOGREG NVIC_ISPR3
    LOGREG ICSR
    WRITE str.w, NVIC_ISPR3, 0, 0x10000000
    MARK 4
    LOGREG ICSR
    bx lr
    HANDLER h_irq124
    MARK 5
    LOGREG ICSR
    bx lr
