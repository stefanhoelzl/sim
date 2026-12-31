@ MVFR1: word stores and loads of FMAC, FPHP, FPDNaN, FPFtZ.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, MVFR1, 0, 0xFF0000FF
    LOGREG MVFR1
    END 0
