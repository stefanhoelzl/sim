@ NOCP comes before SPLIMVIOL, which alone would end the save without a store.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    STORE CPACR, 0x5 << 20
    FPCAR_PAGE 0x100
    STORE FPCCR, 0xC0000213         @ SPLIMVIOL, HFRDY, USER, LSPACT
    vmov s0, r4
    LOGREG FPCCR
    LOGPAGE 0x100, 17
    END 0
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    STORE FPCCR, 0xC0000000
    STEP_OVER
    bx lr
