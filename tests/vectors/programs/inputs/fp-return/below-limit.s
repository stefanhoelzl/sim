@ A return checks no stack limit: the frame lies below the one that the handler set.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SPECIAL control, 2              @ SPSEL
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    mrs r2, psp
    LOG r2
    LOGCONTROL
    END 0
    HANDLER h_svcall
    SINGLES 0, 15, 0x41000000
    LIMIT psplim, 0x1000
    bx lr
