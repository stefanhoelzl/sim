@ CLRONRET clears the first handler's S0 to S15 and FPSCR before the second handler of a tail chain runs.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 0xD0000000         @ ASPEN, LSPEN, CLRONRET
    STORE SHPR3, 0x00C00000         @ PendSV
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    END 0
    HANDLER h_svcall
    MARK 0xB
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    STORE ICSR, 1 << 28             @ PENDSVSET
    bx lr
    HANDLER h_pendsv
    MARK 0xE
    LOG lr
    LOGREG FPCCR
    LOGSINGLES 0, 31
    bx lr
