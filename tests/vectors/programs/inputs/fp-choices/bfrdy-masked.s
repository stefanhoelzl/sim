@ As bfrdy-alone, with FAULTMASK 1: whether the core locks up, or a fault pends.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    FPCAR_AT NVIC_IPR8
    STORE FPCCR, 0xC0000041         @ BFRDY, LSPACT
    cpsid f
    vmov s0, r4
    LOGREG FPCCR
    UNMASK f
    END 0
    HANDLER h_hardfault
    MARK 3
    LOGREG FPCCR
    END 3
