@ The save by each FP load and store, an interrupt's handler for each, as in moves; each load takes what a store before
@ it left in the data window.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE NVIC_ISER0, 0x3F
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STORE NVIC_ISPR0, 1 << 0
    STORE NVIC_ISPR0, 1 << 1
    STORE NVIC_ISPR0, 1 << 2
    STORE NVIC_ISPR0, 1 << 3
    STORE NVIC_ISPR0, 1 << 4
    STORE NVIC_ISPR0, 1 << 5
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_irq0
    MARK 0x100
    LOGREG FPCCR
    VSTR_PAGE s16, 0x10
    LOGREG FPCCR
    LOGFPFRAME
    LOGPAGE 0x10, 1
    bx lr
    HANDLER h_irq1
    MARK 0x101
    LOGREG FPCCR
    VLDR_PAGE s0, 0x10
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLE s0
    bx lr
    HANDLER h_irq2
    MARK 0x102
    LOGREG FPCCR
    VSTM_PAGE 0x20, 16, 19
    LOGREG FPCCR
    LOGFPFRAME
    LOGPAGE 0x20, 4
    bx lr
    HANDLER h_irq3
    MARK 0x103
    LOGREG FPCCR
    VLDM_PAGE 0x20, 0, 3
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLES 0, 3
    bx lr
    HANDLER h_irq4
    MARK 0x104
    LOGREG FPCCR
    VPUSH_PAGE 0x40, 20, 22
    LOGREG FPCCR
    LOGFPFRAME
    LOGPAGE 0x40, 3
    bx lr
    HANDLER h_irq5
    MARK 0x105
    LOGREG FPCCR
    VPOP_PAGE 0x40, 0, 2
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLES 0, 2
    bx lr
