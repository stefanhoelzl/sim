@ FPDSCR: a load and a store of each width at each place that the width doesn't divide, in privileged Thread mode.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldr.w, FPDSCR, 1
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE str.w, FPDSCR, 1, 0x58000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldr.w, FPDSCR, 2
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE str.w, FPDSCR, 2, 0x580
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldr.w, FPDSCR, 3
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE str.w, FPDSCR, 3, 0x5
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldrh.w, FPDSCR, 1
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE strh.w, FPDSCR, 1, 0x8000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldrh.w, FPDSCR, 3
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE strh.w, FPDSCR, 3, 0x5
    LOGREG FPDSCR
    END 0
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
