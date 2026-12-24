@ SHPR3: word stores and loads of PRI_15, PRI_14, PRI_12.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, SHPR3, 0, 0x0
    WRITE str.w, SHPR3, 0, 0xFFFFFFFF
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0xF0F000F0
    WRITE str.w, SHPR3, 0, 0x0
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x0
    WRITE str.w, SHPR3, 0, 0xFF000000
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0xF0F000F0
    WRITE str.w, SHPR3, 0, 0xFF00FF
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x0
    WRITE str.w, SHPR3, 0, 0xFF0000
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0xF0F000F0
    WRITE str.w, SHPR3, 0, 0xFF0000FF
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0x0
    WRITE str.w, SHPR3, 0, 0xFF
    LOGREG SHPR3
    WRITE str.w, SHPR3, 0, 0xF0F000F0
    WRITE str.w, SHPR3, 0, 0xFFFF0000
    LOGREG SHPR3
    END 0
