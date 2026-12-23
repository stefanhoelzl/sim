@ A program that never ends, inside a handler.
    .include "common.inc"
start:
    MARK 1
    SET ICSR, 0x10000000
    bkpt #0
    .thumb_func
h_pendsv:
    MARK 0x14
    b .
