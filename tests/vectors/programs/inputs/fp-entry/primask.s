@ A HardFault's entry with PRIMASK 1: the execution priority is 0, above HardFault's, so HFRDY is 1.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    cpsid i
    FP_WORD 0xEE300B00              @ UNDEFINSTR
    LOGCONTROL
    END 0
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    LOGREG FPCAR
    STEP_OVER
    bx lr
