@ Two pending exceptions, 56 at 0x90 and 57 at each level.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x9090
    STORE NVIC_ISER1, 0x300
    MARK 0x1
    STORE NVIC_IPR10, 0x90
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x200
    STORE NVIC_IPR10, 0x1090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x210
    STORE NVIC_IPR10, 0x2090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x220
    STORE NVIC_IPR10, 0x3090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x230
    STORE NVIC_IPR10, 0x4090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x240
    STORE NVIC_IPR10, 0x5090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x250
    STORE NVIC_IPR10, 0x6090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x260
    STORE NVIC_IPR10, 0x7090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x270
    STORE NVIC_IPR10, 0x8090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x280
    STORE NVIC_IPR10, 0x9090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x290
    STORE NVIC_IPR10, 0xA090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2A0
    STORE NVIC_IPR10, 0xB090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2B0
    STORE NVIC_IPR10, 0xC090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2C0
    STORE NVIC_IPR10, 0xD090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2D0
    STORE NVIC_IPR10, 0xE090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2E0
    STORE NVIC_IPR10, 0xF090
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2F0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    bx lr
    HANDLER h_irq41
    MARK 0x139
    LOGREG ICSR
    bx lr
