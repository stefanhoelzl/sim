@ A return with FType 0 to Handler mode with CP10 off, the context to be loaded: NOCP, HardFault tail-chained with
@ EXC_RETURN to Handler mode, and the registers keep the values of the handler that returned.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE SHPR2, 0x80000000         @ SVCall below PendSV
    svc #0
    END 0
    HANDLER h_svcall
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    STORE ICSR, 1 << 28             @ PENDSVSET
    END 1
    HANDLER h_pendsv
    SINGLES 0, 31, 0x42000000
    STATUS 0x20C00010
    STORE CPACR, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    LOGCONTROL
    END 3
