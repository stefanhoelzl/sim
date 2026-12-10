/* Spike study code (specs/planned/connections/spikes/renode-instant.md), never built by ./x: accesses to the probe
 * peripheral at 0x4041_0000 a known number of instructions apart. Each access carries its expected distance in
 * instructions from the access before it: a write in its value (0: no expectation), a read in its offset,
 * 0x100 + 4 * distance. A write to offset 4 ends the run; a fault writes offset 0xC.
 *
 * The distance counts the instructions after the previous access up to and including this one. */
    .syntax unified
    .cpu cortex-m33
    .thumb

    .equ BASE, 0x40410000
    .equ READ, 0x100
    .equ LOOP2, 1000000          /* the timed loop's iterations, 2 accesses each */

    .section .vectors, "a"
    .word _estack
    .word reset
    .rept 14
    .word fault
    .endr

    .text
    .thumb_func
    .global reset
reset:
    movw r0, #:lower16:BASE
    movt r0, #:upper16:BASE
    movs r1, #0
    str r1, [r0]                    /* A0: the reference */
    .rept 10
    nop
    .endr
    movs r1, #12
    str r1, [r0]                    /* 10 nops, movs, str: 12 */
    .rept 100
    nop
    .endr
    movs r1, #102
    str r1, [r0]                    /* 102 */
    ldr.w r3, [r0, #READ + 4 * 1]   /* 1 */
    ldr.w r3, [r0, #READ + 4 * 1]   /* 1 */
    .rept 500
    nop
    .endr
    ldr.w r3, [r0, #READ + 4 * 501] /* 500 nops, ldr: 501 */
    .rept 3000
    nop
    .endr
    movw r1, #3002
    str r1, [r0]                    /* 3000 nops, movw, str: 3002 */

    /* loop 1: one write every 8 instructions, 20000 times */
    movw r2, #20000
    movs r1, #8
    ldr.w r3, [r0, #READ + 4 * 3]   /* movw, movs, ldr: 3 */
    .rept 7
    nop
    .endr
loop1:
    str r1, [r0]                    /* first: 7 nops, str; then 5 nops, subs, bne, str: 8 */
    .rept 5
    nop
    .endr
    subs r2, r2, #1
    bne loop1

    /* a gap of 200 000 instructions without an access, across many quanta */
    ldr r2, =100000
gap:
    subs r2, r2, #1
    bne gap
    ldr r1, =200010
    str r1, [r0]                    /* 5 nops, subs, bne of loop 1's last round, ldr, 2 * 100000, ldr, str */

    /* loop 2, the timed loop: a write and a read per 7 instructions */
    ldr r2, =LOOP2
    movs r1, #3
loop2:
    str r1, [r0]                    /* first: ldr, movs, str; then subs, bne, str: 3 */
    nop
    nop
    nop
    ldr.w r3, [r0, #READ + 4 * 4]   /* 3 nops, ldr: 4 */
    subs r2, r2, #1
    bne loop2

    str r1, [r0, #8]                /* the lap: the access segment's end, the compute segment's start */

    /* the compute segment: no access, 32 instructions per round, 1 M rounds, in blocks of 32 */
    movw r2, #:lower16:1000000
    movt r2, #:upper16:1000000
compute:
    .rept 10
    adds r4, r4, r5
    eors r5, r5, r6
    adds r6, r6, #3
    .endr
    subs r2, r2, #1
    bne compute

    movs r1, #1
    str r1, [r0, #4]                /* the end */
    b .

    .thumb_func
fault:
    ldr r0, =BASE
    str r0, [r0, #0xC]
    b .
    .ltorg
