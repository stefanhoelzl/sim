@ SHPR1: word stores and loads of PRI_6, PRI_5, PRI_4.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, SHPR1, 0, 0x0
    WRITE str.w, SHPR1, 0, 0xFFFFFFFF
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0xF0F0F0
    WRITE str.w, SHPR1, 0, 0x0
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x0
    WRITE str.w, SHPR1, 0, 0xFF0000
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0xF0F0F0
    WRITE str.w, SHPR1, 0, 0xFFFF
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x0
    WRITE str.w, SHPR1, 0, 0xFF00
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0xF0F0F0
    WRITE str.w, SHPR1, 0, 0xFF00FF
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0x0
    WRITE str.w, SHPR1, 0, 0xFF
    LOGREG SHPR1
    WRITE str.w, SHPR1, 0, 0xF0F0F0
    WRITE str.w, SHPR1, 0, 0xFFFF00
    LOGREG SHPR1
    END 0
