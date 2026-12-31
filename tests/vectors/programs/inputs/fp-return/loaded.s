@ A return with FType 0 after the save loads S0 to S15 and FPSCR from the frame, over the handler's context; S16 to
@ S31 stay the handler's.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    END 0
    HANDLER h_svcall
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    LOGCONTROL
    LOGSTATUS
    bx lr
