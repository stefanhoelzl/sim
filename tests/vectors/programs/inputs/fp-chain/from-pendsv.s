@ A tail chain from PendSV's handler to SysTick's, without an FP instruction: the second handler has the thread's
@ FP frame, FType 0, and its save still pending, and the last return finds the context in the registers.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STORE ICSR, 1 << 28             @ PENDSVSET
    LOGCONTROL
    LOGREG FPCCR
    LOGSTACK 0x1FB8, 17
    END 0
    HANDLER h_pendsv
    MARK 0xE
    LOG lr
    LOGREG FPCCR
    STORE ICSR, 1 << 26             @ PENDSTSET
    bx lr
    HANDLER h_systick
    MARK 0xF
    LOG lr
    mrs r2, msp
    LOG r2
    LOGREG FPCCR
    LOGREG FPCAR
    LOGCONTROL
    bx lr
