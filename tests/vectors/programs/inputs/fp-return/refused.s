@ A return with FType 0 to an unprivileged thread while CP10 is for privileged code alone, the context to be loaded:
@ NOCP, HardFault tail-chained on the frame, and S0 to S31 and FPSCR keep the handler's values.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 5              @ nPRIV, and FPCA as it is
    svc #0
    END 0
    HANDLER h_svcall
    MARK 0xB
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    STORE CPACR, 0x5 << 20
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    mrs r2, msp
    LOG r2
    LOGREG FPCCR
    LOGCONTROL
    END 3
