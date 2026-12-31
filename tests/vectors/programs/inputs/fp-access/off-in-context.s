@ CP10 goes off while a context is active: NOCP, whose entry has the FP frame, and the registers keep the context.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STORE CPACR, 0
    vmov s0, r4                     @ NOCP
    LOGCONTROL
    STORE CPACR, 0xF << 20
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    LOGREG FPCAR
    STEP_OVER
    bx lr
