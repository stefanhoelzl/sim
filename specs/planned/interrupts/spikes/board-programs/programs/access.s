@ One access, whose halfword the host writes at `start`: r0 the address, r1 the value stored, r2 the value loaded. The host
@ sets PRIMASK, so that what the access pends stays pending, or CONTROL.nPRIV.
    .include "common.inc"
start:
    ldr r2, [r0]
    dsb
    isb
    nop
    bkpt #0
    .thumb_func
h_nmi:
    MARK 0x12
    bkpt #2
