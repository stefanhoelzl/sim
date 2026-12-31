@ An FP context whose save is still pending in SVCall's handler, which turns CP10 off.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 1 << 25
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    END 0
    HANDLER h_svcall
    STORE CPACR, 0
    MARK 0xB
    END 1
