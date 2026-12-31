@ A return with FType 0 to Handler mode while the handler's save is pending: it ends the save and loads nothing.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE SHPR2, 0x80000000         @ SVCall below PendSV
    svc #0
    END 0
    HANDLER h_svcall
    SINGLES 0, 15, 0x41000000
    STATUS 0x10800010
    STORE ICSR, 1 << 28             @ PENDSVSET
    LOGREG FPCCR
    LOGCONTROL
    LOGSINGLES 0, 15
    LOGSTATUS
    bx lr
    HANDLER h_pendsv
    LOG lr
    LOGREG FPCCR
    bx lr
