@ A save whose store faults with HFRDY 0 and FAULTMASK 1 locks the core up: HFSR stays, and so does the pending save.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    FPCAR_AT NVIC_IPR8
    STORE FPCCR, 0xC0000001         @ LSPACT
    cpsid f
    MARK 1
    vmov s0, r4
    MARK 2
    END 0
    HANDLER h_hardfault
    MARK 3
    END 3
