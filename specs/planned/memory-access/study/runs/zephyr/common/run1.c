/* Run 1's window functions and exit (run1.h). */
#include "run1.h"

/* empty: the window's marks; the asm keeps the compiler from merging or dropping them */
__attribute__((noinline)) void run1_start(void) { __asm__ volatile("" ::: "memory"); }
__attribute__((noinline)) void run1_stop(void) { __asm__ volatile("" ::: "memory"); }

/* On AArch32, SYS_EXIT's r1 is the reason itself; QEMU exits with 0 for ADP_Stopped_ApplicationExit */
__attribute__((noreturn)) void run1_exit(void) {
    register unsigned int r0 __asm__("r0") = 0x18u;    /* SYS_EXIT */
    register unsigned int r1 __asm__("r1") = 0x20026u; /* ADP_Stopped_ApplicationExit */
    __asm__ volatile("bkpt 0xab" : : "r"(r0), "r"(r1) : "memory");
    for (;;) {
    }
}
