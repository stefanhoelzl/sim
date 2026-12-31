@ A return with FType 0 to Thread mode, whose frame's xPSR has an exception's number: INVPC, HardFault tail-chained with
@ FType 0, and the registers and the pending save as they were.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    END 0
    HANDLER h_svcall
    MARK 0xB
    FRAME 0x1800, 1f, 0x0100000B, 0x100
    FPFRAME 0x1800, 0x42000000, 0
    STACK msp, 0x1800
    bx lr
1:  END 1
    HANDLER h_hardfault
    MARK 3
    LOG lr
    mrs r2, msp
    LOG r2
    LOGREG FPCCR
    LOGCONTROL
    VALUE r0, 0                     @ what the return left in them is UNKNOWN
    VALUE r1, 0
    VALUE r12, 0
    END 3
