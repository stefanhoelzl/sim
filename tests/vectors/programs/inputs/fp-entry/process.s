@ The FP frame of a thread on the process stack, saved by the handler's first FP instruction.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SPECIAL control, 2              @ SPSEL
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    LOG lr
    mrs r2, msp
    LOG r2
    mrs r2, psp
    LOG r2
    LOGREG FPCCR
    LOGREG FPCAR
    LOGCONTROL
    SINGLES 0, 15, 0x41000000
    LOGFPFRAME
    bx lr
