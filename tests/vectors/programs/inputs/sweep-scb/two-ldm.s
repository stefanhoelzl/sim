@ SHPR1 and SHPR2 by one LDM.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SHPR1, 0, 0x302010
    WRITE str.w, SHPR2, 0, 0xB0000000
    LDM_TWO SHPR1
    END 0
