@ CP10 and CP11 at 1 let privileged code alone run FP instructions: the thread makes a context, and once it is
@ unprivileged its next FP instruction is NOCP. The return finds the context in the registers and checks no access.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0x5 << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 5              @ nPRIV, and FPCA as it is
    vmov s0, r4                     @ NOCP
    svc #0
    END 0
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    STEP_OVER
    bx lr
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
