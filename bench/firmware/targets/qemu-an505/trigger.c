/* QEMU's trigger handler (specs/planned/cortex-m-core/competitor-benchmark.md "The triggers"). QEMU has no halting
 * debug: a BKPT escalates to HardFault (DebugMonitor disabled), whose vector common/startup.c points at
 * Trigger_Handler. No debugger is attached (a GDB breakpoint makes QEMU run every instruction of its page one at a
 * time); the handler signals the harness (tools/bench/bench.py) through semihosting files in QEMU's working directory:
 *   - at each stop it writes one byte to the FIFO `stop` ('0', '1', or '2' for BKPT #0 to #2, 'f' for any other
 *     fault) and waits for one byte on the FIFO `go`;
 *   - at '1' and '2' it moves the stacked pc past the BKPT and returns;
 *   - at '0' and 'f' it first writes the output buffer to `out.bin` and the stacked r0 to `r0.bin`, and after the go
 *     ends QEMU with SYS_EXIT. */
#include <stdint.h>

#include "bench.h"

/* Arm semihosting: the operations, the open modes ("rb", "wb"), and the exit reasons (legacy's values,
 * legacy/bench/firmware/common/bench.c). */
#define SYS_OPEN 0x01u
#define SYS_CLOSE 0x02u
#define SYS_WRITE 0x05u
#define SYS_READ 0x06u
#define SYS_EXIT 0x18u
#define MODE_RB 1u
#define MODE_WB 5u
#define APPLICATION_EXIT 0x20026u
#define RUNTIME_ERROR 0x20023u

/* One semihosting call: `BKPT 0xAB`, which QEMU serves itself (-semihosting-config enable=on,target=native). */
static uint32_t semihost(uint32_t op, const void *arg) {
    register uint32_t r0 __asm("r0") = op;
    register const void *r1 __asm("r1") = arg;
    __asm volatile("bkpt 0xab" : "+r"(r0) : "r"(r1) : "memory");
    return r0;
}

static uint32_t sh_open(const char *name, uint32_t len, uint32_t mode) {
    const uint32_t a[3] = {(uint32_t)name, mode, len};
    return semihost(SYS_OPEN, a);
}

static void sh_rw(uint32_t op, uint32_t fd, const void *buf, uint32_t n) {
    const uint32_t a[3] = {fd, (uint32_t)buf, n};
    semihost(op, a);
}

static void sh_file(const char *name, uint32_t len, const void *buf, uint32_t n) {
    uint32_t fd = sh_open(name, len, MODE_WB);
    sh_rw(SYS_WRITE, fd, buf, n);
    semihost(SYS_CLOSE, &fd);
}

static uint32_t stop_fd, go_fd;
static uint32_t opened;

/* FRAME: the stacked frame of the exception: r0, r1, r2, r3, r12, lr, the return address (the BKPT's), xPSR. */
__attribute__((used)) void trigger(uint32_t *frame) {
    uint32_t insn = *(const uint16_t *)frame[6];
    int bkpt = (insn & 0xFF00u) == 0xBE00u && (insn & 0xFFu) <= 2u;
    char c = bkpt ? (char)('0' + (insn & 0xFFu)) : 'f';
    if (!opened) {
        stop_fd = sh_open("stop", 4, MODE_WB);
        go_fd = sh_open("go", 2, MODE_RB);
        opened = 1;
    }
    if (c == '0' || c == 'f') {
        sh_file("out.bin", 7, bench_out, bench_out_len < BENCH_OUT_SIZE ? bench_out_len : BENCH_OUT_SIZE);
        sh_file("r0.bin", 6, &frame[0], 4);
    }
    sh_rw(SYS_WRITE, stop_fd, &c, 1);
    sh_rw(SYS_READ, go_fd, &c, 1);
    if (!bkpt || insn == 0xBE00u) {
        for (;;) semihost(SYS_EXIT, (const void *)(bkpt && frame[0] == 1u ? APPLICATION_EXIT : RUNTIME_ERROR));
    }
    frame[6] += 2;
}

/* HardFault: the frame is on the main stack (no thread runs on the process stack at a trigger). In .boot (bench.h), so
 * that the vector reaches flash in membench-code too, where the rest of the code runs from RAM. Its call of trigger,
 * and trigger's strings and state, are in RAM there: a fault before Reset_Handler's copy ends (only one inside the copy
 * loop) still reaches RAM that isn't copied. */
BENCH_BOOT __attribute__((naked)) void Trigger_Handler(void) {
    __asm volatile("mov r0, sp\n"
                   "push {r0, lr}\n"
                   "bl trigger\n"
                   "pop {r0, pc}\n");
}
