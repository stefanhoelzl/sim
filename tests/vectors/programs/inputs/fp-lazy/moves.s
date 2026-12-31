@ The save by each kind of move between registers, an interrupt's handler for each: LSPACT 1 before, 0 after, and the
@ thread's S0 to S15 and FPSCR in the frame.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE NVIC_ISER0, 0x1F
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    VALUE r4, 0x40400000
    STORE NVIC_ISPR0, 1 << 0
    STORE NVIC_ISPR0, 1 << 1
    STORE NVIC_ISPR0, 1 << 2
    STORE NVIC_ISPR0, 1 << 3
    STORE NVIC_ISPR0, 1 << 4
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_irq0
    MARK 0x100
    LOGREG FPCCR
    vmov s0, r4
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLE s0
    bx lr
    HANDLER h_irq1
    MARK 0x101
    LOGREG FPCCR
    vmov.f32 s1, s16
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLE s1
    bx lr
    HANDLER h_irq2
    MARK 0x102
    LOGREG FPCCR
    vmrs r5, fpscr
    LOGREG FPCCR
    LOGFPFRAME
    LOG r5
    bx lr
    HANDLER h_irq3
    MARK 0x103
    LOGREG FPCCR
    vmsr fpscr, r4
    LOGREG FPCCR
    LOGFPFRAME
    bx lr
    HANDLER h_irq4
    MARK 0x104
    LOGREG FPCCR
    LOGSINGLE s16               @ VSTM
    LOGREG FPCCR
    LOGFPFRAME
    bx lr
