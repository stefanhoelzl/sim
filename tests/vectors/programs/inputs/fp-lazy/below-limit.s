@ As stored, with SPLIMVIOL 1: no word is stored, and the save is over.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    FPCAR_PAGE 0x100
    STORE FPCCR, 0xC0000211         @ SPLIMVIOL, HFRDY, LSPACT
    vmov s0, r4
    LOGREG FPCCR
    LOGCONTROL
    LOGPAGE 0x100, 17
    SINGLES 0, 15, 0x41000000
    STATUS 0
    END 0
