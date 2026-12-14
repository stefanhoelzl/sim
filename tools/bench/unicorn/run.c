/* The competitor benchmark's Unicorn runner (specs/architecture/benchmarks.md, "The stop protocol"), built by
 * tools/tool/bench_unicorn.py against the Unicorn C library of tools/tool/unicorn.py:
 *
 *   run ELF BENCH_OUT BENCH_OUT_LEN
 *
 * It loads the ELF's PT_LOAD segments into the regions of bench/firmware/targets/unicorn/memory.ld, starts a Cortex-M33
 * from the vector table, and speaks the stop protocol of tools/bench/core.py in its working directory: Unicorn reports
 * every exception to the interrupt hook instead of taking it; at a BKPT #0 to #2 the hook writes '0' to '2' to the FIFO
 * `stop` ('f' for any other exception) and waits for one byte on the FIFO `go`. Past BKPT #1 and #2 the run goes on at
 * the next instruction; at the end it writes the output buffer (at the addresses BENCH_OUT and BENCH_OUT_LEN, which the
 * harness reads from the ELF's symbols) to `out.bin` and r0 to `r0.bin` (4 bytes, little-endian). Exit 0 after BKPT #0,
 * else 1, with one line on stderr.
 *
 * The bench peripherals of membench-registers are one window at BP_BASE into their C model
 * (../peripherals/bench_peripherals.c, specs/planned/memory-access/bench-peripherals-competitors.md). An access the
 * model refuses (an offset outside the five blocks) or one narrower than a word is a bus error: the run ends there,
 * with a line that names the address. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <unicorn/unicorn.h>

#include "bench_peripherals.h"

#define FLASH 0x08000000u
#define FLASH_SIZE (2u << 20)
#define RAM 0x20000000u
#define RAM_SIZE (768u << 10)
#define EXCP_BKPT 7u /* Unicorn's (QEMU's) exception number of BKPT */
#define BENCH_OUT_SIZE 4096u

static FILE *stop_fifo, *go_fifo;
static char end; /* the stop byte that ended the run, 0 while it runs */
static int bus_error;            /* an access to the bench peripherals failed: */
static uint32_t bus_error_at;    /* its address */
static unsigned bus_error_size;  /* and its width in bytes */

static void fail(const char *what) {
    fprintf(stderr, "run: %s\n", what);
    exit(1);
}

static void stopped(char byte) {
    if (fputc(byte, stop_fifo) == EOF || fflush(stop_fifo)) fail("stop: write failed");
    if (fgetc(go_fifo) == EOF) fail("go: closed");
}

static void on_exception(uc_engine *uc, uint32_t intno, void *data) {
    (void)data;
    uint32_t pc = 0;
    uint16_t insn = 0;
    uc_reg_read(uc, UC_ARM_REG_PC, &pc);
    char byte = 'f';
    if (intno == EXCP_BKPT && uc_mem_read(uc, pc, &insn, 2) == UC_ERR_OK && (insn & 0xFF00u) == 0xBE00u &&
        (insn & 0xFFu) <= 2u)
        byte = (char)('0' + (insn & 0xFFu));
    if (byte == '1' || byte == '2') {
        stopped(byte);
        uint32_t next = (pc + 2) | 1u; /* Thumb */
        uc_reg_write(uc, UC_ARM_REG_PC, &next);
        return;
    }
    end = byte;
    uc_emu_stop(uc);
}

/* A bus error at the bench peripherals' OFFSET: the run stops. */
static void bench_bus_error(uc_engine *uc, uint64_t offset, unsigned size) {
    if (!bus_error) {
        bus_error = 1;
        bus_error_at = BP_BASE + (uint32_t)offset;
        bus_error_size = size;
    }
    end = 'f';
    uc_emu_stop(uc);
}

static uint64_t bench_read(uc_engine *uc, uint64_t offset, unsigned size, void *model) {
    uint32_t value = 0;
    if (size != 4 || bp_read(model, (uint32_t)offset, &value)) bench_bus_error(uc, offset, size);
    return value;
}

static void bench_write(uc_engine *uc, uint64_t offset, unsigned size, uint64_t value, void *model) {
    if (size != 4 || bp_write(model, (uint32_t)offset, (uint32_t)value)) bench_bus_error(uc, offset, size);
}

/* The ELF file PATH into UC: each PT_LOAD segment's file bytes at its physical address. */
static void load(uc_engine *uc, const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f) fail("cannot open the ELF");
    static uint8_t elf[8u << 20];
    size_t n = fread(elf, 1, sizeof elf, f);
    fclose(f);
    if (n < 52 || memcmp(elf, "\x7f" "ELF\x01\x01", 6)) fail("not a 32-bit little-endian ELF");
    uint32_t phoff;
    uint16_t phentsize, phnum;
    memcpy(&phoff, elf + 28, 4);
    memcpy(&phentsize, elf + 42, 2);
    memcpy(&phnum, elf + 44, 2);
    for (uint32_t i = 0; i < phnum; i++) {
        uint32_t ph[8];
        if (phoff + (i + 1) * (size_t)phentsize > n || phentsize < sizeof ph) fail("bad program header");
        memcpy(ph, elf + phoff + i * phentsize, sizeof ph);
        uint32_t type = ph[0], offset = ph[1], paddr = ph[3], filesz = ph[4];
        if (type != 1 || filesz == 0) continue;
        if ((size_t)offset + filesz > n || uc_mem_write(uc, paddr, elf + offset, filesz) != UC_ERR_OK)
            fail("a segment outside the flash and the SRAM");
    }
}

static void write_file(const char *name, const void *buf, size_t n) {
    FILE *f = fopen(name, "wb");
    if (!f || fwrite(buf, 1, n, f) != n || fclose(f)) fail(name);
}

int main(int argc, char **argv) {
    if (argc != 4) fail("usage: run ELF BENCH_OUT BENCH_OUT_LEN");
    uint32_t out_at = (uint32_t)strtoul(argv[2], 0, 0), len_at = (uint32_t)strtoul(argv[3], 0, 0);
    uc_engine *uc;
    uc_hook hook;
    struct bp *model = bp_create();
    if (!model || uc_open(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS, &uc) != UC_ERR_OK ||
        uc_ctl_set_cpu_model(uc, UC_CPU_ARM_CORTEX_M33) != UC_ERR_OK ||
        uc_mem_map(uc, FLASH, FLASH_SIZE, UC_PROT_ALL) != UC_ERR_OK ||
        uc_mem_map(uc, RAM, RAM_SIZE, UC_PROT_ALL) != UC_ERR_OK ||
        uc_mmio_map(uc, BP_BASE, BP_SIZE, bench_read, model, bench_write, model) != UC_ERR_OK)
        fail("Unicorn set-up failed");
    load(uc, argv[1]);
    uint32_t vectors[2];
    if (uc_mem_read(uc, FLASH, vectors, sizeof vectors) != UC_ERR_OK ||
        uc_reg_write(uc, UC_ARM_REG_SP, &vectors[0]) != UC_ERR_OK ||
        uc_hook_add(uc, &hook, UC_HOOK_INTR, (void *)on_exception, 0, 1, 0) != UC_ERR_OK)
        fail("Unicorn set-up failed");
    stop_fifo = fopen("stop", "wb");
    go_fifo = fopen("go", "rb");
    if (!stop_fifo || !go_fifo) fail("cannot open the FIFOs stop and go");
    uc_err err = uc_emu_start(uc, vectors[1] | 1u, 0, 0, 0);
    if (!end) end = 'f'; /* stopped without an exception: an emulation error */
    uint32_t r0 = 0, len = 0;
    static char out[BENCH_OUT_SIZE];
    uc_reg_read(uc, UC_ARM_REG_R0, &r0);
    if (uc_mem_read(uc, len_at, &len, 4) != UC_ERR_OK || len > BENCH_OUT_SIZE ||
        uc_mem_read(uc, out_at, out, len) != UC_ERR_OK)
        len = 0;
    write_file("out.bin", out, len);
    write_file("r0.bin", &r0, 4);
    stopped(end);
    if (bus_error) {
        fprintf(stderr, "run: a bus error at the bench peripherals: %u bytes at 0x%08x\n", bus_error_size,
                (unsigned)bus_error_at);
        return 1;
    }
    if (end != '0') {
        fprintf(stderr, "run: stopped (%s)\n", uc_strerror(err));
        return 1;
    }
    return 0;
}
