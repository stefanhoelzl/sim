@ What a program sees of the setup: VTOR, AIRCR, SCR, CCR, SHPR1 to SHPR3, SHCSR, CPACR, MPU_CTRL, DFSR, DHCSR, DEMCR.
    .include "common.inc"
start:
    .irp offset, 0xD08, 0xD0C, 0xD10, 0xD14, 0xD18, 0xD1C, 0xD20, 0xD24, 0xD88, 0xD94, 0xD30, 0xDF0, 0xDFC
    LOGREG \offset
    .endr
    bkpt #0
