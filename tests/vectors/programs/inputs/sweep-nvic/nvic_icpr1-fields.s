@ NVIC_ICPR1: word stores and loads of CLRPEND.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, NVIC_ICPR1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ICPR1, 0, 0xFFFFFFFF
    LOGREG NVIC_ICPR1
    WRITE str.w, NVIC_ICPR1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ICPR1, 0, 0x0
    LOGREG NVIC_ICPR1
    WRITE str.w, NVIC_ICPR1, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR1, 0, 0x4F3E2D1C
    WRITE str.w, NVIC_ICPR1, 0, 0xB796A584
    LOGREG NVIC_ICPR1
    END 0
