@ NVIC_ICPR0: word stores and loads of CLRPEND.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, NVIC_ICPR0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ICPR0, 0, 0xFFFFFFFF
    LOGREG NVIC_ICPR0
    WRITE str.w, NVIC_ICPR0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ICPR0, 0, 0x0
    LOGREG NVIC_ICPR0
    WRITE str.w, NVIC_ICPR0, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR0, 0, 0x4F3E2D1C
    WRITE str.w, NVIC_ICPR0, 0, 0xB796A584
    LOGREG NVIC_ICPR0
    END 0
