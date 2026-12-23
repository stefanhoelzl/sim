@ An SVC whose frame lies in the System Control Space, on NVIC_IPR8 to NVIC_IPR15, the priorities of interrupts that are
@ neither enabled nor pending: the M33 stores it there or takes a BusFault [DDI0553 rB.z §B8.2 RRJHJ p.267]. Each byte
@ has a nonzero high nibble, the bits that a priority holds; the flags are N, Z, C, V, and Q.
    .include "common.inc"
    PROGRAM
    PSP_AT NVIC_IPR16
    SPECIAL control, 2
    movw r4, #0
    mvn r4, r4
    VALUE r0, 0x10203040
    VALUE r1, 0x50607080
    VALUE r2, 0x90A0B0C0
    VALUE r3, 0xD0E0F010
    VALUE r12, 0x20304050
    VALUE lr, 0x60708090
    msr apsr_nzcvq, r4
    svc #0
    MARK 1
    END 0
    HANDLER h_svcall
    MARK 0xB
    END 1
