/* Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never built by ./x: the bench FIFO and
 * one bench port as a QEMU 11.1.2 device, GPL-2.0-or-later as QEMU. Copied with bench_model.h into the source's
 * hw/misc/ and listed in hw/misc/meson.build (build.sh does both). No board changes: it is a TYPE_DEVICE
 * without a bus, as generic-loader, so `-device bench-spike,fifo=A,port=B` adds it to any machine; its realize maps
 * the two regions into the system memory at those addresses. lockless=on maps them without the BQL
 * (memory_region_enable_lockless_io): the model is touched only by the one vCPU of mps2-an505. */
#include "qemu/osdep.h"
#include "qemu/module.h"
#include "qapi/error.h"
#include "hw/core/qdev.h"
#include "hw/core/qdev-properties.h"
#include "system/address-spaces.h"
#include "system/memory.h"

#include "bench_model.h"

#define TYPE_BENCH_SPIKE "bench-spike"
OBJECT_DECLARE_SIMPLE_TYPE(BenchSpikeState, BENCH_SPIKE)

struct BenchSpikeState {
    DeviceState parent_obj;
    MemoryRegion region[BM_BLOCKS];
    uint64_t base[BM_BLOCKS];
    bool lockless;
    struct bench_model model;
};

static uint64_t fifo_read(void *opaque, hwaddr offset, unsigned size) {
    return bm_read(&BENCH_SPIKE(opaque)->model, BM_FIFO, offset);
}

static void fifo_write(void *opaque, hwaddr offset, uint64_t value, unsigned size) {
    bm_write(&BENCH_SPIKE(opaque)->model, BM_FIFO, offset, value, stderr);
}

static uint64_t port_read(void *opaque, hwaddr offset, unsigned size) {
    return bm_read(&BENCH_SPIKE(opaque)->model, BM_PORT, offset);
}

static void port_write(void *opaque, hwaddr offset, uint64_t value, unsigned size) {
    bm_write(&BENCH_SPIKE(opaque)->model, BM_PORT, offset, value, stderr);
}

static const MemoryRegionOps ops[BM_BLOCKS] = {
    [BM_FIFO] = {.read = fifo_read, .write = fifo_write, .endianness = DEVICE_LITTLE_ENDIAN,
                 .impl.min_access_size = 4, .impl.max_access_size = 4},
    [BM_PORT] = {.read = port_read, .write = port_write, .endianness = DEVICE_LITTLE_ENDIAN,
                 .impl.min_access_size = 4, .impl.max_access_size = 4},
};

static void bench_spike_realize(DeviceState *dev, Error **errp) {
    static const char *const names[BM_BLOCKS] = {"bench-fifo", "bench-port"};
    BenchSpikeState *s = BENCH_SPIKE(dev);
    for (int b = 0; b < BM_BLOCKS; b++) {
        if (!s->base[b]) {
            error_setg(errp, "bench-spike: properties fifo and port are required");
            return;
        }
        memory_region_init_io(&s->region[b], OBJECT(s), &ops[b], s, names[b], BM_BLOCK_SIZE);
        if (s->lockless) {
            memory_region_enable_lockless_io(&s->region[b]);
        }
        memory_region_add_subregion(get_system_memory(), s->base[b], &s->region[b]);
    }
}

static const Property bench_spike_props[] = {
    DEFINE_PROP_UINT64("fifo", BenchSpikeState, base[BM_FIFO], 0),
    DEFINE_PROP_UINT64("port", BenchSpikeState, base[BM_PORT], 0),
    DEFINE_PROP_BOOL("lockless", BenchSpikeState, lockless, false),
};

static void bench_spike_class_init(ObjectClass *klass, const void *data) {
    DeviceClass *dc = DEVICE_CLASS(klass);
    dc->realize = bench_spike_realize;
    device_class_set_props(dc, bench_spike_props);
    dc->desc = "bench FIFO and port (spike)";
    set_bit(DEVICE_CATEGORY_MISC, dc->categories);
}

static const TypeInfo bench_spike_info = {
    .name = TYPE_BENCH_SPIKE,
    .parent = TYPE_DEVICE,
    .instance_size = sizeof(BenchSpikeState),
    .class_init = bench_spike_class_init,
};

static void bench_spike_register_types(void) { type_register_static(&bench_spike_info); }

type_init(bench_spike_register_types)
