@ An undefined instruction in HardFault's handler locks the core up.
    .include "common.inc"
    PROGRAM
    MARK 1
    udf #0
    END 0
    HANDLER h_hardfault
    MARK 3
    udf #1
    END 1
