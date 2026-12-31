@ Stores of a byte and of a halfword to FPCCR, UNPREDICTABLE, over SPLIMVIOL, bit 9, at 1 and at 0: which of them write
@ it.
    .include "fp.inc"
    PROGRAM
    WRITE str.w, FPCCR, 0, 0x00000772
    WRITE strb.w, FPCCR, 0, 0x00
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x00000772
    WRITE strb.w, FPCCR, 0, 0xFF
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x00000000
    WRITE strb.w, FPCCR, 0, 0xFF
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x00000772
    WRITE strb.w, FPCCR, 1, 0x00
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x00000000
    WRITE strb.w, FPCCR, 1, 0x07
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x00000772
    WRITE strh.w, FPCCR, 0, 0x0000
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x00000772
    WRITE strh.w, FPCCR, 2, 0xFFFF
    LOGREG FPCCR
    WRITE str.w, FPCCR, 0, 0x00000772
    WRITE strb.w, FPCCR, 3, 0xFF
    LOGREG FPCCR
    END 0
