@ SHPR2 and SHPR3 by one STM.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    STM_TWO SHPR2, 0x4F3E2D1C, 0xB796A584
    LOGREG SHPR2
    LOGREG SHPR3
    END 0
