@ The process stack's limit inside a basic frame, at its seventh word: which words the entry stores.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SPECIAL control, 2              @ SPSEL
    LIMIT psplim, 0xFF8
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
    LOGSTACK 0xFE0, 8
    END 0
