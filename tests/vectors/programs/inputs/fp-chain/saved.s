@ A tail chain from a handler that saved the thread's context: the second handler has no context, its first FP
@ instruction makes one and saves nothing, and the last return loads the thread's.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 1 << 25
    STORE SHPR3, 0x00C00000         @ PendSV
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    END 0
    HANDLER h_svcall
    MARK 0xB
    SINGLES 0, 15, 0x41000000
    STATUS 0x10800010
    STORE ICSR, 1 << 28             @ PENDSVSET
    bx lr
    HANDLER h_pendsv
    MARK 0xE
    LOG lr
    LOGREG FPCCR
    LOGCONTROL
    LOGSTATUS
    LOGCONTROL
    LOGSINGLES 0, 15
    LOGFPFRAME
    bx lr
