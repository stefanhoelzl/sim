@ Test firmware for the model tests (crates/sim-machine/tests/model). Regenerate firmware.rs after a change:
@   ./x env python3 crates/sim-machine/tests/firmware.py crates/sim-machine/tests/model
@ The reset handler runs the script at SCRIPT: triplets of words (op, address, value). Op 1 stores the value at the
@ address, op 2 loads the address and appends the word to RESULTS, op 3 waits the value times through a loop, op 4
@ turns thread mode unprivileged for the rest of the script, and op 0 ends the script: DONE (SRAM word 0) becomes 1.
@ A load that faults appends FAULTED instead; a store that faults is skipped.

    .syntax unified
    .cpu cortex-m33
    .thumb

    .equ SRAM, 0x20000000
    .equ SCRIPT, 0x20000100
    .equ RESULTS, 0x20000800
    .equ FAULTED, 0xFA017ED0

    .text
vectors:
    .word 0x20010000
    .word reset
    .word fault            @ NMI
    .word fault            @ HardFault
    .word fault            @ MemManage
    .word fault            @ BusFault
    .word fault            @ UsageFault

    .thumb_func
reset:
    ldr r4, =SCRIPT
    ldr r5, =RESULTS
next:
    ldr r0, [r4]
    ldr r1, [r4, #4]
    ldr r3, [r4, #8]
    adds r4, #12
    cmp r0, #1
    beq store
    cmp r0, #2
    beq load
    cmp r0, #3
    beq wait
    cmp r0, #4
    beq drop
    ldr r0, =SRAM
    movs r1, #1
    str r1, [r0]
done:
    b done

store:
    str.n r3, [r1]         @ 16 bits: the fault handler skips it
    b next

load:
    ldr.n r2, [r1]         @ 16 bits: the fault handler skips it
    str r2, [r5]
    adds r5, #4
    b next

wait:
    subs r3, #1
    bne wait
    b next

drop:
    movs r0, #1
    msr CONTROL, r0        @ nPRIV
    isb
    b next

    @ A faulting load or store: the stacked r2 (a load's result) is FAULTED, and the return skips the 16-bit
    @ instruction.
    .thumb_func
fault:
    ldr r0, =FAULTED
    str r0, [sp, #8]
    ldr r0, [sp, #24]
    adds r0, #2
    str r0, [sp, #24]
    bx lr

    .ltorg
