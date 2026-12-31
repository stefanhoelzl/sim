@ SVC with an FP frame at the priorities of unused interrupts: STKERR, HardFault first, and the save recorded all the
@ same, FPCAR there. Its handler builds a frame in the stack window, and SVCall, still pending, is tail-chained with
@ FType 0; the last return finds the context in the registers.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    PSP_AT NVIC_IPR31
    SPECIAL control, 2              @ SPSEL
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    END 1
1:  MARK 1
    mrs r2, psp
    LOG r2
    LOGCONTROL
    LOGREG FPCCR
    END 0
    HANDLER h_hardfault
    MARK 3
    LOG lr
    mrs r2, psp
    LOG r2
    LOGREG FPCCR
    LOGREG FPCAR
    FRAME 0x800, 1b, 1 << 24, 0x100
    STACK psp, 0x800
    FPCAR_PAGE 0x100
    bx lr
    HANDLER h_svcall
    MARK 0xB
    LOG lr
    LOGREG FPCCR
    LOGCONTROL
    bx lr
