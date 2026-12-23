@ The line of interrupt 49, disabled and so inactive: high, it pends, and a clear while it is high doesn't last; low, the
@ pending state stays, and a clear lasts; and a pulse pends.
    .include "common.inc"
    PROGRAM
    MARK 0x10
    LOGREG NVIC_ISPR1
    LINE 1
    MARK 0x11                       @ high
    LOGREG NVIC_ISPR1
    STORE NVIC_ICPR1, 1 << 17
    MARK 0x12                       @ cleared while high
    LOGREG NVIC_ISPR1
    LINE 0
    MARK 0x13                       @ low
    LOGREG NVIC_ISPR1
    STORE NVIC_ICPR1, 1 << 17
    MARK 0x14                       @ cleared while low
    LOGREG NVIC_ISPR1
    LINE 1
    LINE 0
    MARK 0x15                       @ a pulse
    LOGREG NVIC_ISPR1
    END 0
