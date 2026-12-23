@ A write of SYST_CVR while the timer counts from its largest reload pends nothing.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 0xFFFFFF
    STORE SYST_CVR, 0
    STORE SYST_CSR, 7
    MARK 1
    STORE SYST_CVR, 0
    LOGREG ICSR
    LOGREG SYST_CSR
    MARK 2
    STOP_TIMER
    END 0
