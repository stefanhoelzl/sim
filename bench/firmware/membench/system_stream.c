/* S2 `stream` (membench-system): the patterns `byte-ring`, `item-handle`, and `atomic-update`.
 *
 * The table's items and their code:
 * - per item a byte through a `volatile` handle into a 1 KB ring: `rx_item` is the receive interrupt's work, a call
 *   per byte; it reads and writes back the handle's source index (16 bits), remaining count (16 bits), state and
 *   error (8 bits), and ring pointer (32 bits), all fields of one `volatile struct uart_handle` at fixed offsets, then
 *   stores the byte at the ring's head and advances the head (2-6 index accesses, one byte store);
 * - the item source is a RAM array, not a register: `rx_source`, read through the handle's index;
 * - bulk gets with the two-part copy: `ring_get` copies n bytes from the tail, in two pieces where they wrap; the
 *   ring's indices are free-running and wrapped by a mask, and every call starts them 40 bytes before the wrap;
 * - a 4-byte length at any offset: `frame_put` and `frame_get` (FreeRTOS's message buffer) write and read each
 *   message's length as one unaligned word (`mb_st32u`, `mb_ld32u`) at whatever offset the head has, or by bytes
 *   where the four bytes wrap;
 * - words packed into a word ring and formatted from flash a byte at a time: `log_put` reserves words in a 256-word
 *   ring by an exclusive fetch-add (`atomic-update`) and stores the format index and the arguments; `log_format`
 *   later reads each entry, walks its format string in flash one byte at a time, and writes the text into a line;
 * - `atomic-update`: the frame ring's head and the log ring's reservation are advanced by exclusive load and store
 *   pairs (`__atomic_fetch_add`), retried on failure.
 * Verify runs the same sequence with checks: every byte taken from the ring equals its source, every frame its
 * payload, and every formatted line parses back to its arguments. */
#include "membench.h"
#include "membench_common.h"

#define RING_SIZE 1024u
#define RING_MASK (RING_SIZE - 1u)
#define RING_START (RING_SIZE - 40u) /* the indices start just before the wrap */
#define LOG_WORDS 256u
#define LOG_MASK (LOG_WORDS - 1u)
#define RX_BYTES 240u
#define RX_BURST 48u
#define FRAMES 16u
#define LOG_ENTRIES 16u
#define LINE_SIZE 96u

#define STATE_READY 0x20u
#define STATE_BUSY_RX 0x22u

struct ring {
    uint8_t *buf;
    uint32_t head; /* free-running */
    uint32_t tail;
};

/* The UART handle: the fields a HAL interrupt handler reads and writes per byte. */
struct uart_handle {
    const uint8_t *source; /* the item source, a RAM array */
    uint16_t source_index;
    uint16_t remaining;
    uint8_t state;
    uint8_t error;
    uint16_t pad;
    struct ring *ring;
    uint32_t items;
};

static uint8_t ring_buf[RING_SIZE] __attribute__((aligned(4)));
static uint8_t frame_buf[RING_SIZE] __attribute__((aligned(4)));
static uint32_t log_ring[LOG_WORDS];
static uint8_t rx_source[RX_BYTES] __attribute__((aligned(4)));
static uint8_t take_buf[64] __attribute__((aligned(4)));
static char line[LINE_SIZE];
static struct ring rx_ring, frame_ring;
static uint32_t log_head, log_tail;
static volatile struct uart_handle uart;
static uint32_t last_result;

/* The format strings, in flash, read one byte at a time. */
static const char *const formats[] = {
    "sensor %u: temperature %u.%u C, humidity %u %%, status 0x%x\n",
    "net: link up, speed %u Mbit/s, duplex %u, address %x:%x\n",
    "task %u (%c) stack high water mark %u words of %u\n",
    "flash: erase sector %u took %u ms, wear count %u, crc 0x%x\n",
    "usb: endpoint %u %c, packet size %u, transfers %u, errors %u\n",
    "power: battery %u mV, current %u mA, state of charge %u %%\n",
    "radio: channel %u, rssi -%u dBm, lqi %u, retries %u, frame 0x%x\n",
    "imu: accel %u %u %u mg, gyro %u %u %u mdps, sample %u\n",
    "scheduler: %u tasks ready, %u blocked, %u suspended, tick %u\n",
    "fs: open file %u, offset %u, length %u, block %u, attributes 0x%x\n",
    "can: id 0x%x, dlc %u, data %x %x, bus errors %u, state %c\n",
    "adc: channel %u = %u, average %u, minimum %u, maximum %u\n",
};
#define FORMATS (sizeof formats / sizeof formats[0])

static const uint8_t format_args[FORMATS] = {5, 4, 4, 4, 5, 3, 5, 7, 4, 5, 6, 5};

/* The receive interrupt's work for one byte. */
static MB_NOINLINE void rx_item(volatile struct uart_handle *u) {
    uint32_t i = u->source_index;
    uint8_t b = u->source[i];
    u->source_index = (uint16_t)(i + 1u);
    struct ring *r = u->ring;
    uint32_t head = r->head;
    if (head - r->tail >= RING_SIZE) {
        u->error |= 1u; /* overrun */
        return;
    }
    r->buf[head & RING_MASK] = b;
    r->head = head + 1u;
    u->items++;
    uint16_t left = (uint16_t)(u->remaining - 1u);
    u->remaining = left;
    if (left == 0u) u->state = STATE_READY;
}

static inline void copy_bytes(uint8_t *dst, const uint8_t *src, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) dst[i] = src[i];
}

/* Takes up to n bytes from the tail: one copy, or two where they wrap. */
static MB_NOINLINE uint32_t ring_get(struct ring *r, uint8_t *dst, uint32_t n) {
    uint32_t tail = r->tail, avail = r->head - tail;
    if (n > avail) n = avail;
    uint32_t off = tail & RING_MASK, first = RING_SIZE - off;
    if (first > n) first = n;
    copy_bytes(dst, r->buf + off, first);
    copy_bytes(dst + first, r->buf, n - first);
    r->tail = tail + n;
    return n;
}

/* Copies n bytes in at the index: one copy, or two where they wrap. */
static inline void ring_write(struct ring *r, uint32_t index, const uint8_t *src, uint32_t n) {
    uint32_t off = index & RING_MASK, first = RING_SIZE - off;
    if (first > n) first = n;
    copy_bytes(r->buf + off, src, first);
    copy_bytes(r->buf, src + first, n - first);
}

static inline void ring_read(const struct ring *r, uint32_t index, uint8_t *dst, uint32_t n) {
    uint32_t off = index & RING_MASK, first = RING_SIZE - off;
    if (first > n) first = n;
    copy_bytes(dst, r->buf + off, first);
    copy_bytes(dst + first, r->buf, n - first);
}

/* A message: its 4-byte length at the head's offset, unaligned, then its bytes. */
static MB_NOINLINE int frame_put(struct ring *r, const uint8_t *msg, uint32_t n) {
    uint32_t head = r->head;
    if (RING_SIZE - (head - r->tail) < n + 4u) return 0;
    uint32_t off = head & RING_MASK;
    if (off <= RING_SIZE - 4u) {
        mb_st32u(r->buf + off, n);
    } else {
        uint8_t len[4] = {(uint8_t)n, (uint8_t)(n >> 8), (uint8_t)(n >> 16), (uint8_t)(n >> 24)};
        ring_write(r, head, len, 4u);
    }
    ring_write(r, head + 4u, msg, n);
    __atomic_fetch_add(&r->head, n + 4u, __ATOMIC_RELAXED);
    return 1;
}

static MB_NOINLINE uint32_t frame_get(struct ring *r, uint8_t *dst) {
    uint32_t tail = r->tail;
    if (r->head == tail) return 0u;
    uint32_t off = tail & RING_MASK, n;
    if (off <= RING_SIZE - 4u) {
        n = mb_ld32u(r->buf + off);
    } else {
        uint8_t len[4];
        ring_read(r, tail, len, 4u);
        n = (uint32_t)len[0] | ((uint32_t)len[1] << 8) | ((uint32_t)len[2] << 16) | ((uint32_t)len[3] << 24);
    }
    ring_read(r, tail + 4u, dst, n);
    r->tail = tail + 4u + n;
    return n;
}

/* Packs an entry into the word ring: a header word (format, argument count, sequence), then the arguments. */
static MB_NOINLINE void log_put(uint32_t fmt, const uint32_t *args, uint32_t nargs, uint32_t seq) {
    uint32_t at = __atomic_fetch_add(&log_head, nargs + 1u, __ATOMIC_RELAXED);
    log_ring[at & LOG_MASK] = fmt | (nargs << 8) | (seq << 16);
    for (uint32_t i = 0; i < nargs; i++) log_ring[(at + 1u + i) & LOG_MASK] = args[i];
}

static uint32_t emit_number(char *out, uint32_t n, uint32_t v, uint32_t base) {
    char tmp[12];
    uint32_t k = 0;
    do {
        uint32_t d = v % base;
        tmp[k++] = (char)(d < 10u ? '0' + d : 'a' + d - 10u);
        v /= base;
    } while (v);
    while (k && n < LINE_SIZE) out[n++] = tmp[--k];
    return n;
}

/* Formats the next entry of the word ring into `line`, reading its format string a byte at a time; returns the
 * line's length, or 0 when the ring is empty. */
static MB_NOINLINE uint32_t log_format(uint32_t *fmt_out, uint32_t *args_out) {
    uint32_t tail = log_tail;
    if (tail == log_head) return 0u;
    uint32_t hdr = log_ring[tail & LOG_MASK];
    uint32_t fmt = hdr & 0xFFu, nargs = (hdr >> 8) & 0xFFu, a = 0;
    const char *f = formats[fmt];
    uint32_t n = 0;
    for (char c = *f; c != 0 && n < LINE_SIZE; c = *++f) {
        if (c != '%') {
            line[n++] = c;
            continue;
        }
        c = *++f;
        if (c == '%') {
            line[n++] = '%';
            continue;
        }
        uint32_t v = a < nargs ? log_ring[(tail + 1u + a) & LOG_MASK] : 0u;
        args_out[a] = v;
        a++;
        if (c == 'u') n = emit_number(line, n, v, 10u);
        else if (c == 'x') n = emit_number(line, n, v, 16u);
        else if (c == 'c') line[n++] = (char)v;
    }
    log_tail = tail + 1u + nargs;
    *fmt_out = fmt;
    return n;
}

/* Checks a formatted line against its format and arguments by parsing it back. */
static int line_matches(uint32_t len, uint32_t fmt, const uint32_t *args) {
    const char *f = formats[fmt];
    uint32_t n = 0, a = 0;
    for (; *f; f++) {
        if (*f != '%') {
            if (n >= len || line[n++] != *f) return 0;
            continue;
        }
        f++;
        if (*f == '%') {
            if (n >= len || line[n++] != '%') return 0;
            continue;
        }
        uint32_t v = 0, digits = 0;
        if (*f == 'c') {
            if (n >= len) return 0;
            v = (uint8_t)line[n++];
            digits = 1;
        } else {
            uint32_t base = *f == 'x' ? 16u : 10u;
            for (; n < len; n++, digits++) {
                char c = line[n];
                uint32_t d;
                if (c >= '0' && c <= '9') d = (uint32_t)(c - '0');
                else if (base == 16u && c >= 'a' && c <= 'f') d = (uint32_t)(c - 'a' + 10);
                else break;
                v = v * base + d;
            }
        }
        if (!digits || v != args[a++]) return 0;
    }
    return n == len;
}

static uint32_t stream_run(int check, int *ok) {
    uint32_t h = MB_SEED, seed = 0x5EEDu;
    rx_ring.buf = ring_buf;
    rx_ring.head = rx_ring.tail = RING_START;
    frame_ring.buf = frame_buf;
    frame_ring.head = frame_ring.tail = RING_START + 1u; /* an odd start: the lengths fall at every offset */
    log_head = log_tail = LOG_WORDS - 6u;
    uart.source = rx_source;
    uart.source_index = 0u;
    uart.remaining = RX_BYTES;
    uart.state = STATE_BUSY_RX;
    uart.error = 0u;
    uart.ring = &rx_ring;
    uart.items = 0u;

    /* the receive path: bursts of bytes through the handle, then bulk gets of uneven sizes */
    uint32_t taken = 0;
    for (uint32_t burst = 0; burst < RX_BYTES / RX_BURST; burst++) {
        for (uint32_t i = 0; i < RX_BURST; i++) rx_item(&uart);
        uint32_t want = 13u + (burst * 7u) % 40u;
        while (rx_ring.head != rx_ring.tail) {
            uint32_t got = ring_get(&rx_ring, take_buf, want);
            for (uint32_t i = 0; i < got; i++) {
                h = mb_mix(h, take_buf[i]);
                if (check && take_buf[i] != rx_source[taken + i]) *ok = 0;
            }
            taken += got;
            h = mb_mix(h, got);
        }
    }
    h = mb_mix(h, uart.state | ((uint32_t)uart.error << 8) | ((uint32_t)uart.remaining << 16));
    h = mb_mix(h, uart.items);

    /* the message buffer: framed messages of 1 to 60 bytes, two in, one out, then drained */
    uint32_t put = 0, get = 0;
    uint16_t sent_from[FRAMES], sent_len[FRAMES];
    for (uint32_t m = 0; m < FRAMES; m++) {
        uint32_t len = 1u + (mb_rand(&seed) % 60u);
        uint32_t from = mb_rand(&seed) % (RX_BYTES - 64u);
        h = mb_mix(h, (uint32_t)frame_put(&frame_ring, rx_source + from, len));
        sent_from[put] = (uint16_t)from;
        sent_len[put] = (uint16_t)len;
        put++;
        /* one out after every second message; after the last, the rest */
        while (((m & 1u) || m == FRAMES - 1u) && frame_ring.head != frame_ring.tail) {
            uint32_t n = frame_get(&frame_ring, take_buf);
            h = mb_mix(h, n);
            h = mb_sum_bytes(h, take_buf, n);
            if (check) {
                if (n != sent_len[get]) *ok = 0;
                for (uint32_t i = 0; i < n && i < 64u; i++)
                    if (take_buf[i] != rx_source[sent_from[get] + i]) *ok = 0;
            }
            get++;
            if (m != FRAMES - 1u) break;
        }
    }
    if (check && put != get) *ok = 0;

    /* the deferred log: entries packed as words, formatted later */
    for (uint32_t e = 0; e < LOG_ENTRIES; e++) {
        uint32_t args[8];
        uint32_t fmt = (e * 5u) % FORMATS, nargs = format_args[fmt];
        for (uint32_t i = 0; i < nargs; i++) args[i] = (mb_rand(&seed) >> (i * 3u)) & 0xFFFFFu;
        if (fmt == 2u) args[1] = 'A' + e % 26u;
        if (fmt == 4u) args[1] = (e & 1u) ? 'I' : 'O';
        if (fmt == 10u) args[5] = 'E' + e % 3u;
        log_put(fmt, args, nargs, e);
        if ((e & 3u) == 3u) {
            uint32_t f, back[8], n;
            while ((n = log_format(&f, back)) != 0u) {
                for (uint32_t i = 0; i < n; i++) h = mb_mix(h, (uint8_t)line[i] + (i << 8));
                if (check && !line_matches(n, f, back)) *ok = 0;
            }
        }
    }
    return h;
}

void system_stream_init(void) {
    uint32_t s = 0x2u;
    for (uint32_t i = 0; i < RX_BYTES; i++) rx_source[i] = (uint8_t)mb_rand(&s);
}

uint32_t system_stream_call(void) {
    int ok = 1;
    last_result = stream_run(0, &ok);
    return last_result;
}

int system_stream_verify(void) {
    int ok = 1;
    uint32_t h = stream_run(1, &ok);
    return ok && h == last_result;
}
