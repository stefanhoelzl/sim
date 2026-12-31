@ CP10 and CP11 at 3 let unprivileged code run FP instructions.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 1 << 25
    SPECIAL control, 1              @ nPRIV
    LOGSTATUS
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    LOGSINGLES 0, 31
    LOGSTATUS
    svc #0
    LOGCONTROL
    END 0
    HANDLER h_svcall
    LOGREG FPCCR
    SPECIAL control, 0
    bx lr
