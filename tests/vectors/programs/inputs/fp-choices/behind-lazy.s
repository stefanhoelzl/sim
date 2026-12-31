@ Whether the entry or the save writes the reserved word behind FPSCR in the frame, which holds a value before.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STACK_WORD 0x1FFC, 0x5A5A5A5A
    svc #0
    END 0
    HANDLER h_svcall
    LOGBEHIND
    vmov s0, r4
    LOGBEHIND
    bx lr
