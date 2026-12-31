@ An entry with an FP context and LSPEN 1 reserves the frame's FP words and records the save in FPCCR and FPCAR; the
@ handler's first FP instruction saves S0 to S15 and FPSCR there, and makes the handler's own context.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 1 << 25
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    VALUE r0, 0x10203040
    VALUE r1, 0x11213141
    VALUE r12, 0x12223242
    VALUE r2, 0x13233343
    VALUE r3, 0x14243444
    svc #0
    LOGCONTROL
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    LOG lr
    mrs r2, msp
    LOG r2
    LOGFRAME
    LOGREG FPCCR
    LOGREG FPCAR
    LOGCONTROL
    LOGFPFRAME
    LOGSTATUS
    LOGCONTROL
    LOGREG FPCCR
    LOGFPFRAME
    SINGLES 0, 31, 0x41000000
    LOGREG FPCCR
    bx lr
