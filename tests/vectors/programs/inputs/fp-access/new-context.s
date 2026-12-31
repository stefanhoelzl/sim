@ The first FP instruction makes a context, FPCA 1, whose FPSCR has FPDSCR's modes, its flags 0; and again once a write
@ of CONTROL has ended the context.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPDSCR, 0x05800000        @ AHP, FZ, RMode 2
    LOGCONTROL
    LOGSTATUS
    LOGCONTROL
    STATUS 0x70C00010               @ Z, C, V, RMode 3, IXC
    LOGSTATUS
    STORE FPDSCR, 0x02400000        @ DN, RMode 1
    LOGSTATUS
    SPECIAL control, 0
    LOGCONTROL
    LOGSTATUS
    LOGCONTROL
    END 0
