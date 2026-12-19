/* The pieces of code that code-self-modifying (self_modifying.c) copies to RAM, writes into, and runs
 * (specs/architecture/benchmarks.md, "The test firmware of code in RAM"). As in ram_loaded_code.S, each piece is
 * position independent, starts and ends on a word, and has the bounds <piece>_start and <piece>_end; the offsets the
 * writes target are fixed by the instructions below, each named where it is written. */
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

/* MOVS r0, #imm at offset 0, rewritten by a halfword store; returns imm. */
    piece movs
    movs r0, #0
    bx lr
    end movs

/* The ADDS at offset 2, whose immediate is the byte at offset 2; returns 5 + that immediate. */
    piece byte
    movs r0, #5
    adds r0, #7
    bx lr
    end byte

/* Two MOVS at offsets 0 and 2, rewritten by one word store at offset 0; returns the sum of their immediates. */
    piece pair
    movs r0, #1
    movs r1, #2
    adds r0, r0, r1
    bx lr
    end pair

/* Three MOVS at offsets 0, 2, and 4; a word store at offset 1 writes the high byte of the first (its opcode, r0), all
 * of the second, and the low byte of the third (its immediate). Returns the sum of the three immediates. */
    piece three
    movs r0, #1
    movs r1, #2
    movs r2, #3
    adds r0, r0, r1
    adds r0, r0, r2
    bx lr
    end three

/* Four words of code that an STM replaces with the four words of `fresh`: returns 3. */
    piece stale
    movs r0, #1
    movs r1, #1
    adds r0, r0, r1
    movs r1, #1
    adds r0, r0, r1
    nop
    nop
    bx lr
    end stale

/* The code the STM writes over `stale`, four words long: returns ((10 + 20) << 2) ^ 40. */
    piece fresh
    movs r0, #10
    movs r1, #20
    adds r0, r0, r1
    movs r1, #40
    lsls r0, r0, #2
    eors r0, r1
    nop
    bx lr
    end fresh

/* A MOVW at offset 2, whose second halfword, at offset 4, holds imm3 (bits 14:12), Rd (11:8), and imm8 (7:0) of its
 * immediate; returns its immediate, 0x5000 with the imm3 and imm8 written. */
    piece movw
    nop
    movw r0, #0x5000
    bx lr
    end movw

/* A store into the instruction right after the barriers: r0 = the halfword, r1 = the address of next_target in this
 * copy. The store, DSB, ISB, and the stored instruction are one straight-line block; returns the stored MOVS's
 * immediate. */
    piece next
    strh r0, [r1]
    dsb sy
    isb sy
    .global next_target
next_target:
    movs r0, #0
    bx lr
    end next

/* A literal word beside the code, loaded by it: returns the word at literal_word. */
    piece literal
    ldr r0, literal_word
    bx lr
    .global literal_word
literal_word:
    .word 0
    end literal
