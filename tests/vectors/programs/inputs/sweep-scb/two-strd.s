@ SHPR1 and SHPR2 by one STRD.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    STRD_TWO SHPR1, 0x4F3E2D1C, 0xB796A584
    LOGREG SHPR1
    LOGREG SHPR2
    END 0
