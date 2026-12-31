@ As fault-pended, with FAULTMASK cleared by the return alone: HardFault is tail-chained on the thread's FP frame, whose
@ FP words, which no save wrote, are 0.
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
    vmov s0, r4
    MARK 0xB1
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    LOGCONTROL
    mrs r2, faultmask
    LOG r2
    bx lr
