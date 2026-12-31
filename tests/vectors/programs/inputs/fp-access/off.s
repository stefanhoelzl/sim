@ An FP instruction with CP10 off is a UsageFault, NOCP, which escalates to HardFault, and makes no context.
    .include "fp.inc"
    PROGRAM
    VALUE r4, 0x40000000
    vmov s0, r4                     @ NOCP
    LOGCONTROL
    END 0
    HANDLER h_hardfault
    MARK 3
    LOG lr
    STEP_OVER
    bx lr
