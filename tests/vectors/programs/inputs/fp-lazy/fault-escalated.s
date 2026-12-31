@ A save whose store faults, at the priorities of unused interrupts, in SVCall's handler: LSPERR, taken at once as
@ HardFault, the save still pending. Its handler moves FPCAR into the data window, and the instruction saves there.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGSINGLES 0, 31
    LOGSTATUS
    LOGPAGE 0x100, 17
    END 0
    HANDLER h_svcall
    MARK 0xB
    FPCAR_AT NVIC_IPR8
    vmov s0, r4
    MARK 0xB1
    LOGREG FPCCR
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    LOGCONTROL
    FPCAR_PAGE 0x100
    bx lr
