@ As at-once, with a stack pointer that isn't a multiple of 8.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 1 << 25
    STORE FPCCR, 1 << 31            @ ASPEN alone
    STACK msp, 0x1FFC
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    VALUE r0, 0x10203040
    VALUE r1, 0x11213141
    VALUE r12, 0x12223242
    VALUE r2, 0x13233343
    VALUE r3, 0x14243444
    svc #0
    mrs r2, msp
    LOG r2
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
