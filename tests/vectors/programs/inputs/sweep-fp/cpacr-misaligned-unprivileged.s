@ CPACR: a load and a store of each width at each place that the width doesn't divide, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldr.w, CPACR, 1
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE str.w, CPACR, 1, 0xF000
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldr.w, CPACR, 2
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE str.w, CPACR, 2, 0xF0
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldr.w, CPACR, 3
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE str.w, CPACR, 3, 0xFFFFFFFF
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldrh.w, CPACR, 1
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE strh.w, CPACR, 1, 0xF000
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    READ ldrh.w, CPACR, 3
    svc #0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    SPECIAL control, 1
    WRITE strh.w, CPACR, 3, 0xFFFF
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
