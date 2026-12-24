@ SHPR2 and SHPR3 by one LDRD.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SHPR2, 0, 0x40000000
    WRITE str.w, SHPR3, 0, 0xB0900080
    LDRD_TWO SHPR2
    END 0
