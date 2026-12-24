@ NVIC_ISPR2: word stores and loads of SETPEND.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, NVIC_ICPR2, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR2, 0, 0x0
    WRITE str.w, NVIC_ISPR2, 0, 0xFFFFFFFF
    LOGREG NVIC_ISPR2
    WRITE str.w, NVIC_ICPR2, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR2, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR2, 0, 0x0
    LOGREG NVIC_ISPR2
    WRITE str.w, NVIC_ICPR2, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR2, 0, 0x4F3E2D1C
    WRITE str.w, NVIC_ISPR2, 0, 0xB796A584
    LOGREG NVIC_ISPR2
    END 0
