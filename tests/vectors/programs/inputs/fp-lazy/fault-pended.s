@ A save whose store faults in SVCall's handler under FAULTMASK: HFRDY is 1, so HardFault pends, the save is over, and
@ the instruction runs. HardFault is taken once FAULTMASK is 0, with the handler's own context.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    MARK 0xB
    FPCAR_AT NVIC_IPR8
    cpsid f
    VALUE r4, 0x40400000
    vmov s0, r4
    LOGREG FPCCR
    LOGCONTROL
    LOGSINGLE s0
    UNMASK f
    MARK 0xB1
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    LOGREG FPCAR
    bx lr
