@ Two pending exceptions, 56 at 0x20 and 57 at each level.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x2020
    STORE NVIC_ISER1, 0x300
    MARK 0x1
    STORE NVIC_IPR10, 0x20
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x200
    STORE NVIC_IPR10, 0x1020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x210
    STORE NVIC_IPR10, 0x2020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x220
    STORE NVIC_IPR10, 0x3020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x230
    STORE NVIC_IPR10, 0x4020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x240
    STORE NVIC_IPR10, 0x5020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x250
    STORE NVIC_IPR10, 0x6020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x260
    STORE NVIC_IPR10, 0x7020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x270
    STORE NVIC_IPR10, 0x8020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x280
    STORE NVIC_IPR10, 0x9020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x290
    STORE NVIC_IPR10, 0xA020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2A0
    STORE NVIC_IPR10, 0xB020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2B0
    STORE NVIC_IPR10, 0xC020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2C0
    STORE NVIC_IPR10, 0xD020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2D0
    STORE NVIC_IPR10, 0xE020
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2E0
    STORE NVIC_IPR10, 0xF020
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
