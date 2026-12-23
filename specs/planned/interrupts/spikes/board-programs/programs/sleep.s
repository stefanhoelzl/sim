@ WFI with nothing that can wake it.
    .include "common.inc"
start:
    MARK 1
    wfi
    MARK 2
    bkpt #0
