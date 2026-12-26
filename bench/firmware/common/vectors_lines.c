/* The vectors of the interrupts 0 to 109, behind startup.c's 16 words (sections.ld and sections-ram.ld place the
 * section .vectors in link order, so this file follows startup.c): the bench board's lines 0 to 9 are the interrupts
 * 100 to 109 on every platform (bench_regs.h), the words 116 to 125 of the table. Only firmware that takes an
 * interrupt of the board links this file. A line's handler is LineN_Handler, a failure unless the firmware defines its
 * own; no other interrupt has one. */
#include "bench.h"

extern void Exception_Handler(void);

#define LINES(X) X(0) X(1) X(2) X(3) X(4) X(5) X(6) X(7) X(8) X(9)
#define FAILS(n) BENCH_BOOT __attribute__((weak)) void Line##n##_Handler(void) { bench_exit(0); }
LINES(FAILS)

typedef void (*vector_t)(void);
#define FAIL_10 Exception_Handler, Exception_Handler, Exception_Handler, Exception_Handler, Exception_Handler, \
                Exception_Handler, Exception_Handler, Exception_Handler, Exception_Handler, Exception_Handler
#define HANDLER(n) Line##n##_Handler,
__attribute__((section(".vectors"), used)) const vector_t vectors_lines[110] = {
    FAIL_10, FAIL_10, FAIL_10, FAIL_10, FAIL_10, FAIL_10, FAIL_10, FAIL_10, FAIL_10, FAIL_10, LINES(HANDLER)};
