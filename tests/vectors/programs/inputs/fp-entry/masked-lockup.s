@ An SVC with FAULTMASK 1 can't escalate and locks the core up: no entry, so no frame, and the context stays active.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    cpsid f
    LOGCONTROL
    svc #0
    END 0
