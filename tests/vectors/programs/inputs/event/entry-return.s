@ An exception's entry sets the event register, which the handler's WFE clears without a sleep; the return sets it again,
@ for the WFE after it.
    .include "common.inc"
    PROGRAM
    CLEAR_EVENT
    MARK 1
    STORE ICSR, 1 << 28             @ PENDSVSET
    wfe
    MARK 2
    END 0
    HANDLER h_pendsv
    MARK 0x14
    wfe
    MARK 0x141
    bx lr
