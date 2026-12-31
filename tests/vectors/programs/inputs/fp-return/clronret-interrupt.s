@ As clronret, at the return from an interrupt's handler.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 0xD0000000         @ ASPEN, LSPEN, CLRONRET
    STORE NVIC_ISER0, 1 << 3
    STORE NVIC_ISPR0, 1 << 3
    LOGCONTROL
    END 0
    HANDLER h_irq3
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    bx lr
