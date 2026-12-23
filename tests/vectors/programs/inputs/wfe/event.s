@ SEV's event keeps WFE awake.
    .include "common.inc"
    PROGRAM
    CLEAR_EVENT
    MARK 1
    sev
    wfe
    MARK 2
    END 0
