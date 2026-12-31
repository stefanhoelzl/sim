@ The same switch with one thread that has no FP context: PendSV saves and loads the other's alone.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE SHPR3, 0x00F00000         @ PendSV, the lowest priority
    SPECIAL control, 2              @ SPSEL
    THREAD 0x700, 1f
    movw r4, #0xA4
    movw r9, #0xA9
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STORE ICSR, 1 << 28             @ PENDSVSET, to the second thread
    MARK 0xA1
    LOG r4
    LOG r9
    LOGCONTROL
    LOGREG FPCCR
    LOGSINGLES 0, 31
    LOGSTATUS
    STORE ICSR, 1 << 28
    MARK 0xA2
    LOG r4
    LOG r9
    LOGCONTROL
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
1:  MARK 0xB1
    LOG r0
    LOGCONTROL
    LOGREG FPCCR
    movw r4, #0xB4
    movw r9, #0xB9
    STORE ICSR, 1 << 28             @ to the first
    MARK 0xB2
    LOG r4
    LOG r9
    LOGCONTROL
    LOGREG FPCCR
    STORE ICSR, 1 << 28
    END 1
    HANDLER h_pendsv
    SWITCH
