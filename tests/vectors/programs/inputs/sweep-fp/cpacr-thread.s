@ CPACR: a load and a store of each width at each place, in privileged Thread mode.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, CPACR, 0, 0x500000
    READ ldr.w, CPACR, 0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE str.w, CPACR, 0, 0xF00000
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldrh.w, CPACR, 0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE strh.w, CPACR, 0, 0xFFFF
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldrh.w, CPACR, 2
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE strh.w, CPACR, 2, 0xF0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldrb.w, CPACR, 0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE strb.w, CPACR, 0, 0xFF
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldrb.w, CPACR, 1
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE strb.w, CPACR, 1, 0xFF
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldrb.w, CPACR, 2
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE strb.w, CPACR, 2, 0xF0
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    READ ldrb.w, CPACR, 3
    LOGREG CPACR
    WRITE str.w, CPACR, 0, 0x500000
    WRITE strb.w, CPACR, 3, 0xFF
    LOGREG CPACR
    END 0
