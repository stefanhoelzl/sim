/* The probe's timed blocks (dmaprobe.c): each function starts a channel by one store, whose instant is exact, and ends
 * in the block's interrupt, whose handler (below) resumes at its label 88. r0: the channel's CTRL; r1: its value.
 * r6 counts the instructions executed after the store, one ADDS each, so that a running core measures an interrupt's
 * instant by itself. `probe_before` gets the UP that the core reads two instructions before the store. */
    .syntax unified
    .cpu cortex-m33
    .thumb

    .equ UP, 0x40401010         /* BenchCounter's */

/* An ISB on either side of the read and before the store: each begins a translation block of its own. */
.macro BEGIN name, masked=0, counted=0, loop=0
    .section .text.\name, "ax"
    .balign 4
    .thumb_func
    .global \name
\name:
    push {r4-r7, lr}
    ldr r4, =UP
    ldr r3, =probe_resume
    ldr r2, =88f + 1
    str r2, [r3]
    movs r6, #\counted
    .if \masked
    cpsid i
    .endif
    ldr r7, =probe_sled
    ldr r7, [r7]
    b.w 66f                     /* the literals stay out of what is timed */
    .ltorg
    .balign 4
66:
    .if \loop
1:  subs r7, r7, #1
    bne 1b
    .else
    isb
    ldr r5, [r4]
    isb
    .endif
    str r1, [r0]
.endm

.macro FINISH
    .balign 4
88: cpsie i
    ldr r3, =probe_before
    str r5, [r3]
    movs r2, #0
    ldr r3, =probe_resume
    str r2, [r3]
    pop {r4-r7, pc}
    .ltorg
.endm

/* The core runs. The ISB ends the start's translation block, and r6 counts it beforehand. */
    BEGIN probe_running 0 1
    isb
    .rept 8600
    adds r6, r6, #1
    .endr
    b .
    FINISH

/* The start follows a loop of 2 x probe_sled instructions without an ISB between, so that a translator reaches its
 * block from the loop's by a direct jump, as in ordinary firmware. */
    BEGIN probe_after_loop 0 1 1
    isb
    .rept 1400
    adds r6, r6, #1
    .endr
    b .
    FINISH

    BEGIN probe_same_block
    .rept 1400
    adds r6, r6, #1
    .endr
    b .
    FINISH

/* The core sleeps, or its interrupt pends before it does: PENDING, 20 instructions lie between. */
    BEGIN probe_wfi_masked 1
    wfi
    cpsie i
    isb
    b .
    FINISH

    BEGIN probe_wfi_masked_pending 1
    isb
    .rept 19
    nop
    .endr
    wfi
    cpsie i
    isb
    b .
    FINISH

    BEGIN probe_wfi
77: wfi
    b 77b
    FINISH

    BEGIN probe_wfi_pending
    .rept 20
    nop
    .endr
77: wfi
    b 77b
    FINISH

/* By WFE, whose returns r6 counts. */
    BEGIN probe_wfe
77: wfe
    adds r6, r6, #1
    b 77b
    FINISH

    BEGIN probe_wfe_pending
    .rept 20
    nop
    .endr
77: wfe
    adds r6, r6, #1
    b 77b
    FINISH

/* A sleep that ends at, before, or after the line's rise, by where the core enters the 24 instructions before it:
 * probe_sled, an address in the function's sled. */
.macro SLED name, sleep, masked=0
    BEGIN probe_\name\()_sled \masked
    bx r7
    .balign 4
    .global probe_\name\()_sled_start
probe_\name\()_sled_start:
    .rept 24
    nop
    .endr
77: \sleep
    .if \masked
    cpsie i
    isb
    b .
    .else
    b 77b
    .endif
    FINISH
.endm
    SLED wfi_masked, wfi, 1
    SLED wfi, wfi
    SLED wfe, wfe

/* uint32_t probe_sleep_compute(ctrl, value, n): with PRIMASK set, starts the block, sleeps until its line rises,
 * executes 2 n instructions of a loop, and returns the UP read after them less the one before the start. */
    .section .text.probe_sleep_compute, "ax"
    .balign 4
    .thumb_func
    .global probe_sleep_compute
probe_sleep_compute:
    push {r4, r5, r6, lr}
    ldr r4, =UP
    cpsid i
    isb
    ldr r5, [r4]
    isb
    str r1, [r0]
    wfi
1:  subs r2, r2, #1
    bne 1b
    isb
    ldr r6, [r4]
    isb
    subs r0, r6, r5
    pop {r4, r5, r6, pc}
    .ltorg

/* A line's handler: UP first, by its third instruction, then r6, then line_taken of dmaprobe.c. Where probe_resume is
 * set, the interrupted function goes on there. */
.macro HANDLER n
    .section .text.Line\n\()_Handler, "ax"
    .thumb_func
    .global Line\n\()_Handler
Line\n\()_Handler:
    movw r0, #:lower16:UP
    movt r0, #:upper16:UP
    ldr r1, [r0]
    movs r0, #\n
    b.w probe_line
.endm
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9
    HANDLER \n
    .endr

    .section .text.probe_line, "ax"
    .thumb_func
probe_line:
    ldr r3, =probe_resume
    ldr r3, [r3]
    cbz r3, 1f
    bic r3, r3, #1
    str r3, [sp, #24]           /* the stacked return address */
1:  mov r2, r6
    push {r4, lr}
    bl line_taken
    pop {r4, lr}
    dsb
    bx lr
    .ltorg
