@ A pending exception that PRIMASK masks, which wakes WFI, doesn't wake WFE: the program ends asleep.
    .include "common.inc"
    PROGRAM
    CLEAR_EVENT
    cpsid i
    STORE ICSR, 1 << 28             @ PENDSVSET
    MARK 1
    wfe
    MARK 2
    END 0
