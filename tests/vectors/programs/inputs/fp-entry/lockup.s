@ HardFault with the FP frame of an UNDEFINED instruction, whose handler faults too and locks the core up: the save
@ stays pending.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    FP_WORD 0xEE300B00              @ UNDEFINSTR
    END 0
    HANDLER h_hardfault
    MARK 3
    LOG lr
    udf #0
    END 1
