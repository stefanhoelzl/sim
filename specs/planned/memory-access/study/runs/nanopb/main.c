/* Run 2's nanopb program (../README.md): a device's telemetry message (telemetry.proto) encoded into a buffer and
 * decoded back, as a device that reports and receives configuration does. Each iteration fills the message from its
 * counter (8 readings, 16 samples, a name, 32 bytes), encodes it with pb_encode into a buffer stream, decodes it with
 * pb_decode into a second message, and compares six fields. The window (BKPT #1 to #2) holds ITERATIONS after
 * WARMUP. */
#include <stdint.h>
#include <string.h>

#include "bench.h"
#include "pb_decode.h"
#include "pb_encode.h"
#include "study.h"
#include "telemetry.pb.h"

#define WARMUP 10u
#define ITERATIONS 500u

/* static, so every field the iterations do not write stays zero */
static Telemetry sent, received;
static uint8_t wire[512];

static void fill(Telemetry *m, uint32_t i) {
    m->device_id = 0x1234u + (i & 7u);
    m->seq = 0x100000000ull + i;
    memcpy(m->name, "sensor-node-07", 15);
    m->readings_count = 8;
    for (uint32_t r = 0; r < 8u; r++) {
        m->readings[r].sensor_id = r + 1u;
        m->readings[r].value = (int32_t)((i * 37u + r * 1000u) & 0xFFFFu) - 30000;
        m->readings[r].timestamp = 1700000000u + i * 8u + r;
    }
    m->samples_count = 16;
    for (uint32_t s = 0; s < 16u; s++) m->samples[s] = (int32_t)(s * 300u + i) - 2000;
    m->blob.size = 32;
    for (uint32_t b = 0; b < 32u; b++) m->blob.bytes[b] = (uint8_t)(i + b * 7u);
    m->battery = 3.7f;
    m->alarm = (i & 15u) == 0u;
}

int main(void) {
    uint32_t bytes = 0, bad = 0;
    for (uint32_t i = 0; i < WARMUP + ITERATIONS; i++) {
        if (i == WARMUP) study_start();
        fill(&sent, i);
        pb_ostream_t out = pb_ostream_from_buffer(wire, sizeof wire);
        if (!pb_encode(&out, Telemetry_fields, &sent)) bad++;
        pb_istream_t in = pb_istream_from_buffer(wire, out.bytes_written);
        if (!pb_decode(&in, Telemetry_fields, &received)) bad++;
        bad += received.seq != sent.seq || received.readings[7].value != sent.readings[7].value ||
               received.samples[15] != sent.samples[15] || received.blob.bytes[31] != sent.blob.bytes[31] ||
               received.name[13] != sent.name[13] || received.alarm != sent.alarm;
        bytes += (uint32_t)out.bytes_written;
    }
    study_stop();
    bench_printf("nanopb bytes %u bad %u\n", (unsigned)bytes, (unsigned)bad);
    return bad == 0 ? 0 : 1;
}
