@ Two pending exceptions, 14 at 0x40 and 15 at each level.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    STORE SHPR3, 0x40400000
    MARK 0x1
    STORE SHPR3, 0x400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x200
    STORE SHPR3, 0x10400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x210
    STORE SHPR3, 0x20400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x220
    STORE SHPR3, 0x30400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x230
    STORE SHPR3, 0x40400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x240
    STORE SHPR3, 0x50400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x250
    STORE SHPR3, 0x60400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x260
    STORE SHPR3, 0x70400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x270
    STORE SHPR3, 0x80400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x280
    STORE SHPR3, 0x90400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x290
    STORE SHPR3, 0xA0400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2A0
    STORE SHPR3, 0xB0400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2B0
    STORE SHPR3, 0xC0400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2C0
    STORE SHPR3, 0xD0400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2D0
    WRITE str.w, SHPR3, 0, 0xE0400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2E0
    WRITE str.w, SHPR3, 0, 0xF0400000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2F0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    bx lr
    HANDLER h_systick
    MARK 0x10F
    LOGREG ICSR
    bx lr
