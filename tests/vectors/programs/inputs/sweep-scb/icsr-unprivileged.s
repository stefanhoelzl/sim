@ ICSR: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    READ ldr.w, ICSR, 0
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    WRITE str.w, ICSR, 0, 0x14000000
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    READ ldrh.w, ICSR, 0
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    WRITE strh.w, ICSR, 0, 0xFFFF
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    READ ldrh.w, ICSR, 2
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    WRITE strh.w, ICSR, 2, 0x1400
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    READ ldrb.w, ICSR, 0
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    WRITE strb.w, ICSR, 0, 0xFF
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    READ ldrb.w, ICSR, 1
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    WRITE strb.w, ICSR, 1, 0xFF
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    READ ldrb.w, ICSR, 2
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    WRITE strb.w, ICSR, 2, 0xFF
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    READ ldrb.w, ICSR, 3
    svc #0
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    SPECIAL control, 1
    WRITE strb.w, ICSR, 3, 0x14
    svc #0
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
