@ NVIC_IPR0: word stores and loads of PRI_N3, PRI_N2, PRI_N1, PRI_N0.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, NVIC_IPR0, 0, 0x0
    WRITE str.w, NVIC_IPR0, 0, 0xFFFFFFFF
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0xF0F0F0F0
    WRITE str.w, NVIC_IPR0, 0, 0x0
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0x0
    WRITE str.w, NVIC_IPR0, 0, 0xFF000000
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0xF0F0F0F0
    WRITE str.w, NVIC_IPR0, 0, 0xFFFFFF
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0x0
    WRITE str.w, NVIC_IPR0, 0, 0xFF0000
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0xF0F0F0F0
    WRITE str.w, NVIC_IPR0, 0, 0xFF00FFFF
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0x0
    WRITE str.w, NVIC_IPR0, 0, 0xFF00
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0xF0F0F0F0
    WRITE str.w, NVIC_IPR0, 0, 0xFFFF00FF
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0x0
    WRITE str.w, NVIC_IPR0, 0, 0xFF
    LOGREG NVIC_IPR0
    WRITE str.w, NVIC_IPR0, 0, 0xF0F0F0F0
    WRITE str.w, NVIC_IPR0, 0, 0xFFFFFF00
    LOGREG NVIC_IPR0
    END 0
