/* The benchmark firmware's interface between the ports (coremark-port/, embench-port/) and common/
 * (specs/architecture/benchmarks.md, "The benchmark firmware"). No semihosting: the output goes into bench_out in SRAM,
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

/* The section of what runs before the start-up's copy of .data, or may be reached before it: Reset_Handler,
 * Exception_Handler, bench_exit, and QEMU's Trigger_Handler (targets/qemu-an505/trigger.c). sections.ld places it
 * with the code; sections-ram.ld keeps it in flash while the rest of the code runs from RAM
 * (specs/architecture/benchmarks.md, "membench"). QEMU's Trigger_Handler still calls trigger in RAM: a fault
 * inside the copy loop, the one fault before the copy ends, reaches RAM that isn't copied. */
#define BENCH_BOOT __attribute__((section(".boot")))

/* Ends the run: BKPT #0 with r0 = 1 for success, 0 for failure. */
void bench_exit(int ok) __attribute__((noreturn));

/* The triggers around the measured work: BKPT #1 before it, BKPT #2 after it; a debugger resumes past each. */
static inline void bench_start_trigger(void) { __asm volatile("bkpt #1" ::: "memory"); }
static inline void bench_stop_trigger(void) { __asm volatile("bkpt #2" ::: "memory"); }

/* A debug build of the firmware (BENCH_EVENTS), whose counts say what a kernel's calls do: a debug build of the bench
 * board's model prints its event counts here (specs/architecture/bench-board.md, "Events"). In every other
 * build nothing. */
#ifdef BENCH_EVENTS
#include "bench_regs.h"
static inline void bench_print_events(void) { CLK->EVENTS = 1u; }
#else
static inline void bench_print_events(void) {}
#endif

#endif
