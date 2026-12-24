@ NVIC_ICER1: word stores and loads of CLRENA.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, NVIC_ICER1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ICER1, 0, 0xFFFFFFFF
    LOGREG NVIC_ICER1
    WRITE str.w, NVIC_ICER1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ICER1, 0, 0x0
    LOGREG NVIC_ICER1
    WRITE str.w, NVIC_ICER1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER1, 0, 0x4F3E2D1C
    WRITE str.w, NVIC_ICER1, 0, 0xB796A584
    LOGREG NVIC_ICER1
    END 0
