@ FPDSCR: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    READ ldr.w, FPDSCR, 0
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    WRITE str.w, FPDSCR, 0, 0x5800000
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    READ ldrh.w, FPDSCR, 0
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    WRITE strh.w, FPDSCR, 0, 0xFFFF
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    READ ldrh.w, FPDSCR, 2
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    WRITE strh.w, FPDSCR, 2, 0x580
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    READ ldrb.w, FPDSCR, 0
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    WRITE strb.w, FPDSCR, 0, 0xFF
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    READ ldrb.w, FPDSCR, 1
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    WRITE strb.w, FPDSCR, 1, 0xFF
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    READ ldrb.w, FPDSCR, 2
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    WRITE strb.w, FPDSCR, 2, 0x80
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    READ ldrb.w, FPDSCR, 3
    svc #0
    LOGREG FPDSCR
    WRITE str.w, FPDSCR, 0, 0x2400000
    SPECIAL control, 1
    WRITE strb.w, FPDSCR, 3, 0x5
    svc #0
    LOGREG FPDSCR
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
