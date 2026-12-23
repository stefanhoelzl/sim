@ WFE under PRIMASK with PendSV pending, which WFI wakes for: with SEVONPEND 0 the core sleeps on.
    .include "common.inc"
start:
    cpsid i
    SET ICSR, 0x10000000
    sev
    wfe
    MARK 1
    wfe
    MARK 2
    bkpt #0
