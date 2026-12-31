@ CPACR: word stores and loads of CP11 and CP10.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, CPACR, 0, 0x0
    WRITE str.w, CPACR, 0, 0xFFFFFFFF
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0xF00000
    WRITE str.w, CPACR, 0, 0x0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x0
    WRITE str.w, CPACR, 0, 0xF00000
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0xF00000
    WRITE str.w, CPACR, 0, 0x0
    LOGREG CPACR
    END 0
