@ FPDSCR: a load and a store of each width at each place, in privileged Thread mode.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldr.w, FPDSCR, 0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE str.w, FPDSCR, 0, 0x5800000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldrh.w, FPDSCR, 0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE strh.w, FPDSCR, 0, 0xFFFF
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldrh.w, FPDSCR, 2
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE strh.w, FPDSCR, 2, 0x580
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldrb.w, FPDSCR, 0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE strb.w, FPDSCR, 0, 0xFF
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldrb.w, FPDSCR, 1
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE strb.w, FPDSCR, 1, 0xFF
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldrb.w, FPDSCR, 2
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE strb.w, FPDSCR, 2, 0x80
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    READ ldrb.w, FPDSCR, 3
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    WRITE strb.w, FPDSCR, 3, 0x5
    LOGREG FPDSCR
    END 0
