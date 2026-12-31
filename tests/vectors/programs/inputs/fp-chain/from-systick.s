@ A tail chain from SysTick's handler to interrupt 3's, without an FP instruction: the second handler has the thread's
@ FP frame, FType 0, and its save still pending, and the last return finds the context in the registers.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE NVIC_ISER0, 1 << 3
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STORE ICSR, 1 << 26             @ PENDSTSET
    LOGCONTROL
    LOGREG FPCCR
    LOGSTACK 0x1FB8, 17
    END 0
    HANDLER h_systick
    MARK 0xF
    LOG lr
    LOGREG FPCCR
    STORE NVIC_ISPR0, 1 << 3
    bx lr
    HANDLER h_irq3
    MARK 0x13
    LOG lr
    mrs r2, msp
    LOG r2
    LOGREG FPCCR
    LOGREG FPCAR
    LOGCONTROL
    bx lr
