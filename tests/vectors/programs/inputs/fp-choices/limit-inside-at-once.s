@ The same with LSPEN 0: which words of the frame the entry stores.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 1 << 31            @ ASPEN alone
    SPECIAL control, 2              @ SPSEL
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    LIMIT psplim, 0xFA8             @ the frame's fifth word
    VALUE r0, 0x10203040
    VALUE r1, 0x11213141
    VALUE r12, 0x12223242
    VALUE r2, 0x13233343
    VALUE r3, 0x14243444
    svc #0
    END 1
    HANDLER h_hardfault
    MARK 3
    LOG lr
    mrs r2, psp
    LOG r2
    LOGREG FPCCR
    LOGSTACK 0xF98, 4
    LOGSTACK 0xFA8, 2               @ R12 and LR; not the return address
    LOGSTACK 0xFB4, 18
    END 0
