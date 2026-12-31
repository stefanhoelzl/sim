@ A tail chain from a handler with a context over a thread without one: the second handler has FType 1 and no context,
@ and its first FP instruction makes one with FPDSCR's modes.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 1 << 25
    STORE SHPR3, 0x00C00000         @ PendSV
    svc #0
    LOGCONTROL
    END 0
    HANDLER h_svcall
    MARK 0xB
    SINGLES 0, 15, 0x41000000
    STATUS 0x10800010
    STORE ICSR, 1 << 28             @ PENDSVSET
    bx lr
    HANDLER h_pendsv
    MARK 0xE
    LOG lr
    LOGCONTROL
    LOGSTATUS
    LOGCONTROL
    bx lr
