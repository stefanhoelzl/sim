/* access-counts: a QEMU TCG plugin (spike, specs/planned/memory-access/spikes/qemu-access-counts.md). It counts the
 * data accesses of each instruction address (the site) by the accessed address's 512 MB region of the Armv8-M memory
 * map, the width, and the direction, inside a window, and writes one line per (site, region, width, direction).
 *
 * Options (-plugin access-counts.so,OPT=VAL,...):
 *   out=FILE         the per-site counts (TSV); default: stderr through qemu_plugin_outs
 *   window=bkpt      (default) from the first execution of the instruction after BKPT #1 to the first execution of
 *                    BKPT #2 after it: the bench triggers' window, without the trigger handler's accesses
 *   window=pc        from the first execution of start=ADDR to the first execution of end=ADDR after it
 *   window=all       the whole run
 *   execs=on         also count each site's executions in the window (an insn callback on every instruction; the
 *                    check's independent count, which knows nothing of the memory callbacks)
 * Single vCPU only (mps2-an505). */
#include <glib.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <qemu-plugin.h>

QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;

enum { REGIONS = 8, SHIFTS = 4, DIRS = 2 };

typedef struct {
    uint64_t pc;
    uint64_t execs;
    uint64_t n[REGIONS][SHIFTS][DIRS];
} Site;

static GHashTable *sites; /* pc -> Site*, one per instruction address however often it is translated */
static GMutex lock;
static bool open_, closed, count_execs;
static enum { W_BKPT, W_PC, W_ALL } mode = W_BKPT;
static uint64_t start_pc = UINT64_MAX, end_pc = UINT64_MAX;
static char *out_path;
static uint64_t opens, closes, wide; /* window events; accesses wider than 8 bytes (none expected) */

static Site *site_of(uint64_t pc) {
    g_mutex_lock(&lock);
    Site *s = g_hash_table_lookup(sites, &pc);
    if (!s) {
        s = g_new0(Site, 1);
        s->pc = pc;
        g_hash_table_insert(sites, &s->pc, s);
    }
    g_mutex_unlock(&lock);
    return s;
}

static void on_mem(unsigned int vcpu, qemu_plugin_meminfo_t info, uint64_t vaddr, void *udata) {
    if (!open_) {
        return;
    }
    unsigned shift = qemu_plugin_mem_size_shift(info);
    if (shift >= SHIFTS) {
        wide++;
        return;
    }
    ((Site *)udata)->n[(vaddr >> 29) & 7][shift][qemu_plugin_mem_is_store(info) ? 1 : 0]++;
}

static void on_exec(unsigned int vcpu, void *udata) {
    if (open_) {
        ((Site *)udata)->execs++;
    }
}

static void on_start(unsigned int vcpu, void *udata) {
    if (!open_ && !closed) {
        open_ = true;
        opens++;
    }
}

static void on_end(unsigned int vcpu, void *udata) {
    if (open_) {
        open_ = false;
        closed = true;
        closes++;
    }
}

static void on_tb(struct qemu_plugin_tb *tb, void *udata) {
    for (size_t i = 0; i < qemu_plugin_tb_n_insns(tb); i++) {
        struct qemu_plugin_insn *insn = qemu_plugin_tb_get_insn(tb, i);
        uint64_t pc = qemu_plugin_insn_vaddr(insn);
        if (mode == W_BKPT && qemu_plugin_insn_size(insn) == 2) {
            uint16_t op;
            qemu_plugin_insn_data(insn, &op, 2);
            if (op == 0xBE01u) {
                start_pc = pc + 2; /* the instruction after it: the handler has returned */
            } else if (op == 0xBE02u) {
                end_pc = pc;
            }
        }
        /* the window callbacks first, so that the start instruction's own access counts and the end's does not */
        if (pc == start_pc) {
            qemu_plugin_register_vcpu_insn_exec_cb(insn, on_start, QEMU_PLUGIN_CB_NO_REGS, NULL);
        }
        if (pc == end_pc) {
            qemu_plugin_register_vcpu_insn_exec_cb(insn, on_end, QEMU_PLUGIN_CB_NO_REGS, NULL);
        }
        Site *s = site_of(pc);
        if (count_execs) {
            qemu_plugin_register_vcpu_insn_exec_cb(insn, on_exec, QEMU_PLUGIN_CB_NO_REGS, s);
        }
        qemu_plugin_register_vcpu_mem_cb(insn, on_mem, QEMU_PLUGIN_CB_NO_REGS, QEMU_PLUGIN_MEM_RW, s);
    }
}

static gint by_pc(gconstpointer a, gconstpointer b) {
    uint64_t x = (*(Site *const *)a)->pc, y = (*(Site *const *)b)->pc;
    return x < y ? -1 : x > y;
}

static void at_exit(void *p) {
    GString *o = g_string_new("");
    g_string_append_printf(o, "# window %s opens %" PRIu64 " closes %" PRIu64 " start 0x%" PRIx64 " end 0x%" PRIx64
                              " wide %" PRIu64 "\n# pc\tregion\tbytes\tdir\tcount\texecs\n",
                           mode == W_ALL ? "all" : mode == W_PC ? "pc" : "bkpt", opens, closes,
                           start_pc, end_pc, wide);
    GPtrArray *all = g_ptr_array_new();
    GHashTableIter it;
    gpointer k, v;
    g_hash_table_iter_init(&it, sites);
    while (g_hash_table_iter_next(&it, &k, &v)) {
        g_ptr_array_add(all, v);
    }
    g_ptr_array_sort(all, by_pc);
    for (guint i = 0; i < all->len; i++) {
        Site *s = g_ptr_array_index(all, i);
        bool any = false;
        for (int r = 0; r < REGIONS; r++)
            for (int w = 0; w < SHIFTS; w++)
                for (int d = 0; d < DIRS; d++)
                    if (s->n[r][w][d]) {
                        any = true;
                        g_string_append_printf(o, "0x%08" PRIx64 "\t%d\t%d\t%s\t%" PRIu64 "\t%" PRIu64 "\n", s->pc,
                                               r, 1 << w, d ? "store" : "load", s->n[r][w][d], s->execs);
                    }
        if (!any && s->execs) {
            g_string_append_printf(o, "0x%08" PRIx64 "\t-\t-\t-\t0\t%" PRIu64 "\n", s->pc, s->execs);
        }
    }
    if (out_path) {
        FILE *f = fopen(out_path, "w");
        if (f) {
            fputs(o->str, f);
            fclose(f);
        } else {
            qemu_plugin_outs("access-counts: cannot write out=\n");
        }
    } else {
        qemu_plugin_outs(o->str);
    }
    g_ptr_array_free(all, true);
    g_string_free(o, true);
}

QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id, const qemu_info_t *info, int argc, char **argv) {
    for (int i = 0; i < argc; i++) {
        g_auto(GStrv) t = g_strsplit(argv[i], "=", 2);
        if (!t[0] || !t[1]) {
            fprintf(stderr, "access-counts: bad option %s\n", argv[i]);
            return -1;
        } else if (!strcmp(t[0], "out")) {
            out_path = g_strdup(t[1]);
        } else if (!strcmp(t[0], "window")) {
            if (!strcmp(t[1], "bkpt")) {
                mode = W_BKPT;
            } else if (!strcmp(t[1], "pc")) {
                mode = W_PC;
            } else if (!strcmp(t[1], "all")) {
                mode = W_ALL;
            } else {
                fprintf(stderr, "access-counts: window=bkpt|pc|all\n");
                return -1;
            }
        } else if (!strcmp(t[0], "start")) {
            start_pc = g_ascii_strtoull(t[1], NULL, 0);
        } else if (!strcmp(t[0], "end")) {
            end_pc = g_ascii_strtoull(t[1], NULL, 0);
        } else if (!strcmp(t[0], "execs")) {
            if (!qemu_plugin_bool_parse(t[0], t[1], &count_execs)) {
                fprintf(stderr, "access-counts: execs=on|off\n");
                return -1;
            }
        } else {
            fprintf(stderr, "access-counts: unknown option %s\n", argv[i]);
            return -1;
        }
    }
    if (mode == W_PC && (start_pc == UINT64_MAX || end_pc == UINT64_MAX)) {
        fprintf(stderr, "access-counts: window=pc needs start= and end=\n");
        return -1;
    }
    if (mode == W_ALL) {
        open_ = true;
        opens = 1;
    }
    sites = g_hash_table_new(g_int64_hash, g_int64_equal);
    qemu_plugin_register_vcpu_tb_trans_cb(id, on_tb, NULL);
    qemu_plugin_register_atexit_cb(id, at_exit, NULL);
    return 0;
}
