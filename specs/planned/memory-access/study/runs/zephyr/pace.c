/* pace: a QEMU TCG plugin of run 1 (../README.md, "Run 1") that gives a UART its input one byte at a time, each at
 * the same instruction of every run. QEMU's file chardev alone delivers each byte when its main loop gets to it, at
 * a host-timed point of the guest's run, so the guest takes its interrupts at other instructions from run to run.
 *
 * At each execution of the instruction at pc= while input is left, the callback writes the next byte of in= to the
 * FIFO fifo= (the chardev's input-path), and waits, the vCPU held, until the UART's STATE register at state= shows
 * RX full (bit 1): the main loop has delivered it. The byte's interrupt is then pending from the same instruction
 * on. The vCPU runs during the wait, so -icount's clock doesn't warp to the next timer, as it does while every CPU
 * is idle or stopped (a debugger's breakpoint stop warps it).
 *
 *   -plugin libpace.so,pc=ADDR,in=FILE,fifo=PATH,state=ADDR
 *
 * The FIFO needs a writer before QEMU starts, or the chardev's open blocks: runs.py holds one open. */
#include <errno.h>
#include <fcntl.h>
#include <glib.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include <qemu-plugin.h>

QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;

enum { WAIT_SECONDS = 60 };

static uint64_t pace_pc = UINT64_MAX, state_addr = UINT64_MAX;
static char *fifo_path;
static gchar *input;
static gsize input_len, next;
static int fifo_fd = -1;

static void fail(const char *what) {
    fprintf(stderr, "pace: %s (byte %zu of %zu)\n", what, (size_t)next, (size_t)input_len);
    exit(1);
}

static bool rx_full(GByteArray *buf) {
    if (!qemu_plugin_read_memory_vaddr(state_addr, buf, 4)) {
        fail("cannot read the UART's STATE");
    }
    return buf->data[0] & 2u;
}

static void on_pace(unsigned int vcpu, void *udata) {
    if (next >= input_len) {
        return;
    }
    if (fifo_fd < 0 && (fifo_fd = open(fifo_path, O_WRONLY | O_NONBLOCK)) < 0) {
        fail("cannot open the FIFO");
    }
    g_autoptr(GByteArray) buf = g_byte_array_new();
    if (rx_full(buf)) {
        fail("the UART holds a byte at the pace point");
    }
    if (write(fifo_fd, &input[next], 1) != 1) {
        fail("cannot write the FIFO");
    }
    struct timespec start, now, pause = {0, 100000};
    clock_gettime(CLOCK_MONOTONIC, &start);
    while (!rx_full(buf)) {
        clock_gettime(CLOCK_MONOTONIC, &now);
        if (now.tv_sec - start.tv_sec > WAIT_SECONDS) {
            fail("the UART didn't receive the byte");
        }
        nanosleep(&pause, NULL);
    }
    next++;
}

static void on_tb(struct qemu_plugin_tb *tb, void *udata) {
    for (size_t i = 0; i < qemu_plugin_tb_n_insns(tb); i++) {
        struct qemu_plugin_insn *insn = qemu_plugin_tb_get_insn(tb, i);
        if (qemu_plugin_insn_vaddr(insn) == pace_pc) {
            qemu_plugin_register_vcpu_insn_exec_cb(insn, on_pace, QEMU_PLUGIN_CB_NO_REGS, NULL);
        }
    }
}

static void at_exit(qemu_plugin_id_t id, void *p) {
    if (next < input_len) {
        fprintf(stderr, "pace: %zu of %zu bytes given at the end\n", (size_t)next, (size_t)input_len);
    }
    if (fifo_fd >= 0) {
        close(fifo_fd);
    }
}

QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id, const qemu_info_t *info, int argc, char **argv) {
    const char *in = NULL;
    for (int i = 0; i < argc; i++) {
        g_auto(GStrv) t = g_strsplit(argv[i], "=", 2);
        if (!t[0] || !t[1]) {
            fprintf(stderr, "pace: bad option %s\n", argv[i]);
            return -1;
        } else if (!strcmp(t[0], "pc")) {
            pace_pc = g_ascii_strtoull(t[1], NULL, 0);
        } else if (!strcmp(t[0], "state")) {
            state_addr = g_ascii_strtoull(t[1], NULL, 0);
        } else if (!strcmp(t[0], "fifo")) {
            fifo_path = g_strdup(t[1]);
        } else if (!strcmp(t[0], "in")) {
            in = argv[i] + 3;
        } else {
            fprintf(stderr, "pace: unknown option %s\n", argv[i]);
            return -1;
        }
    }
    if (pace_pc == UINT64_MAX || state_addr == UINT64_MAX || !fifo_path || !in) {
        fprintf(stderr, "pace: needs pc=, state=, fifo=, and in=\n");
        return -1;
    }
    if (!g_file_get_contents(in, &input, &input_len, NULL)) {
        fprintf(stderr, "pace: cannot read %s\n", in);
        return -1;
    }
    qemu_plugin_register_vcpu_tb_trans_cb(id, on_tb, NULL);
    qemu_plugin_register_atexit_cb(id, at_exit, NULL);
    return 0;
}
