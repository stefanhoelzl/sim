@ A return from an exception with the process stack in the System Control Space: SVCall's handler moves it to NVIC_IPR8
@ to NVIC_IPR15, the priorities of interrupts that are neither enabled nor pending, which hold a frame. The M33 loads the
@ frame there or takes a BusFault, UNSTKERR [DDI0553 rB.z §B8.2 RRJHJ p.267]. A priority holds the high nibble of its
@ byte, so the frame's xPSR has T 0: a frame that is loaded ends in the UsageFault INVSTATE at the return address, with
@ the frame's registers in the log.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR8, 0x10203040     @ R0
    STORE NVIC_IPR9, 0x50607080     @ R1
    STORE NVIC_IPR10, 0x90A0B0C0    @ R2
    STORE NVIC_IPR11, 0xD0E0F010    @ R3
    STORE NVIC_IPR12, 0x20304050    @ R12
    STORE NVIC_IPR13, 0x60708090    @ LR
    STORE NVIC_IPR14, 0x20000000    @ the return address
    STORE NVIC_IPR15, 0x50000000    @ the xPSR: Z and V
    SPECIAL control, 2
    svc #0
    MARK 1
    END 0
    HANDLER h_svcall
    PSP_AT NVIC_IPR8
    MARK 0xB
    bx lr
    HANDLER h_hardfault
    LOG r0
    LOG r1
    LOG r2
    LOG r3
    LOG r12
    LOG lr
    MARK 3
    END 3
