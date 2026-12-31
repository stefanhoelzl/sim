@ With FPCCR.ASPEN 0 an FP instruction makes no context: FPSCR isn't FPDSCR's, FPCA stays 0, an entry stacks a basic
@ frame, and a handler's FP instructions change the thread's registers.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 0x02400000
    STORE FPCCR, 1 << 30            @ LSPEN alone
    LOGSTATUS
    LOGCONTROL
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    LOG lr
    LOGREG FPCCR
    SINGLES 0, 15, 0x41000000
    LOGCONTROL
    bx lr
