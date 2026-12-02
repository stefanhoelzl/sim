/* Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never built by ./x: a copy of
 * tools/bench/unicorn/run.c with the bench FIFO and one bench port of ../model/bench_model.h, each a uc_mmio_map
 * region with a read and a write callback, at bench-board.md's addresses. Built against the Unicorn C library that
 * `./x tools` builds (the report gives the command). Everything else is the original's:
 *
 *   run ELF BENCH_OUT BENCH_OUT_LEN
 *
 * It loads the ELF's PT_LOAD segments into the regions of bench/firmware/targets/unicorn/memory.ld, starts a Cortex-M33
 * from the vector table, and speaks the stop protocol of tools/bench/bench.py in its working directory: Unicorn reports
 * every exception to the interrupt hook instead of taking it; at a BKPT #0 to #2 the hook writes '0' to '2' to the FIFO
 * `stop` ('f' for any other exception) and waits for one byte on the FIFO `go`. Past BKPT #1 and #2 the run goes on at
 * the next instruction; at the end it writes the output buffer (at the addresses BENCH_OUT and BENCH_OUT_LEN, which the
 * harness reads from the ELF's symbols) to `out.bin` and r0 to `r0.bin` (4 bytes, little-endian). Exit 0 after BKPT #0,
 * else 1, with one line on stderr. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <unicorn/unicorn.h>

#include "bench_model.h"

#define FLASH 0x08000000u
#define FLASH_SIZE (2u << 20)
#define RAM 0x20000000u
#define RAM_SIZE (768u << 10)
#define EXCP_BKPT 7u /* Unicorn's (QEMU's) exception number of BKPT */
#define BENCH_OUT_SIZE 4096u
#define BENCH_FIFO 0x40003000u
#define BENCH_PORT 0x40004000u

static struct bench_model model;

static uint64_t mmio_read(uc_engine *uc, uint64_t offset, unsigned size, void *block) {
    (void)uc, (void)size;
    return bm_read(&model, (int)(intptr_t)block, (uint32_t)offset);
}

static void mmio_write(uc_engine *uc, uint64_t offset, unsigned size, uint64_t value, void *block) {
    (void)uc, (void)size;
    bm_write(&model, (int)(intptr_t)block, (uint32_t)offset, (uint32_t)value, stderr);
}

static FILE *stop_fifo, *go_fifo;
static char end; /* the stop byte that ended the run, 0 while it runs */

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
    if (uc_open(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS, &uc) != UC_ERR_OK ||
        uc_ctl_set_cpu_model(uc, UC_CPU_ARM_CORTEX_M33) != UC_ERR_OK ||
        uc_mem_map(uc, FLASH, FLASH_SIZE, UC_PROT_ALL) != UC_ERR_OK ||
        uc_mem_map(uc, RAM, RAM_SIZE, UC_PROT_ALL) != UC_ERR_OK ||
        uc_mmio_map(uc, BENCH_FIFO, BM_BLOCK_SIZE, mmio_read, (void *)(intptr_t)BM_FIFO, mmio_write,
                    (void *)(intptr_t)BM_FIFO) != UC_ERR_OK ||
        uc_mmio_map(uc, BENCH_PORT, BM_BLOCK_SIZE, mmio_read, (void *)(intptr_t)BM_PORT, mmio_write,
                    (void *)(intptr_t)BM_PORT) != UC_ERR_OK)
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
    if (end != '0') {
        fprintf(stderr, "run: stopped (%s)\n", uc_strerror(err));
        return 1;
    }
    return 0;
}
