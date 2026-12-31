@ FPCAR: word stores and loads of ADDRESS.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, FPCAR, 0, 0x0
    WRITE str.w, FPCAR, 0, 0xFFFFFFFF
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0xFFFFFFF8
    WRITE str.w, FPCAR, 0, 0x0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x0
    WRITE str.w, FPCAR, 0, 0xFFFFFFF8
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0xFFFFFFF8
    WRITE str.w, FPCAR, 0, 0x0
    LOGREG FPCAR
    END 0
