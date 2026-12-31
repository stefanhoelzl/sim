@ As basic, with a stack pointer that isn't a multiple of 8: the frame lies 4 bytes lower, SPREALIGN 1.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STACK msp, 0x1FFC
    VALUE r0, 0x10203040
    VALUE r1, 0x11213141
    VALUE r12, 0x12223242
    VALUE r2, 0x13233343
    VALUE r3, 0x14243444
    svc #0
    mrs r2, msp
    LOG r2
    END 0
    HANDLER h_svcall
    LOG lr
    mrs r2, msp
    LOG r2
    LOGFRAME
    LOGREG FPCCR
    LOGREG FPCAR
    bx lr
