@ MVFR2: word stores and loads of FPMisc.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, MVFR2, 0, 0xF0
    LOGREG MVFR2
    END 0
