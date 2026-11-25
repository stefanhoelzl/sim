/* The benchmark firmware's interface between the ports (coremark-port/, embench-port/) and common/
 * (specs/planned/cortex-m-core/benchmarks.md "The firmware"). No semihosting: the output goes into bench_out in SRAM,
 * the run ends in BKPT #0 with r0 the verdict, and each benchmark's start and stop triggers are BKPT #1 and BKPT #2,
 * so that every simulator stops at the same points. */
#ifndef BENCH_H
#define BENCH_H

#include <stdarg.h>
#include <stdint.h>

/* The output: bench_out_len bytes in bench_out, which a debugger reads after the end. */
#define BENCH_OUT_SIZE 4096u
extern char bench_out[BENCH_OUT_SIZE];
extern uint32_t bench_out_len;

/* Formats into bench_out (%s %d %u %x, the '0' flag, a width, 'l'); output past its end is dropped. */
void bench_printf(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
void bench_vprintf(const char *fmt, va_list ap);

/* Ends the run: BKPT #0 with r0 = 1 for success, 0 for failure. */
void bench_exit(int ok) __attribute__((noreturn));

/* The triggers around the measured work: BKPT #1 before it, BKPT #2 after it; a debugger resumes past each. */
static inline void bench_start_trigger(void) { __asm volatile("bkpt #1" ::: "memory"); }
static inline void bench_stop_trigger(void) { __asm volatile("bkpt #2" ::: "memory"); }

#endif
