@ Two pending exceptions, 56 at 0xF0 and 57 at each level.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0xF0F0
    STORE NVIC_ISER1, 0x300
    MARK 0x1
    STORE NVIC_IPR10, 0xF0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x200
    STORE NVIC_IPR10, 0x10F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x210
    STORE NVIC_IPR10, 0x20F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x220
    STORE NVIC_IPR10, 0x30F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x230
    STORE NVIC_IPR10, 0x40F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x240
    STORE NVIC_IPR10, 0x50F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x250
    STORE NVIC_IPR10, 0x60F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x260
    STORE NVIC_IPR10, 0x70F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x270
    STORE NVIC_IPR10, 0x80F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x280
    STORE NVIC_IPR10, 0x90F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x290
    STORE NVIC_IPR10, 0xA0F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2A0
    STORE NVIC_IPR10, 0xB0F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2B0
    STORE NVIC_IPR10, 0xC0F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2C0
    STORE NVIC_IPR10, 0xD0F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2D0
    STORE NVIC_IPR10, 0xE0F0
    cpsid i
    STORE NVIC_ISPR1, 0x300
    UNMASK i
    MARK 0x2E0
    STORE NVIC_IPR10, 0xF0F0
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
