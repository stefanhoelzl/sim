@ NVIC_ICER0: word stores and loads of CLRENA.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, NVIC_ICER0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ICER0, 0, 0xFFFFFFFF
    LOGREG NVIC_ICER0
    WRITE str.w, NVIC_ICER0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ICER0, 0, 0x0
    LOGREG NVIC_ICER0
    WRITE str.w, NVIC_ICER0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER0, 0, 0x4F3E2D1C
    WRITE str.w, NVIC_ICER0, 0, 0xB796A584
    LOGREG NVIC_ICER0
    END 0
