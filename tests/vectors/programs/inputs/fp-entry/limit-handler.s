@ An entry from a handler with a context, whose frame lies below the main stack's limit: STKOF, and HardFault comes
@ before PendSV with EXC_RETURN to Handler mode, FType 0, and SPLIMVIOL 1.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE SHPR2, 0x80000000         @ SVCall below PendSV
    svc #0
    END 0
    HANDLER h_svcall
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    LIMIT msplim, 0x1FE0            @ the handler's stack pointer
    STORE ICSR, 1 << 28             @ PENDSVSET
    END 1
    HANDLER h_pendsv
    END 2
    HANDLER h_hardfault
    MARK 3
    LOG lr
    mrs r2, msp
    LOG r2
    LOGREG FPCCR
    LOGREG FPCAR
    SINGLES 0, 31, 0x40000000
    LOGREG FPCCR
    END 3
