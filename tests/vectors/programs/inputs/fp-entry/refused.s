@ An entry with LSPEN 0 while CP10 is off: the basic words are stored, the FP words aren't, and NOCP is HardFault's,
@ which comes first. SVCall stays pending.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 1 << 31            @ ASPEN alone
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STORE CPACR, 0
    VALUE r0, 0x10203040
    VALUE r1, 0x11213141
    VALUE r12, 0x12223242
    VALUE r2, 0x13233343
    VALUE r3, 0x14243444
    svc #0
    END 0
    HANDLER h_svcall
    END 1
    HANDLER h_hardfault
    LOG lr
    mrs r2, msp
    LOG r2
    LOGFRAME
    LOGFPFRAME
    LOGREG FPCCR
    LOGCONTROL
    END 3
