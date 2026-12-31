@ A return with FType 0 whose frame lies at the priorities of unused interrupts: UNSTKERR, HardFault tail-chained with
@ FType 0, and the registers and the pending save as they were.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SPECIAL control, 2              @ SPSEL
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    END 0
    HANDLER h_svcall
    MARK 0xB
    PSP_AT NVIC_IPR8
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    LOGCONTROL
    END 3
