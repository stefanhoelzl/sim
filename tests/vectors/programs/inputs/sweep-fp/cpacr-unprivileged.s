@ CPACR: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldr.w, CPACR, 0
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE str.w, CPACR, 0, 0xF00000
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldrh.w, CPACR, 0
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE strh.w, CPACR, 0, 0xFFFF
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldrh.w, CPACR, 2
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE strh.w, CPACR, 2, 0xF0
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldrb.w, CPACR, 0
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE strb.w, CPACR, 0, 0xFF
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldrb.w, CPACR, 1
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE strb.w, CPACR, 1, 0xFF
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldrb.w, CPACR, 2
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE strb.w, CPACR, 2, 0xF0
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldrb.w, CPACR, 3
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE strb.w, CPACR, 3, 0xFF
    svc #0
    LOGREG CPACR
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
