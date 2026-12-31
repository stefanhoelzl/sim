@ With BFRDY and HFRDY 1 a store's fault is a BusFault, which isn't enabled: it pends and is never taken, the save is
@ over, and the instruction runs.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    FPCAR_AT NVIC_IPR8
    STORE FPCCR, 0xC0000051         @ BFRDY, HFRDY, LSPACT
    vmov s0, r4
    LOGREG FPCCR
    LOGCONTROL
    SINGLES 0, 15, 0x41000000
    STATUS 0
    END 0
    HANDLER h_hardfault
    MARK 3
    END 3
    HANDLER h_busfault
    MARK 5
    END 5
