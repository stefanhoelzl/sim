@ A return with FType 0 to an FP frame that the handler built, on the main stack: it loads S0 to S15 and FPSCR, whose
@ reserved bits stay 0, and FPCA becomes 1, though the entry stacked a basic frame.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    svc #0
    END 1
1:  LOG r0
    LOG r1
    LOG r12
    LOG lr
    mrs r2, msp
    LOG r2
    LOGCONTROL
    LOGSINGLES 0, 15
    LOGSTATUS
    END 0
    HANDLER h_svcall
    FRAME 0x1800, 1b, 1 << 24, 0x100
    FPFRAME 0x1800, 0x42000000, 0xFFFFFF70
    STACK msp, 0x1800
    RETURN 0xA8
    bx lr
