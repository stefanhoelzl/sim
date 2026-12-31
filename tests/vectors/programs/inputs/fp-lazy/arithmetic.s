@ The save by each kind of FP arithmetic, an interrupt's handler for each, as in moves.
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
    vadd.f32 s0, s16, s18
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLE s0
    bx lr
    HANDLER h_irq1
    MARK 0x101
    LOGREG FPCCR
    vdiv.f32 s0, s18, s18
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLE s0
    bx lr
    HANDLER h_irq2
    MARK 0x102
    LOGREG FPCCR
    vcmp.f32 s16, s18
    LOGREG FPCCR
    LOGFPFRAME
    LOGSTATUS
    bx lr
    HANDLER h_irq3
    MARK 0x103
    LOGREG FPCCR
    vcvt.s32.f32 s0, s16
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLE s0
    bx lr
    HANDLER h_irq4
    MARK 0x104
    LOGREG FPCCR
    cmp r4, #1                      @ R4 is 0
    vseleq.f32 s0, s16, s18
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLE s0
    bx lr
    HANDLER h_irq5
    MARK 0x105
    LOGREG FPCCR
    vrintz.f32 s0, s16
    LOGREG FPCCR
    LOGFPFRAME
    LOGSINGLE s0
    bx lr
