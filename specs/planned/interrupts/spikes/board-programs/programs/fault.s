@ A load outside the windows: the MPU's fault, disabled, escalates to the case's own HardFault handler.
    .include "common.inc"
start:
    MARK 1
    ldr r0, =0x20030400
    ldr r1, [r0]
    MARK 2
    bkpt #0
