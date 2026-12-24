@ What the generated programs share beside common.inc, which this file includes: the accesses of a built register by width
@ and place, their faults, and a wrap and a held count of SysTick (tests/vectors/README.md, "The programs"). A program
@ includes this file in place of common.inc.
@
@ Each access is an instruction of 4 bytes, so that STEP_OVER returns behind it. As in common.inc, a macro uses R2 and R3
@ alone, and R1 in a store of two registers; WRAP and NONZERO change the flags.
    .include "common.inc"

@ Loads by `op` from `offset` in the built register `name`, and logs R2: 0xA5A5 where the load faulted.
    .macro READ op, name, offset
    movw r2, #0xA5A5
    \op r2, [r11, #\name + \offset]
    LOG r2
    .endm

@ Stores `value` by `op` at `offset` in the built register `name`; its effects are there for the next instruction.
    .macro WRITE op, name, offset, value
    VALUE r2, \value
    \op r2, [r11, #\name + \offset]
    dsb
    isb
    .endm

@ READ by an unprivileged form, whose offset is too short for the register: the address goes into R3 first.
    .macro READ_UNPRIVILEGED op, name, offset
    addw r3, r11, #\name + \offset
    movw r2, #0xA5A5
    \op r2, [r3]
    LOG r2
    .endm

@ WRITE by an unprivileged form.
    .macro WRITE_UNPRIVILEGED op, name, offset, value
    addw r3, r11, #\name + \offset
    VALUE r2, \value
    \op r2, [r3]
    dsb
    isb
    .endm

@ Loads the built register `name` and the one behind it by one LDM, or by one LDRD, and logs both.
    .macro LDM_TWO name
    addw r3, r11, #\name
    ldm.w r3, {r2, r3}
    LOG r2
    LOG r3
    .endm
    .macro LDRD_TWO name
    addw r3, r11, #\name
    ldrd r2, r3, [r3]
    LOG r2
    LOG r3
    .endm

@ Stores `first` to the built register `name` and `second` to the one behind it, by one STM or by one STRD.
    .macro STM_TWO name, first, second
    addw r1, r11, #\name
    VALUE r2, \first
    VALUE r3, \second
    stm.w r1, {r2, r3}
    dsb
    isb
    .endm
    .macro STRD_TWO name, first, second
    addw r1, r11, #\name
    VALUE r2, \first
    VALUE r3, \second
    strd r2, r3, [r1]
    dsb
    isb
    .endm

@ In HardFault's handler, of a fault on the main stack: logs the stacked return address, which is the faulting
@ instruction's [DDI0553 rB.z §B3.18 RQLHB p.105], and moves it behind that instruction.
    .macro STEP_OVER
    mrs r3, msp
    ldr r2, [r3, #24]
    LOG r2
    add r2, r2, #4
    str r2, [r3, #24]
    .endm

@ Lets SysTick wrap with TICKINT 0 and stops it: COUNTFLAG is 1.
    .macro WRAP
    STORE SYST_RVR, 10
    STORE SYST_CVR, 0
    STORE SYST_CSR, 5
    movw r2, #100
1:  subs r2, r2, #1
    bne 1b
    STORE SYST_CSR, 4
    .endm

@ Lets SysTick count from its largest reload and stops it: SYST_CVR holds a count that isn't 0.
    .macro HOLD_COUNT
    STORE SYST_RVR, 0xFFFFFF
    STORE SYST_CVR, 0
    STORE SYST_CSR, 5
    STORE SYST_CSR, 4
    .endm

@ Logs whether the built register `name` isn't 0: 1 or 0.
    .macro NONZERO name
    LOAD r2, \name
    cmp r2, #0
    it ne
    movne r2, #1
    LOG r2
    .endm
