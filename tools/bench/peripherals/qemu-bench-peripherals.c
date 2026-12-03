/*
 * The bench peripherals of membench-registers as a QEMU 11.1.2 device over the C model bench_peripherals.c
 * (specs/planned/memory-access/bench-peripherals-competitors.md).
 *
 * SPDX-License-Identifier: GPL-2.0-or-later
 *
 * `./x tools` (x's build_qemu) copies this file and the C model into the source's hw/misc/ and lists both in its
 * meson.build. No board changes: a TYPE_DEVICE without a bus, as generic-loader, so `-device bench-peripherals` adds
 * it to any machine; its realize maps one region of BP_SIZE bytes at BP_BASE into the system memory. The region takes
 * aligned 4-byte accesses only, and an offset outside the five blocks is a decode error: either is a bus error for
 * the core, a BusFault.
 */
#include "qemu/osdep.h"
#include "qemu/module.h"
#include "qapi/error.h"
#include "hw/core/qdev.h"
#include "system/address-spaces.h"
#include "system/memory.h"

#include "bench_peripherals.h"

#define TYPE_BENCH_PERIPHERALS "bench-peripherals"
OBJECT_DECLARE_SIMPLE_TYPE(BenchPeripheralsState, BENCH_PERIPHERALS)

struct BenchPeripheralsState {
    DeviceState parent_obj;
    MemoryRegion region;
    struct bp *model;
};

static MemTxResult bench_read(void *opaque, hwaddr offset, uint64_t *data, unsigned size, MemTxAttrs attrs)
{
    uint32_t value;
    if (bp_read(BENCH_PERIPHERALS(opaque)->model, (uint32_t)offset, &value)) {
        return MEMTX_DECODE_ERROR;
    }
    *data = value;
    return MEMTX_OK;
}

static MemTxResult bench_write(void *opaque, hwaddr offset, uint64_t data, unsigned size, MemTxAttrs attrs)
{
    return bp_write(BENCH_PERIPHERALS(opaque)->model, (uint32_t)offset, (uint32_t)data) ? MEMTX_DECODE_ERROR
                                                                                         : MEMTX_OK;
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

static void bench_peripherals_realize(DeviceState *dev, Error **errp)
{
    BenchPeripheralsState *s = BENCH_PERIPHERALS(dev);
    s->model = bp_create();
    if (!s->model) {
        error_setg(errp, "bench-peripherals: no memory for the model");
        return;
    }
    memory_region_init_io(&s->region, OBJECT(s), &bench_ops, s, "bench-peripherals", BP_SIZE);
    memory_region_add_subregion(get_system_memory(), BP_BASE, &s->region);
}

static void bench_peripherals_class_init(ObjectClass *klass, const void *data)
{
    DeviceClass *dc = DEVICE_CLASS(klass);
    dc->realize = bench_peripherals_realize;
    dc->desc = "the bench peripherals of membench-registers";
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
