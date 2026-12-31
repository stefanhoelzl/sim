@ FPDSCR: word stores and loads of AHP, DN, FZ, RMode.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, FPDSCR, 0, 0x0
    WRITE str.w, FPDSCR, 0, 0xFFFFFFFF
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x7C00000
    WRITE str.w, FPDSCR, 0, 0x0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x0
    WRITE str.w, FPDSCR, 0, 0x4000000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x7C00000
    WRITE str.w, FPDSCR, 0, 0x3C00000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x0
    WRITE str.w, FPDSCR, 0, 0x2000000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x7C00000
    WRITE str.w, FPDSCR, 0, 0x5C00000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x0
    WRITE str.w, FPDSCR, 0, 0x1000000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x7C00000
    WRITE str.w, FPDSCR, 0, 0x6C00000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x0
    WRITE str.w, FPDSCR, 0, 0xC00000
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x7C00000
    WRITE str.w, FPDSCR, 0, 0x7000000
    LOGREG FPDSCR
    END 0
