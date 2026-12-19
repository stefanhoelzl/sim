/* code-self-modifying (specs/architecture/benchmarks.md, "The test firmware of code in RAM"): the study's
 * code-written (H14) and the stores into code that the marks must see. Inside the window main copies the pieces of
 * self_modifying_code.S to RAM, writes into them, and runs them after DSB and ISB; each case checks what the written
 * code returns and prints one line `checksum: 0x%08x` over its results. r0 is 1 when every check holds. */
#include "code_in_ram.h"

PIECE(movs);
PIECE(byte);
PIECE(pair);
PIECE(three);
PIECE(stale);
PIECE(fresh);
PIECE(movw);
PIECE(next);
PIECE(literal);
extern const uint8_t next_target[], literal_word[];

int code_ok = 1;

static code_t ram_movs, ram_byte, ram_pair, ram_three, ram_stale, ram_movw, ram_next, ram_literal, ram_same;
static code_t slots[4];

/* The encodings written: MOVS Rd, #imm8 (T1) and the MOVW's second halfword (T3) [DDI0553 rB.z §C2.4.80,
 * §C2.4.81]. */
static uint32_t movs(uint32_t rd, uint32_t imm8) { return 0x2000u | rd << 8 | imm8; }
static uint32_t movw_low(uint32_t imm3, uint32_t imm8) { return imm3 << 12 | imm8; }

/* The result R checked against WANT and mixed into H. */
static uint32_t expect(uint32_t h, uint32_t r, uint32_t want) {
    check(r == want);
    return mix(h, r);
}

/* A MOVS r0, #imm rewritten by a halfword store, then run, for 64 values. */
static uint32_t rewritten(void) {
    copy_piece(ram_movs, movs_start, movs_end);
    uint32_t h = MIX_START;
    for (uint32_t k = 0; k < 64; k++) {
        uint32_t imm = (k * 37u + 5u) & 0xffu;
        store16(ram_movs, movs(0, imm));
        barriers();
        h = expect(h, call1(ram_movs, 0), imm);
    }
    return h;
}

/* A store of each width into code: a byte into an immediate, a word over two 16-bit instructions, an unaligned word
 * over three halfwords, an STM of four words, the second halfword of a 32-bit instruction alone. */
static uint32_t widths(void) {
    static const uint32_t bytes[] = {0, 1, 0x80, 0xff};
    static const uint32_t ab[][2] = {{3, 4}, {200, 100}, {0, 0xff}};
    static const uint32_t imm[][2] = {{0, 0x12}, {7, 0xff}, {3, 0}};
    uint32_t h = MIX_START;
    copy_piece(ram_byte, byte_start, byte_end);
    for (unsigned k = 0; k < 4; k++) {
        store8((uint8_t *)ram_byte + 2, bytes[k]);
        barriers();
        h = expect(h, call1(ram_byte, 0), 5u + bytes[k]);
    }
    copy_piece(ram_pair, pair_start, pair_end);
    copy_piece(ram_three, three_start, three_end);
    for (unsigned k = 0; k < 3; k++) {
        store32(ram_pair, movs(0, ab[k][0]) | movs(1, ab[k][1]) << 16);
        /* bytes 1 to 4: the first MOVS's high byte (0x20, r0) kept, the second MOVS, the third's immediate */
        store32((uint8_t *)ram_three + 1, 0x20u | movs(1, ab[k][0]) << 8 | ab[k][1] << 24);
        barriers();
        h = expect(h, call1(ram_pair, 0), ab[k][0] + ab[k][1]);
        h = expect(h, call1(ram_three, 0), 1u + ab[k][0] + ab[k][1]);
    }
    copy_piece(ram_stale, stale_start, stale_end);
    h = expect(h, call1(ram_stale, 0), 3);
    __asm volatile("ldm %1, {r2, r3, r4, r5}\n\tstm %0, {r2, r3, r4, r5}"
                   : : "r"(ram_stale), "r"(fresh_start) : "r2", "r3", "r4", "r5", "memory");
    barriers();
    h = expect(h, call1(ram_stale, 0), ((10u + 20u) << 2) ^ 40u);
    check(call1(fresh_start, 0) == (((10u + 20u) << 2) ^ 40u));
    copy_piece(ram_movw, movw_start, movw_end);
    for (unsigned k = 0; k < 3; k++) {
        store16((uint8_t *)ram_movw + 4, movw_low(imm[k][0], imm[k][1]));
        barriers();
        h = expect(h, call1(ram_movw, 0), 0x5000u | imm[k][0] << 8 | imm[k][1]);
    }
    return h;
}

/* A store into the instruction right after the ISB, by the piece itself. */
static uint32_t next(void) {
    static const uint32_t imm[] = {1, 42, 0xff, 0};
    copy_piece(ram_next, next_start, next_end);
    uint8_t *target = (uint8_t *)ram_next + (next_target - next_start);
    uint32_t h = MIX_START;
    for (unsigned k = 0; k < 4; k++)
        h = expect(h, call2(ram_next, movs(0, imm[k]), (uint32_t)(uintptr_t)target), imm[k]);
    return h;
}

/* pico's interrupt-chain slot: PUSH {lr}; LDR r1, [pc, #4]; BLX r1; POP {pc}; then the handler's address, written per
 * entry and branched to; then slot 0 written again with another handler. */
static const uint16_t slot_code[4] = {0xb500u, 0x4901u, 0x4788u, 0xbd00u};
static __attribute__((noinline)) uint32_t triple(uint32_t x) { return 3u * x + 1u; }
static __attribute__((noinline)) uint32_t flip(uint32_t x) { return x ^ 0xa5a5u; }
static __attribute__((noinline)) uint32_t rotate(uint32_t x) { return x << 7 | x >> 25; }
static __attribute__((noinline)) uint32_t negate(uint32_t x) { return ~x + 17u; }
static fn1_t const handlers[4] = {triple, flip, rotate, negate};

static void write_slot(unsigned k, fn1_t handler) {
    for (unsigned i = 0; i < 4; i++) store16((uint8_t *)slots[k] + 2 * i, slot_code[i]);
    store32((uint8_t *)slots[k] + 8, thumb((const void *)handler));
}

static uint32_t chain(void) {
    uint32_t h = MIX_START;
    for (unsigned k = 0; k < 4; k++) write_slot(k, handlers[k]);
    barriers();
    for (uint32_t k = 0; k < 4; k++) h = expect(h, call1(slots[k], 1000u + k), handlers[k](1000u + k));
    write_slot(0, negate);
    barriers();
    return expect(h, call1(slots[0], 7), negate(7));
}

/* A literal word beside the code changed, then loaded by that code: a write of data, so no barriers. */
static uint32_t literal(void) {
    static const uint32_t words[] = {0x01234567u, 0xdeadbeefu, 0};
    copy_piece(ram_literal, literal_start, literal_end);
    uint8_t *word = (uint8_t *)ram_literal + (literal_word - literal_start);
    uint32_t h = MIX_START;
    for (unsigned k = 0; k < 3; k++) {
        store32(word, words[k]);
        h = expect(h, call1(ram_literal, 0), words[k]);
    }
    return h;
}

/* A store that writes the bytes already there, then the code run again: a halfword over `movs`, a word over `pair`. */
static uint32_t same(void) {
    uint32_t h = MIX_START;
    copy_piece(ram_same, movs_start, movs_end);
    store16(ram_same, movs(0, 77));
    barriers();
    h = expect(h, call1(ram_same, 0), 77);
    store16(ram_same, ((volatile uint32_t *)ram_same)[0] & 0xffffu);
    barriers();
    h = expect(h, call1(ram_same, 0), 77);
    copy_piece(ram_same, pair_start, pair_end);
    h = expect(h, call1(ram_same, 0), 3);
    store32(ram_same, ((volatile uint32_t *)ram_same)[0]);
    barriers();
    return expect(h, call1(ram_same, 0), 3);
}

int main(void) {
    uint32_t h[6];
    bench_start_trigger();
    h[0] = rewritten();
    h[1] = widths();
    h[2] = next();
    h[3] = chain();
    h[4] = literal();
    h[5] = same();
    bench_stop_trigger();
    for (unsigned k = 0; k < 6; k++) bench_printf("checksum: 0x%08x\n", (unsigned)h[k]);
    return code_ok ? 0 : 1;
}
