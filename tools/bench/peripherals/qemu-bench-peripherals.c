/*
 * The bench peripherals of membench-registers and sigbench's bench blocks as one QEMU 11.1.2 device over the C models
 * bench_peripherals.c and sig_peripherals.c (specs/planned/memory-access/bench-peripherals-competitors.md,
 * specs/planned/connections/sigbench-competitors.md).
 *
 * SPDX-License-Identifier: GPL-2.0-or-later
 *
 * tools/tool/qemu.py copies this file and both C models into the source's hw/misc/ and lists the .c files in its
 * meson.build. No board changes: a TYPE_DEVICE without a bus, as generic-loader, so `-device bench-peripherals` adds
 * it to any machine; its realize maps one region at BP_BASE over both windows, as Renode's one peripheral
 * (BenchPeripherals.cs): membench's, BP_SIZE bytes, below SIG_OFFSET, and sigbench's, SP_SIZE bytes at SP_BASE, from
 * it. The region takes aligned 4-byte accesses only.
 *
 * sigbench's instant is the virtual clock in ns since the device's reset, the instructions executed at -icount shift=0;
 * under -icount an I/O access ends its translation block, so the clock is exact at each access. The model's bench clock
 * advances by the properties sig-cycles per sig-instructions, 1 and 1 by default; realize refuses a 0. Without
 * -icount the virtual clock is the host's, so every access to sigbench's window is a bus error, and a sigbench ELF
 * faults at its first access; membench's window is unaffected.
 *
 * An offset either model refuses (outside its blocks, or for sigbench an instant before the previous access's), and the
 * gap between the windows, is a decode error: a bus error for the core, a BusFault.
 */
#include "qemu/osdep.h"
#include "qemu/module.h"
#include "qemu/timer.h"
#include "qapi/error.h"
#include "exec/icount.h"
#include "hw/core/qdev.h"
#include "hw/core/qdev-properties.h"
#include "system/address-spaces.h"
#include "system/memory.h"
#include "system/reset.h"

#include "bench_peripherals.h"
#include "sig_peripherals.h"

#define SIG_OFFSET (SP_BASE - BP_BASE)

#define TYPE_BENCH_PERIPHERALS "bench-peripherals"
OBJECT_DECLARE_SIMPLE_TYPE(BenchPeripheralsState, BENCH_PERIPHERALS)

struct BenchPeripheralsState {
    DeviceState parent_obj;
    MemoryRegion region;
    struct bp *model;
    struct sp *sig_model;
    int64_t origin; /* the virtual clock at the device's reset */
    uint64_t sig_cycles, sig_instructions; /* the properties: sp_rate's */
};

static uint64_t sig_instant(BenchPeripheralsState *s)
{
    return (uint64_t)(qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL) - s->origin);
}

static MemTxResult bench_read(void *opaque, hwaddr offset, uint64_t *data, unsigned size, MemTxAttrs attrs)
{
    BenchPeripheralsState *s = BENCH_PERIPHERALS(opaque);
    uint32_t value;
    if (offset >= SIG_OFFSET) {
        if (!icount_enabled() || sp_read(s->sig_model, (uint32_t)(offset - SIG_OFFSET), sig_instant(s), &value)) {
            return MEMTX_DECODE_ERROR;
        }
    } else if (bp_read(s->model, (uint32_t)offset, &value)) {
        return MEMTX_DECODE_ERROR;
    }
    *data = value;
    return MEMTX_OK;
}

static MemTxResult bench_write(void *opaque, hwaddr offset, uint64_t data, unsigned size, MemTxAttrs attrs)
{
    BenchPeripheralsState *s = BENCH_PERIPHERALS(opaque);
    if (offset >= SIG_OFFSET) {
        return !icount_enabled() ||
                       sp_write(s->sig_model, (uint32_t)(offset - SIG_OFFSET), sig_instant(s), (uint32_t)data)
                   ? MEMTX_DECODE_ERROR
                   : MEMTX_OK;
    }
    return bp_write(s->model, (uint32_t)offset, (uint32_t)data) ? MEMTX_DECODE_ERROR : MEMTX_OK;
}

static const MemoryRegionOps bench_ops = {
    .read_with_attrs = bench_read,
    .write_with_attrs = bench_write,
    .endianness = DEVICE_LITTLE_ENDIAN,
    .valid.min_access_size = 4,
    .valid.max_access_size = 4,
    .impl.min_access_size = 4,
    .impl.max_access_size = 4,
};

/* sigbench's model back at reset, its time from now, at its rate. */
static void bench_peripherals_reset(void *opaque)
{
    BenchPeripheralsState *s = opaque;
    sp_reset(s->sig_model);
    s->origin = qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL);
}

static void bench_peripherals_realize(DeviceState *dev, Error **errp)
{
    BenchPeripheralsState *s = BENCH_PERIPHERALS(dev);
    s->model = bp_create();
    s->sig_model = sp_create();
    if (!s->model || !s->sig_model) {
        error_setg(errp, "bench-peripherals: no memory for the models");
        return;
    }
    if (sp_rate(s->sig_model, s->sig_cycles, s->sig_instructions)) {
        error_setg(errp, "bench-peripherals: sig-cycles and sig-instructions must not be 0");
        return;
    }
    s->origin = qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL);
    qemu_register_reset(bench_peripherals_reset, s);
    memory_region_init_io(&s->region, OBJECT(s), &bench_ops, s, "bench-peripherals", SIG_OFFSET + SP_SIZE);
    memory_region_add_subregion(get_system_memory(), BP_BASE, &s->region);
}

static const Property bench_peripherals_properties[] = {
    DEFINE_PROP_UINT64("sig-cycles", BenchPeripheralsState, sig_cycles, 1),
    DEFINE_PROP_UINT64("sig-instructions", BenchPeripheralsState, sig_instructions, 1),
};

static void bench_peripherals_class_init(ObjectClass *klass, const void *data)
{
    DeviceClass *dc = DEVICE_CLASS(klass);
    dc->realize = bench_peripherals_realize;
    device_class_set_props(dc, bench_peripherals_properties);
    dc->desc = "the bench peripherals of membench-registers and sigbench";
    set_bit(DEVICE_CATEGORY_MISC, dc->categories);
}

static const TypeInfo bench_peripherals_info = {
    .name = TYPE_BENCH_PERIPHERALS,
    .parent = TYPE_DEVICE,
    .instance_size = sizeof(BenchPeripheralsState),
    .class_init = bench_peripherals_class_init,
};

static void bench_peripherals_register_types(void)
{
    type_register_static(&bench_peripherals_info);
}

type_init(bench_peripherals_register_types)
