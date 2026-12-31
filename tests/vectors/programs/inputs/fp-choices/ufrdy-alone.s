@ UFRDY 1 with HFRDY 0, which is UNPREDICTABLE, at NOCP of the save in Thread mode: UsageFault isn't enabled.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    STORE CPACR, 0x5 << 20
    FPCAR_PAGE 0x100
    STORE FPCCR, 0xC0000403         @ UFRDY, USER, LSPACT
    vmov s0, r4
    LOGREG FPCCR
    END 0
    HANDLER h_hardfault
    MARK 3
    LOGREG FPCCR
    END 3
