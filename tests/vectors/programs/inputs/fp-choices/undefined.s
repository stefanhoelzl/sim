@ An UNDEFINED FP word with the thread's save pending: whether it makes the save and a context before its UNDEFINSTR.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    END 0
    HANDLER h_svcall
    FP_WORD 0xEE300B00
    LOGREG FPCCR
    LOGCONTROL
    LOGFPFRAME
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    STEP_OVER
    bx lr
