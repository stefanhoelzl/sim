/* Spike study code (specs/planned/dma/spikes/renode-interrupts.md), never built by ./x: interrupts of the probe
 * peripheral at 0x4041_0000 (IrqProbe.cs), line 90 of the NVIC, taken by a running and by a sleeping core.
 *
 * Without COST, the cases: each arms one event DELAY instructions after its store to ARM and counts in r6 the
 * instructions it executes until the handler's first instruction stores r6. So the firmware itself measures the
 * boundary, whatever Renode's own counters say. The arming store is P instructions into its translation block.
 * With LOST, the one case that Renode never ends.
 * With COST, the timed loops: EVENTS interrupts PERIOD instructions apart, the core computing, then asleep. */
    .syntax unified
    .cpu cortex-m33
    .thumb

    .equ BASE, 0x40410000
    .equ ARM, 0x00
    .equ ENTRY, 0x04
    .equ ACK, 0x08
    .equ CASE, 0x0C
    .equ END, 0x10
    .equ FAULT, 0x14
    .equ LAP, 0x18
    .equ PERIODIC, 0x1C
    .equ STATUS, 0x20
    .equ FRAME_PC, 0x24
    .equ SYSTICK, 0x28
    .equ ISB, 63                /* the P that stands for an ISB right before the store */

    .section .vectors, "a"
    .word _estack
    .word reset
    .rept 14
    .word fault
    .endr
    .rept 90
    .word fault
    .endr
    .word irq
    .rept 19
    .word fault
    .endr

    .text
    .thumb_func
    .global reset
reset:
    ldr r4, =BASE
    ldr r0, =0xE000E108         /* NVIC_ISER2 */
    ldr r1, =1 << 26            /* line 90 */
    str r1, [r0]
    ldr r2, =0xE000E010         /* SYST_CSR */
    ldr r1, [r2]
    str r1, [r4, #SYSTICK]
    b.w start

    .thumb_func
fault:
    ldr r0, =BASE
    str r0, [r0, #FAULT]
    b .
    .ltorg

/* the running core's instructions: 31 counted ones and a branch */
.macro COUNT_FOREVER
77: .rept 31
    adds r6, r6, #1
    .endr
    b 77b
.endm

.ifndef COST

    .thumb_func
irq:
    str r6, [r4, #ENTRY]        /* the handler's first instruction: r4 and r6 are the interrupted code's */
    ldr r1, [sp, #24]
    str r1, [r4, #FRAME_PC]
    str r1, [r4, #ACK]
    str r7, [sp, #24]           /* resume at the case's end */
    dsb
    bx lr

/* mode: 0 running, 1 asleep by WFI, 2 asleep by WFI with PRIMASK set, taken after three instructions and CPSIE */
.macro ONE mode, p, q, delay
    ldr r1, =(\mode << 30) | (\p << 24) | (\q << 20) | \delay
    str r1, [r4, #CASE]
    ldr r7, =88f
    ldr r1, =\delay
    movs r6, #0
    .if \mode == 2
    cpsid i
    .endif
    b.w 66f
    .ltorg
    .balign 4
66:
    .if \p == ISB
    isb
    .else
    .rept \p
    nop
    .endr
    .endif
    str r1, [r4, #ARM]
    .if \mode == 0
    .rept \q * 100
    adds r6, r6, #1
    .endr
    .else
    .rept 5
    adds r6, r6, #1
    .endr
    wfi
    .if \mode == 2
    .rept 3
    adds r6, r6, #1
    .endr
    cpsie i
    .endif
    .endif
    COUNT_FOREVER
    .balign 4
88:
.endm

start:
    .ifdef LOST
    ONE 1, 0, 0, 0              /* the store raises the line, and WFI ends the store's block */
    .else
    .irp delay, 0, 1, 2, 5, 6, 7, 8, 14, 20, 1000, 9999, 10000, 10001, 25000, 123457, 1000003
    .irp p, 0, 1, 7, 50, ISB
    ONE 0, \p, 0, \delay
    ONE 0, \p, 10, \delay
    .if \delay != 0            /* the lost wake: LOST */
    ONE 1, \p, 0, \delay
    .endif
    ONE 2, \p, 0, \delay
    .endr
    .endr
    .endif
    ldr r2, =0xE000E010
    ldr r1, [r2]
    str r1, [r4, #SYSTICK]
    str r4, [r4, #END]
    b .
    .ltorg

.else

/* a ring's half: read the status, acknowledge, sum 32 words */
    .thumb_func
irq:
    ldr r1, [r4, #STATUS]
    str r1, [r4, #ACK]
    push {r4, r5, r6, r7}
    ldr r0, =ring
    movs r2, #8
    movs r3, #0
1:  ldmia r0!, {r4, r5, r6, r7}
    adds r3, r3, r4
    adds r3, r3, r5
    eors r3, r3, r6
    adds r3, r3, r7
    subs r2, r2, #1
    bne 1b
    pop {r4, r5, r6, r7}
    subs r7, r7, #1
    bne 2f
    str r7, [r4, #PERIODIC]     /* the last event: stop */
2:  dsb
    bx lr
    .ltorg

start:
    /* segment 1: the core computes in blocks of 32 */
    ldr r7, =EVENTS
    ldr r1, =PERIOD
    str r4, [r4, #LAP]
    str r1, [r4, #PERIODIC]
3:  .rept 10
    adds r5, r5, r6
    eors r6, r6, r5
    adds r6, r6, #3
    .endr
    cmp r7, #0
    bne 3b
    str r4, [r4, #LAP]
    /* segment 2: the core sleeps, as irqbench-systick-wfi */
    ldr r7, =EVENTS
    str r1, [r4, #PERIODIC]
4:  cpsid i
    cmp r7, #0
    beq 5f
    dsb
    wfi
    cpsie i
    isb
    b 4b
5:  cpsie i
    str r4, [r4, #LAP]
    str r4, [r4, #END]
    b .
    .ltorg

.endif
