@ A UDF in the HardFault handler: the core locks up.
    .include "common.inc"
start:
    MARK 1
    udf #0
    bkpt #0
    .thumb_func
h_hard:
    MARK 0x33
    udf #1
    bkpt #1
