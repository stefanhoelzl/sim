@ A return with FType 1 while the thread's save is pending, to a basic frame that the handler built: FPCA becomes 0, and
@ the save stays pending until the thread's next FP instruction makes it.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
1:  LOGCONTROL
    LOGREG FPCCR
    LOGSTATUS
    LOGCONTROL
    LOGREG FPCCR
    LOGSTACK 0x1FB8, 17
    SINGLES 0, 15, 0x41000000
    END 0
    HANDLER h_svcall
    FRAME 0x1800, 1b, 1 << 24, 0x100
    STACK msp, 0x1800
    RETURN 0xB8
    bx lr
