@ Two pending exceptions, 14 at 0xC0 and 15 at each level.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    STORE SHPR3, 0xC0C00000
    MARK 0x1
    STORE SHPR3, 0xC00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x200
    STORE SHPR3, 0x10C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x210
    STORE SHPR3, 0x20C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x220
    STORE SHPR3, 0x30C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x230
    STORE SHPR3, 0x40C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x240
    STORE SHPR3, 0x50C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x250
    STORE SHPR3, 0x60C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x260
    STORE SHPR3, 0x70C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x270
    STORE SHPR3, 0x80C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x280
    STORE SHPR3, 0x90C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x290
    STORE SHPR3, 0xA0C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2A0
    STORE SHPR3, 0xB0C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2B0
    STORE SHPR3, 0xC0C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2C0
    STORE SHPR3, 0xD0C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2D0
    WRITE str.w, SHPR3, 0, 0xE0C00000
    cpsid i
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0x2E0
    WRITE str.w, SHPR3, 0, 0xF0C00000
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
