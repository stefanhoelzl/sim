@ An FP instruction that this FPU doesn't have, a double-precision VADD, with CP10 off: NOCP comes before UNDEFINSTR.
    .include "fp.inc"
    PROGRAM
    FP_WORD 0xEE300B00
    MARK 1
    END 0
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
