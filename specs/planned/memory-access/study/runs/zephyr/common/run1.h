/* Run 1's window and exit (../../README.md, "Run 1"): the plugin's window=pc opens at the first execution of
 * run1_start and closes at the first execution of run1_stop after it, so both are functions of their own, never
 * inlined. The exit is Arm semihosting's SYS_EXIT (0x18, ADP_Stopped_ApplicationExit), which QEMU handles at the
 * BKPT 0xAB itself with -semihosting-config enable=on: no BKPT reaches Zephyr's fault handler. */
#ifndef RUN1_H
#define RUN1_H

__attribute__((noinline)) void run1_start(void);
__attribute__((noinline)) void run1_stop(void);
__attribute__((noreturn)) void run1_exit(void);

#endif
