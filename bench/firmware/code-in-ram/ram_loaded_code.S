/* The pieces of code that code-ram-loaded (ram_loaded.c) copies from flash to RAM and calls
 * (specs/architecture/benchmarks.md, "The test firmware of code in RAM"). Each piece runs where it is copied: its
 * branches, its ADR, and its literal loads are relative to the pc, and it reaches code outside itself only through a
 * register. Each starts on a word and ends on a word, so a copy to a word-aligned buffer keeps every alignment of
 * the original; its bounds are the labels <piece>_start and <piece>_end, plain addresses without the Thumb bit. */
    .syntax unified
    .thumb
    .text

    .macro piece name
    .balign 4
    .global \name\()_start
\name\()_start:
    .endm

    .macro end name
    .balign 4
    .global \name\()_end
\name\()_end:
    .endm

/* A loop: r0 = n; returns the sum over i < n of (i * i) ^ i. */
    piece loop
    movs r1, #0
    movs r2, #0
1:  cmp r2, r0
    bge 2f
    mul r3, r2, r2
    eors r3, r2
    add r1, r3
    adds r2, #1
    b 1b
2:  mov r0, r1
    bx lr
    end loop

/* An IT block: r0 = a, r1 = b; returns |a - b|, plus 100 when a equals b. */
    piece it
    cmp r0, r1
    ite gt
    subgt r2, r0, r1
    suble r2, r1, r0
    it eq
    addeq r2, #100
    mov r0, r2
    bx lr
    end it

/* A TBB table: r0 = k; returns the k mod 4-th of 11, 23, 37, 59. */
    piece tbb
    and r0, r0, #3
    tbb [pc, r0]
1:  .byte (10f - 1b) / 2, (11f - 1b) / 2, (12f - 1b) / 2, (13f - 1b) / 2
10: movs r0, #11
    bx lr
11: movs r0, #23
    bx lr
12: movs r0, #37
    bx lr
13: movs r0, #59
    bx lr
    end tbb

/* A 32-bit instruction at a halfword that isn't word aligned: the MOVW at offset 2. r0 = x; returns x * 0x1234 + 3. */
    piece odd
    movs r1, #3
    movw r2, #0x1234
    mla r0, r0, r2, r1
    bx lr
    end odd

/* Literal loads from the piece's own pool, by LDR (literal) and through ADR. r0 = x; returns (x ^ w0) + w1. */
    piece literal
    ldr r1, 1f
    adr r2, 1f
    ldr r2, [r2, #4]
    eors r0, r1
    adds r0, r2
    bx lr
    .balign 4
1:  .word 0x9e3779b9
    .word 0x7f4a7c15
    end literal

/* A call to flash and back: r0 = x, r1 = a function in flash, r2 = a function in RAM, which r1 calls with r0 and
 * r1; returns 2 * r1(x + 1, r2). */
    piece calls
    push {r4, lr}
    adds r0, #1
    mov r3, r1
    mov r1, r2
    blx r3
    lsls r0, r0, #1
    pop {r4, pc}
    end calls

/* The function in RAM that the flash function of `calls` calls: r0 = x; returns x * x + 7. */
    piece square
    muls r0, r0, r0
    adds r0, #7
    bx lr
    end square

/* The two pieces of the overlay, copied in turn to one address. first: r0 = x; returns 5 * x + 1. */
    piece first
    lsls r1, r0, #2
    adds r0, r0, r1
    adds r0, #1
    bx lr
    end first

/* second, longer than first: r0 = x; returns ((x ^ 0xff) << 3) - x. */
    piece second
    mov r1, r0
    eor r0, r0, #0xff
    lsls r0, r0, #3
    subs r0, r0, r1
    nop
    nop
    bx lr
    end second
