@ NVIC_ISER3: word stores and loads of SETENA.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0x0
    WRITE str.w, NVIC_ISER3, 0, 0xFFFFFFFF
    LOGREG NVIC_ISER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0x3FFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0x0
    LOGREG NVIC_ISER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    WRITE str.w, NVIC_ISER3, 0, 0xB796A584
    LOGREG NVIC_ISER3
    END 0
