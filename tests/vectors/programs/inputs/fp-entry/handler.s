@ An entry from a handler with a context records THREAD 0, and its frame lies below the handler's.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE SHPR2, 0x80000000         @ SVCall below PendSV
    svc #0
    LOGCONTROL
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    LOG lr
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    STORE ICSR, 1 << 28             @ PENDSVSET
    LOGCONTROL
    LOGSINGLES 0, 31
    LOGSTATUS
    bx lr
    HANDLER h_pendsv
    LOG lr
    mrs r2, msp
    LOG r2
    LOGREG FPCCR
    LOGREG FPCAR
    SINGLES 0, 15, 0x42000000
    LOGFPFRAME
    LOGREG FPCCR
    bx lr
