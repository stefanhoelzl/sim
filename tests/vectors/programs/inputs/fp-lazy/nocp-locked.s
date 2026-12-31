@ As fault-locked, by CP10 refused for the code whose context it is.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    STORE CPACR, 0x5 << 20
    FPCAR_PAGE 0x100
    STORE FPCCR, 0xC0000003         @ USER, LSPACT
    cpsid f
    MARK 1
    vmov s0, r4
    MARK 2
    END 0
    HANDLER h_hardfault
    MARK 3
    END 3
