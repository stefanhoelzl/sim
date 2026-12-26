/*
 * The bench board as one QEMU 11.1.2 device over its C model, bench_board.h (specs/architecture/bench-competitors.md,
 * "The hosts").
 *
 * SPDX-License-Identifier: GPL-2.0-or-later
 *
 * tools/tool/qemu.py copies this file and the C model into the source's hw/misc/ and lists the .c files in its
 * meson.build. No board changes: a TYPE_DEVICE without a bus, as generic-loader, so `-device bench-peripherals` adds
 * it to any machine; its realize maps one region over the bench window, as Renode's one peripheral
 * (BenchPeripherals.cs). The region takes aligned 4-byte accesses only.
 *
 * An access's instant is the virtual clock in ns since the device's reset, the instructions executed at -icount
 * shift=0; under -icount an I/O access ends its translation block, so the clock is exact at each access. The bench
 * clock advances by the properties cycles per instructions, 1 and 1 by default; realize refuses a 0. Without -icount
 * the virtual clock is the host's, so every access to the window is a bus error, and an ELF of membench-registers or
 * sigbench faults at its first access.
 *
 * The board is a bus master and raises interrupts at its own instants. Its bus is the first CPU's Secure address space,
 * since the AN505's system memory lacks the aliases that the firmware runs from. Its ten lines are the interrupts 100
 * to 109, the IoTKit's EXP_IRQ inputs 68 to 77, which no device of the AN505 drives. A virtual-clock timer stands at
 * the board's next instant: under -icount the vCPU's budget ends there, and a sleeping core's clock jumps to it. On a
 * machine without the IoTKit the board has neither, and its window alone.
 *
 * An access the board refuses (at an empty slot, or at an instant before the previous access's) is a decode error: a
 * bus error for the core, a BusFault.
 */
#include "qemu/osdep.h"
#include "qemu/module.h"
#include "qemu/timer.h"
#include "qapi/error.h"
#include "exec/icount.h"
#include "hw/arm/armsse.h"
#include "hw/core/cpu.h"
#include "hw/core/irq.h"
#include "hw/core/qdev.h"
#include "hw/core/qdev-properties.h"
#include "system/address-spaces.h"
#include "system/memory.h"
#include "system/reset.h"

#include "bench_board.h"

#define TYPE_BENCH_PERIPHERALS "bench-peripherals"
OBJECT_DECLARE_SIMPLE_TYPE(BenchPeripheralsState, BENCH_PERIPHERALS)

struct BenchPeripheralsState {
    DeviceState parent_obj;
    MemoryRegion region;
    struct bench_board *board;
    int64_t origin; /* the virtual clock at the device's reset */
    uint64_t cycles, instructions; /* the properties: bench_board_rate's */
    qemu_irq line[BENCH_BOARD_LINES];
    uint32_t lines; /* their levels */
    QEMUTimer *timer;
    uint64_t next; /* the instant it stands at, UINT64_MAX: none */
};

/* The IoTKit's first external interrupt is 32. */
#define EXP_IRQ_FIRST 32

static uint64_t instant(BenchPeripheralsState *s)
{
    return (uint64_t)(qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL) - s->origin);
}

/* The board's lines and its next instant to the machine, after an access or the timer; either only where it changed. */
static void bench_update(BenchPeripheralsState *s)
{
    uint32_t lines = bench_board_lines(s->board), changed = lines ^ s->lines;
    uint64_t next = bench_board_next(s->board);
    s->lines = lines;
    for (int n = 0; changed; n++, changed >>= 1) {
        if (changed & 1) {
            qemu_set_irq(s->line[n], lines >> n & 1);
        }
    }
    if (next == s->next) {
        return;
    }
    s->next = next;
    if (next > (uint64_t)(INT64_MAX - s->origin)) {
        timer_del(s->timer);
    } else {
        timer_mod(s->timer, s->origin + (int64_t)next);
    }
}

static void bench_timer(void *opaque)
{
    BenchPeripheralsState *s = opaque;
    s->next = UINT64_MAX; /* it has expired */
    if (icount_enabled()) {
        bench_board_advance(s->board, instant(s));
        bench_update(s);
    }
}

static AddressSpace *bench_space(void)
{
    return first_cpu ? cpu_get_address_space(first_cpu, cpu_asidx_from_attrs(first_cpu, (MemTxAttrs){ .secure = 1 }))
                     : NULL;
}

static int bench_bus(void *host, uint32_t address, void *data, uint32_t size, int write)
{
    AddressSpace *as = bench_space();
    return !as || address_space_rw(as, address, MEMTXATTRS_UNSPECIFIED, data, size, write) != MEMTX_OK;
}

/* The bytes from ADDRESS on that lie in regions which take the access: whole, or by halves up to the first refused. */
static uint32_t bench_reach(void *host, uint32_t address, uint32_t size, int write)
{
    AddressSpace *as = bench_space();
    uint32_t good = 0;
    if (!as) {
        return 0;
    }
    if (address_space_access_valid(as, address, size, write, MEMTXATTRS_UNSPECIFIED)) {
        return size;
    }
    for (uint32_t step = pow2floor(size); step; step /= 2) {
        if (step <= size - good &&
            address_space_access_valid(as, address + good, step, write, MEMTXATTRS_UNSPECIFIED)) {
            good += step;
        }
    }
    return good;
}

static MemTxResult bench_read(void *opaque, hwaddr offset, uint64_t *data, unsigned size, MemTxAttrs attrs)
{
    BenchPeripheralsState *s = BENCH_PERIPHERALS(opaque);
    uint32_t value;
    if (!icount_enabled() || bench_board_read(s->board, (uint32_t)offset, instant(s), &value)) {
        return MEMTX_DECODE_ERROR;
    }
    bench_update(s);
    *data = value;
    return MEMTX_OK;
}

static MemTxResult bench_write(void *opaque, hwaddr offset, uint64_t data, unsigned size, MemTxAttrs attrs)
{
    BenchPeripheralsState *s = BENCH_PERIPHERALS(opaque);
    if (!icount_enabled() || bench_board_write(s->board, (uint32_t)offset, instant(s), (uint32_t)data)) {
        return MEMTX_DECODE_ERROR;
    }
    bench_update(s);
    return MEMTX_OK;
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

/* The board back at reset, its time from now, at its rate. */
static void bench_peripherals_reset(void *opaque)
{
    BenchPeripheralsState *s = opaque;
    bench_board_reset(s->board);
    s->origin = qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL);
    bench_update(s);
}

static void bench_peripherals_realize(DeviceState *dev, Error **errp)
{
    BenchPeripheralsState *s = BENCH_PERIPHERALS(dev);
    s->board = bench_board_create();
    if (!s->board) {
        error_setg(errp, "bench-peripherals: no memory for the board");
        return;
    }
    if (bench_board_rate(s->board, s->cycles, s->instructions)) {
        error_setg(errp, "bench-peripherals: cycles and instructions must not be 0");
        return;
    }
    s->origin = qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL);
    s->next = UINT64_MAX;
    s->timer = timer_new_ns(QEMU_CLOCK_VIRTUAL, bench_timer, s);
    Object *iotkit = object_resolve_path_type("", TYPE_IOTKIT, NULL);
    if (iotkit) {
        for (int n = 0; n < BENCH_BOARD_LINES; n++) {
            s->line[n] = qdev_get_gpio_in_named(DEVICE(iotkit), "EXP_IRQ", BENCH_BOARD_IRQ - EXP_IRQ_FIRST + n);
        }
        bench_board_connect(s->board, bench_bus, bench_reach, s);
    }
    qemu_register_reset(bench_peripherals_reset, s);
    memory_region_init_io(&s->region, OBJECT(s), &bench_ops, s, "bench-peripherals", BENCH_BOARD_SIZE);
    memory_region_add_subregion(get_system_memory(), BENCH_BOARD_BASE, &s->region);
}

static const Property bench_peripherals_properties[] = {
    DEFINE_PROP_UINT64("cycles", BenchPeripheralsState, cycles, 1),
    DEFINE_PROP_UINT64("instructions", BenchPeripheralsState, instructions, 1),
};

static void bench_peripherals_class_init(ObjectClass *klass, const void *data)
{
    DeviceClass *dc = DEVICE_CLASS(klass);
    dc->realize = bench_peripherals_realize;
    device_class_set_props(dc, bench_peripherals_properties);
    dc->desc = "the bench peripherals";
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
