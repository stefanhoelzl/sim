@ SHPR2: word stores and loads of PRI_11.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, SHPR2, 0, 0x0
    WRITE str.w, SHPR2, 0, 0xFFFFFFFF
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0xF0000000
    WRITE str.w, SHPR2, 0, 0x0
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0x0
    WRITE str.w, SHPR2, 0, 0xFF000000
    LOGREG SHPR2
    WRITE str.w, SHPR2, 0, 0xF0000000
    WRITE str.w, SHPR2, 0, 0x0
    LOGREG SHPR2
    END 0
