@ Two nested handlers with a context each: PendSV's saves the one of SVCall's, which saved the thread's, and each return
@ loads the context below it.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE SHPR2, 0x80000000         @ SVCall below PendSV
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGSINGLES 0, 15
    LOGSTATUS
    END 0
    HANDLER h_svcall
    MARK 0xB
    SINGLES 0, 15, 0x41000000
    STATUS 0x10800010
    LOGFPFRAME
    STORE ICSR, 1 << 28             @ PENDSVSET
    MARK 0xB1
    LOGCONTROL
    LOGSINGLES 0, 15
    LOGSTATUS
    LOGREG FPCCR
    bx lr
    HANDLER h_pendsv
    MARK 0xE
    LOG lr
    LOGREG FPCCR
    LOGREG FPCAR
    SINGLES 0, 15, 0x42000000
    STATUS 0x20C00010
    LOGFPFRAME
    LOGREG FPCCR
    bx lr
