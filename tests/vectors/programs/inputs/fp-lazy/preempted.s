@ PendSV preempts SVCall's handler between the entry and the save: its frame is a basic one, FPCCR keeps the thread's
@ record, and its FP instruction saves the thread's context; the one of SVCall's handler then saves nothing.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE SHPR2, 0x80000000         @ SVCall below PendSV
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    LOGREG FPCCR
    LOGREG FPCAR
    STORE ICSR, 1 << 28             @ PENDSVSET
    LOGREG FPCCR
    LOGCONTROL
    LOGFPFRAME
    SINGLES 0, 15, 0x41000000
    LOGREG FPCCR
    LOGFPFRAME
    bx lr
    HANDLER h_pendsv
    LOG lr
    LOGREG FPCCR
    LOGREG FPCAR
    SINGLES 0, 15, 0x42000000
    LOGREG FPCCR
    bx lr
