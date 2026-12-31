@ MSR writes FPCA with CP10 off, and MRS reads it: the entry has the FP frame, and the first FP instruction makes no
@ context, so FPSCR isn't FPDSCR's.
    .include "fp.inc"
    PROGRAM
    STORE FPDSCR, 0x02400000
    SPECIAL control, 4
    LOGCONTROL
    svc #0
    LOGCONTROL
    STORE CPACR, 0xF << 20
    LOGSTATUS
    END 0
    HANDLER h_svcall
    LOG lr
    LOGREG FPCCR
    LOGREG FPCAR
    LOGCONTROL
    bx lr
