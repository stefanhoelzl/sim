@ The save checks CP10 for the code whose context it is, by USER: with CP10 for privileged code alone, an unprivileged
@ thread's context is refused in SVCall's handler, NOCP, taken at once as HardFault. Its handler turns CP10 on for all,
@ and the instruction saves.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 5              @ nPRIV, and FPCA as it is
    svc #0
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    MARK 0xB
    STORE CPACR, 0x5 << 20
    vmov s0, r4
    MARK 0xB1
    LOGREG FPCCR
    LOGFPFRAME
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    LOGCONTROL
    STORE CPACR, 0xF << 20
    bx lr
