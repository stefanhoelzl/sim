/* What the two test firmwares of code in RAM share (specs/architecture/benchmarks.md, "The test firmware of code in
 * RAM"): the bounds of a piece of code (the .S files), its copy to RAM, the barriers before written code runs, the
 * calls through a register, the checks, and the checksum. No result depends on an absolute address: a pointer is
 * never hashed or compared by value, so every target's RAM base prints the same lines. */
#ifndef CODE_IN_RAM_H
#define CODE_IN_RAM_H

#include <stdint.h>

#include "bench.h"

/* The bounds of the piece NAME, plain addresses without the Thumb bit. */
#define PIECE(name) extern const uint8_t name##_start[], name##_end[]

/* A buffer of code in RAM: word aligned, as each piece starts on a word, so the copy keeps the piece's alignments. */
#define CODE_WORDS 8u
typedef uint32_t code_t[CODE_WORDS];

typedef uint32_t (*fn1_t)(uint32_t);
typedef uint32_t (*fn2_t)(uint32_t, uint32_t);
typedef uint32_t (*fn3_t)(uint32_t, uint32_t, uint32_t);

/* The address of the code at P as a function address: with the Thumb bit, so a call is a BLX to Thumb code. */
static inline uint32_t thumb(const void *p) { return (uint32_t)(uintptr_t)p | 1u; }

static inline uint32_t call1(const void *code, uint32_t a) { return ((fn1_t)thumb(code))(a); }
static inline uint32_t call2(const void *code, uint32_t a, uint32_t b) { return ((fn2_t)thumb(code))(a, b); }
static inline uint32_t call3(const void *code, uint32_t a, uint32_t b, uint32_t c) {
    return ((fn3_t)thumb(code))(a, b, c);
}

/* What the architecture asks between a write into code and its run (specs/architecture/memory.md, "Code
 * tracking"). */
static inline void barriers(void) { __asm volatile("dsb sy\n\tisb sy" ::: "memory"); }

/* The stores into code, one instruction each, so that each width is the one named. */
static inline void store8(void *p, uint32_t v) { __asm volatile("strb %1, [%0]" : : "r"(p), "r"(v) : "memory"); }
static inline void store16(void *p, uint32_t v) { __asm volatile("strh %1, [%0]" : : "r"(p), "r"(v) : "memory"); }
/* STR, also at an address that isn't word aligned (the M33 takes it, CCR.UNALIGN_TRP being 0 out of reset). */
static inline void store32(void *p, uint32_t v) { __asm volatile("str %1, [%0]" : : "r"(p), "r"(v) : "memory"); }

/* 0 once a check failed: main's result, and so r0. */
extern int code_ok;

static inline void check(int holds) {
    if (!holds) code_ok = 0;
}

/* Copies the piece [START, END) word by word into DST, then the barriers; a piece longer than DST fails the check
 * and copies nothing. */
static inline void copy_piece(code_t dst, const uint8_t *start, const uint8_t *end) {
    uint32_t n = (uint32_t)(end - start) / 4u;
    check(n <= CODE_WORDS);
    volatile uint32_t *d = dst;
    const uint32_t *s = (const uint32_t *)(const void *)start;
    for (uint32_t i = 0; i < n && n <= CODE_WORDS; i++) d[i] = s[i];
    barriers();
}

/* The checksum of a case: FNV-1a over the bytes of each result, by value. */
#define MIX_START 2166136261u
static inline uint32_t mix(uint32_t h, uint32_t v) {
    for (int i = 0; i < 4; i++) h = (h ^ ((v >> (8 * i)) & 0xffu)) * 16777619u;
    return h;
}

#endif
