@ Interrupt 0, disabled in its handler, stays active until its return.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR0, 0, 0x8080
    WRITE str.w, NVIC_ISER0, 0, 0x3
    MARK 1
    WRITE str.w, NVIC_ISPR0, 0, 0x1
    MARK 2
    LOGREG NVIC_ISPR0
    LOGREG ICSR
    END 0
    HANDLER h_irq0
    MARK 3
    WRITE str.w, NVIC_ICER0, 0, 0x1
    LOGREG NVIC_ISER0
    LOGREG ICSR
    WRITE str.w, NVIC_ISPR0, 0, 0x1
    LOGREG NVIC_ISPR0
    LOGREG ICSR
    WRITE str.w, NVIC_ISPR0, 0, 0x2
    MARK 4
    LOGREG ICSR
    bx lr
    HANDLER h_irq1
    MARK 5
    LOGREG ICSR
    bx lr
