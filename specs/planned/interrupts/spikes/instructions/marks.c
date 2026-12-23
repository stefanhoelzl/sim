/* marks: a QEMU TCG plugin. It counts the instructions executed; at each execution of an address given as mark=ADDR
 * it writes "ADDR COUNT" to the file out=FILE, the count before that instruction. */
#include <glib.h>
#include <inttypes.h>
#include <qemu-plugin.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;

enum { MARKS = 16 };
static uint64_t count, marks[MARKS];
static int n;
static FILE *out;

static void on_mark(unsigned int vcpu, void *address) {
    (void)vcpu;
    fprintf(out, "%" PRIx64 " %" PRIu64 "\n", (uint64_t)(uintptr_t)address, count);
}

static void on_exec(unsigned int vcpu, void *data) {
    (void)vcpu;
    (void)data;
    count++;
}

static void on_tb(struct qemu_plugin_tb *tb, void *data) {
    (void)data;
    for (size_t i = 0; i < qemu_plugin_tb_n_insns(tb); i++) {
        struct qemu_plugin_insn *insn = qemu_plugin_tb_get_insn(tb, i);
        uint64_t pc = qemu_plugin_insn_vaddr(insn);
        for (int k = 0; k < n; k++)
            if (marks[k] == pc)
                qemu_plugin_register_vcpu_insn_exec_cb(insn, on_mark, QEMU_PLUGIN_CB_NO_REGS, (void *)(uintptr_t)pc);
        qemu_plugin_register_vcpu_insn_exec_cb(insn, on_exec, QEMU_PLUGIN_CB_NO_REGS, NULL);
    }
}

static void on_end(void *data) {
    (void)data;
    fclose(out);
}

QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id, const qemu_info_t *info, int argc, char **argv) {
    (void)info;
    for (int i = 0; i < argc; i++) {
        if (!strncmp(argv[i], "mark=", 5) && n < MARKS) marks[n++] = strtoull(argv[i] + 5, NULL, 16);
        if (!strncmp(argv[i], "out=", 4)) out = fopen(argv[i] + 4, "w");
    }
    if (!out) return -1;
    qemu_plugin_register_vcpu_tb_trans_cb(id, on_tb, NULL);
    qemu_plugin_register_atexit_cb(id, on_end, NULL);
    return 0;
}
