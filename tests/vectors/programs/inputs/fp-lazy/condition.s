@ An FP instruction whose condition fails saves nothing, and the next one, whose condition holds, does.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    VALUE r4, 0x40400000
    svc #0
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    cmp r5, #0                      @ R5 is 0
    VMOV_IF ne, s0, r4
    LOGREG FPCCR
    LOGCONTROL
    LOGFPFRAME
    cmp r5, #0
    VMOV_IF eq, s0, r4
    LOGREG FPCCR
    LOGCONTROL
    LOGFPFRAME
    LOGSINGLE s0
    bx lr
