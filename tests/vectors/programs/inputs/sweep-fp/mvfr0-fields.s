@ MVFR0: word stores and loads of FPRound, FPSqrt, FPDivide, FPDP, FPSP, SIMDReg.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, MVFR0, 0, 0xF0FF0FFF
    LOGREG MVFR0
    END 0
