@ A pending exception that PRIMASK alone masks keeps WFI awake; it is taken once PRIMASK is 0.
    .include "common.inc"
    PROGRAM
    cpsid i
    STORE ICSR, 1 << 28             @ PENDSVSET
    MARK 1
    wfi
    MARK 2
    UNMASK i
    MARK 3
    END 0
    HANDLER h_pendsv
    MARK 0x14
    bx lr
