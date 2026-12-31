@ A save that a store to FPCCR makes pending, with FPCAR in the data window, in Thread mode: the next FP instruction
@ stores S0 to S15 and FPSCR there and makes a new context.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 1 << 25
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    FPCAR_PAGE 0x100
    STORE FPCCR, 0xC0000011         @ HFRDY, LSPACT
    LOGSTATUS
    LOGREG FPCCR
    LOGCONTROL
    LOGPAGE 0x100, 17
    SINGLES 0, 15, 0x41000000
    END 0
