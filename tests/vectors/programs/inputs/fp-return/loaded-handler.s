@ A return with FType 0 to Handler mode, over an unprivileged thread, with CP10 for privileged code alone: a handler is
@ privileged, so the return loads its context.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE SHPR2, 0x80000000         @ SVCall below PendSV
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 5              @ nPRIV, and FPCA as it is
    svc #0
    LOGSINGLES 0, 15
    LOGSTATUS
    END 0
    HANDLER h_svcall
    SINGLES 0, 15, 0x41000000
    STATUS 0x10800010
    STORE ICSR, 1 << 28             @ PENDSVSET
    MARK 0xB1
    LOGCONTROL
    LOGSINGLES 0, 15
    LOGSTATUS
    STORE CPACR, 0xF << 20
    SPECIAL control, 0
    bx lr
    HANDLER h_pendsv
    MARK 0xE
    SINGLES 0, 15, 0x42000000
    LOGFPFRAME
    STORE CPACR, 0x5 << 20
    bx lr
