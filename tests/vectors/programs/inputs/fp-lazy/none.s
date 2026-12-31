@ A handler without an FP instruction saves nothing: the frame's FP words stay as they were, and the return ends the
@ pending save, since the registers still hold the context.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGREG FPCCR
    LOGCONTROL
    LOGSINGLES 0, 31
    LOGSTATUS
    LOGSTACK 0x1FB8, 17
    END 0
    HANDLER h_svcall
    MARK 0xB
    LOGCONTROL
    LOGREG FPCCR
    bx lr
