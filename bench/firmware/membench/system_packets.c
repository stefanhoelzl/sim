/* S5 `packets` (membench-system): the patterns `packet-chain`, `wire-fields`, `unaligned-words`, `length-records`,
 * `descriptor-decode`, `byte-compare`, and `checksum`.
 *
 * The table's items and their code:
 * - packets of 1-11 buffers: `struct pbuf` descriptors (next, data pointer, 16-bit lengths, reference count) over
 *   40 buffers of 128 B; the three packets per call carry 64, 400, and 900 B of payload, in 1, 5, and 11 buffers
 *   whose lengths vary (a driver's pieces), so pieces start at odd offsets; `chain_copy_in` and `chain_copy_out` walk
 *   the chain and copy each contiguous piece, by words where both ends are aligned and by bytes where not;
 * - headers pushed and pulled: `pbuf_push` and `pbuf_pull` move the first buffer's data pointer by the 42 bytes of
 *   the Ethernet, IP, and UDP headers (2-4 descriptor accesses each);
 * - fields at 2 mod 4 swapped in place: the IP header follows the 14-byte Ethernet header, so the addresses lie at
 *   2 mod 4; `echo` swaps them with unaligned word loads and stores (`mb_ld32u`, `mb_st32u`, `unaligned-words`), and
 *   swaps the MAC addresses and the UDP ports;
 * - a 16-bit checksum from any start: `sum_piece` sums 16-bit words, one byte first where a piece starts at an odd
 *   address, one byte last where its length is odd; `sum_chain` folds the pieces and swaps after odd ones;
 * - byte-assembled fields: `get_be16`, `get_be32`, `put_be16`, `get_le16`, `get_le32`, one byte access per byte with
 *   shifts (`MB_KEEP` stops GCC from merging them into word accesses); OpenThread's way of reading a header field,
 *   a copy out of the chain into a local, walking from the head each time, is `chain_read`;
 * - varints and length records: a message is encoded as tags and values of 7 bits per byte with a continuation bit,
 *   strings and sub-messages behind a length; a USB configuration descriptor set in flash is stepped through by each
 *   record's length byte (`walk_descriptors`);
 * - a table-driven decode from flash: `msg_fields` and `sub_fields` are packed 32-bit words (tag, type, offset,
 *   width, count) in flash; `decode` reads every input byte through a function pointer that advances a stream struct
 *   (nanopb), finds each tag's word in the table, and stores the value at the offset and width the word gives;
 *   `encode` encodes each sub-message twice, once to size it and once to write it;
 * - a topic compare: `topic_matches` loads a received topic and a subscription filter in lockstep, ascending, to
 *   the first difference, with the `+` and `#` wildcards (coreMQTT);
 * - packed samples unpacked: a 644-byte FIFO of 32 samples of 20 bytes (a 4-byte count, then per sample a header
 *   byte, temperature, three accelerations, and three rates as big-endian int16, and a 3-byte timestamp), unpacked a
 *   byte at a time into int16 arrays (PX4).
 * Verify checks that every packet's checksums hold and its payload comes out as it went in, that every decoded
 * message equals the one encoded, that every unpacked sample equals the one packed at init, and the topic matches. */
#include <stddef.h>

#include "membench.h"
#include "membench_common.h"

/* ---- buffers and chains ---- */
#define BUFS 40u
#define BUF_SIZE 128u
#define HEADROOM 42u /* Ethernet 14 + IP 20 + UDP 8 */
#define PACKETS 3u

struct pbuf {
    struct pbuf *next;
    uint8_t *payload;
    uint16_t len;     /* this buffer's bytes */
    uint16_t tot_len; /* the chain's bytes from here */
    uint8_t ref;
    uint8_t index;
    uint16_t pad;
};

static uint32_t buf_mem[BUFS][BUF_SIZE / 4u];
static struct pbuf pbufs[BUFS];
static uint8_t free_stack[BUFS];
static uint32_t free_top;

static const uint16_t packet_sizes[PACKETS] = {64u, 400u, 900u};
static const uint8_t piece_caps[4] = {64u, 111u, 64u, 93u};

static uint8_t payload_src[900] __attribute__((aligned(4)));
static uint8_t payload_out[900] __attribute__((aligned(4)));

static struct pbuf *chain_alloc(uint32_t len, uint32_t headroom) {
    struct pbuf *head = 0, *last = 0;
    uint32_t left = len, i = 0;
    do {
        if (free_top == 0u) return 0;
        struct pbuf *p = &pbufs[free_stack[--free_top]];
        uint32_t room = (i == 0u ? BUF_SIZE : piece_caps[i % 4u]) - (i == 0u ? headroom : 0u);
        uint32_t n = left < room ? left : room;
        p->payload = (uint8_t *)buf_mem[p->index] + (i == 0u ? headroom : 0u);
        p->len = (uint16_t)n;
        p->tot_len = (uint16_t)left;
        p->ref = 1u;
        p->next = 0;
        if (last) last->next = p;
        else head = p;
        last = p;
        left -= n;
        i++;
    } while (left);
    return head;
}

static void chain_free(struct pbuf *p) {
    while (p) {
        struct pbuf *next = p->next;
        if (--p->ref == 0u) free_stack[free_top++] = p->index;
        p = next;
    }
}

static inline void pbuf_push(struct pbuf *p, uint32_t n) {
    p->payload -= n;
    p->len = (uint16_t)(p->len + n);
    p->tot_len = (uint16_t)(p->tot_len + n);
}

static inline void pbuf_pull(struct pbuf *p, uint32_t n) {
    p->payload += n;
    p->len = (uint16_t)(p->len - n);
    p->tot_len = (uint16_t)(p->tot_len - n);
}

static void copy_piece(uint8_t *dst, const uint8_t *src, uint32_t n) {
    if ((((uintptr_t)dst | (uintptr_t)src) & 3u) == 0u) {
        uint32_t *d = (uint32_t *)dst;
        const uint32_t *s = (const uint32_t *)src;
        for (; n >= 4u; n -= 4u) *d++ = *s++;
        dst = (uint8_t *)d;
        src = (const uint8_t *)s;
    }
    for (uint32_t i = 0; i < n; i++) dst[i] = src[i];
}

static MB_NOINLINE void chain_copy_in(struct pbuf *p, uint32_t offset, const uint8_t *src, uint32_t len) {
    for (; p && len; p = p->next) {
        if (offset >= p->len) {
            offset -= p->len;
            continue;
        }
        uint32_t n = p->len - offset;
        if (n > len) n = len;
        copy_piece(p->payload + offset, src, n);
        src += n;
        len -= n;
        offset = 0;
    }
}

static MB_NOINLINE uint32_t chain_copy_out(const struct pbuf *p, uint32_t offset, uint8_t *dst, uint32_t len) {
    uint32_t done = 0;
    for (; p && len; p = p->next) {
        if (offset >= p->len) {
            offset -= p->len;
            continue;
        }
        uint32_t n = p->len - offset;
        if (n > len) n = len;
        copy_piece(dst + done, p->payload + offset, n);
        done += n;
        len -= n;
        offset = 0;
    }
    return done;
}

/* OpenThread's field read: a copy out of the chain into a local, walking from the head. */
static MB_NOINLINE uint32_t chain_read(const struct pbuf *p, uint32_t offset, uint32_t size) {
    uint8_t b[4] = {0, 0, 0, 0};
    chain_copy_out(p, offset, b, size);
    uint32_t v = 0;
    for (uint32_t i = 0; i < size; i++) v = (v << 8) | b[i];
    return v;
}

/* ---- byte-assembled fields ---- */
static inline uint32_t get_be16(const uint8_t *p) {
    uint32_t a = p[0], b = p[1];
    MB_KEEP(a);
    MB_KEEP(b);
    return (a << 8) | b;
}

static inline uint32_t get_le16(const uint8_t *p) {
    uint32_t a = p[0], b = p[1];
    MB_KEEP(a);
    MB_KEEP(b);
    return a | (b << 8);
}

static inline uint32_t get_be32(const uint8_t *p) { return (get_be16(p) << 16) | get_be16(p + 2); }
static inline uint32_t get_le32(const uint8_t *p) { return get_le16(p) | (get_le16(p + 2) << 16); }

static inline void put_be16(uint8_t *p, uint32_t v) {
    uint32_t a = v >> 8, b = v;
    MB_KEEP(a);
    MB_KEEP(b);
    p[0] = (uint8_t)a;
    p[1] = (uint8_t)b;
}

/* ---- the Internet checksum ---- */
static inline uint32_t fold(uint32_t acc) {
    acc = (acc >> 16) + (acc & 0xFFFFu);
    return (acc >> 16) + (acc & 0xFFFFu);
}

static inline uint32_t swap16(uint32_t v) { return ((v & 0xFFu) << 8) | ((v >> 8) & 0xFFu); }

/* The sum of one piece as little-endian 16-bit words, from any start. */
static MB_NOINLINE uint32_t sum_piece(const uint8_t *p, uint32_t len) {
    uint32_t acc = 0;
    int odd = ((uintptr_t)p & 1u) != 0u;
    if (odd && len) {
        acc = (uint32_t)*p++ << 8;
        len--;
    }
    const uint16_t *w = (const uint16_t *)p;
    for (; len > 1u; len -= 2u) acc += *w++;
    if (len) acc += *(const uint8_t *)w;
    acc = fold(acc);
    return odd ? swap16(acc) : acc;
}

static uint32_t sum_chain(const struct pbuf *p, uint32_t acc) {
    int swapped = 0;
    for (; p; p = p->next) {
        acc = fold(acc + sum_piece(p->payload, p->len));
        if (p->len & 1u) {
            swapped = !swapped;
            acc = swap16(acc);
        }
    }
    return swapped ? swap16(acc) : acc;
}

/* The UDP pseudo-header's sum; the addresses are read as the stored words. */
static uint32_t pseudo_sum(uint32_t src, uint32_t dst, uint32_t udp_len) {
    return (src & 0xFFFFu) + (src >> 16) + (dst & 0xFFFFu) + (dst >> 16) + swap16(17u) + swap16(udp_len);
}

/* ---- the packets ---- */
static const uint8_t mac_a[6] = {0x02, 0x11, 0x22, 0x33, 0x44, 0x55};
static const uint8_t mac_b[6] = {0x02, 0xA0, 0xB1, 0xC2, 0xD3, 0xE4};

/* Builds a UDP packet: the payload copied into a fresh chain, then the headers pushed in front and filled. */
static MB_NOINLINE struct pbuf *build(uint32_t len, uint32_t id) {
    struct pbuf *p = chain_alloc(len, HEADROOM);
    if (!p) return 0;
    chain_copy_in(p, 0, payload_src, len);
    pbuf_push(p, 8u);
    uint8_t *udp = p->payload;
    put_be16(udp, 5683u + id);
    put_be16(udp + 2, 49152u + id * 7u);
    put_be16(udp + 4, len + 8u);
    mb_st16u(udp + 6, 0u);
    pbuf_push(p, 20u);
    uint8_t *ip = p->payload;
    ip[0] = 0x45u;
    ip[1] = 0u;
    put_be16(ip + 2, len + 28u);
    put_be16(ip + 4, 0x1000u + id);
    put_be16(ip + 6, 0x4000u);
    ip[8] = 64u;
    ip[9] = 17u;
    mb_st16u(ip + 10, 0u);
    uint32_t src = 0x0A00A8C0u + (id << 24), dst = 0x0100A8C0u; /* 192.168.0.10+id, 192.168.0.1 */
    mb_st32u(ip + 12, src);
    mb_st32u(ip + 16, dst);
    mb_st16u(ip + 10, (uint16_t)~sum_piece(ip, 20u));
    pbuf_push(p, 14u);
    uint8_t *eth = p->payload;
    for (uint32_t i = 0; i < 6u; i++) {
        eth[i] = mac_b[i];
        eth[6u + i] = mac_a[i];
    }
    put_be16(eth + 12, 0x0800u);
    /* the UDP checksum over the pseudo-header, the UDP header, and the payload */
    pbuf_pull(p, 34u);
    uint32_t sum = sum_chain(p, pseudo_sum(src, dst, len + 8u));
    pbuf_push(p, 34u);
    uint16_t c = (uint16_t)~sum;
    mb_st16u(udp + 6, c ? c : 0xFFFFu);
    return p;
}

/* Receives a packet and turns it round: checks, swaps the addresses and ports in place, and copies the payload out.
 * Returns the payload length, or 0 if a check failed. */
static MB_NOINLINE uint32_t echo(struct pbuf *p, uint32_t *h) {
    uint8_t *eth = p->payload;
    if (get_be16(eth + 12) != 0x0800u) return 0;
    for (uint32_t i = 0; i < 6u; i++) {
        uint8_t t = eth[i];
        eth[i] = eth[6u + i];
        eth[6u + i] = t;
    }
    pbuf_pull(p, 14u);
    uint8_t *ip = p->payload;
    if (fold(sum_piece(ip, 20u)) != 0xFFFFu) return 0;
    uint32_t total = get_be16(ip + 2);
    uint32_t src = mb_ld32u(ip + 12), dst = mb_ld32u(ip + 16);
    mb_st32u(ip + 12, dst);
    mb_st32u(ip + 16, src);
    /* the fields OpenThread reads one by one, each from the head of the chain */
    *h = mb_mix(*h, chain_read(p, 8u, 1u) | (chain_read(p, 9u, 1u) << 8) | (chain_read(p, 4u, 2u) << 16));
    *h = mb_mix(*h, get_be32(ip + 12) ^ get_le32(ip + 16));
    pbuf_pull(p, 20u);
    uint8_t *udp = p->payload;
    uint32_t udp_len = get_be16(udp + 4);
    if (udp_len + 20u != total) return 0;
    if (fold(sum_chain(p, pseudo_sum(dst, src, udp_len))) != 0xFFFFu) return 0;
    uint32_t sport = get_be16(udp), dport = get_be16(udp + 2);
    put_be16(udp, dport);
    put_be16(udp + 2, sport);
    *h = mb_mix(*h, sport | (dport << 16));
    pbuf_pull(p, 8u);
    uint32_t n = chain_copy_out(p, 0, payload_out, udp_len - 8u);
    pbuf_push(p, 42u);
    return n;
}

/* ---- the table-driven message ---- */
struct sub {
    uint32_t a;
    uint16_t b;
    uint16_t pad;
};

struct msg {
    uint32_t id;
    int32_t temperature;
    uint16_t flags;
    uint8_t priority;
    uint8_t name_len;
    uint8_t name[16];
    struct sub sub;
    uint32_t values[6];
    uint8_t values_count;
    uint8_t pad[3];
};

enum { T_VARINT = 0, T_SVARINT = 1, T_BYTES = 2, T_SUBMSG = 3, T_PACKED = 4 };

/* A field's packed word: tag (bits 0-5), type (6-8), offset (9-18), width in bytes (19-21), count (22-26), the
 * sub-message's table (27-31). */
#define FIELD(tag, type, member, width, count, sub)                                                                    \
    ((uint32_t)(tag) | ((uint32_t)(type) << 6) | ((uint32_t)offsetof(struct msg, member) << 9) |                       \
     ((uint32_t)(width) << 19) | ((uint32_t)(count) << 22) | ((uint32_t)(sub) << 27))
#define SUBFIELD(tag, member, width)                                                                                   \
    ((uint32_t)(tag) | ((uint32_t)T_VARINT << 6) | ((uint32_t)offsetof(struct sub, member) << 9) |                     \
     ((uint32_t)(width) << 19) | (1u << 22))

static const uint32_t sub_fields[] = {SUBFIELD(1, a, 4), SUBFIELD(2, b, 2), 0u};
static const uint32_t msg_fields[] = {
    FIELD(1, T_VARINT, id, 4, 1, 0),        FIELD(2, T_SVARINT, temperature, 4, 1, 0),
    FIELD(3, T_VARINT, flags, 2, 1, 0),     FIELD(4, T_VARINT, priority, 1, 1, 0),
    FIELD(5, T_BYTES, name, 1, 16, 0),      FIELD(6, T_SUBMSG, sub, 4, 1, 1),
    FIELD(7, T_PACKED, values, 4, 6, 0),    0u,
};
static const uint32_t *const field_tables[2] = {msg_fields, sub_fields};

#define F_TAG(w) ((w) & 0x3Fu)
#define F_TYPE(w) (((w) >> 6) & 7u)
#define F_OFFSET(w) (((w) >> 9) & 0x3FFu)
#define F_WIDTH(w) (((w) >> 19) & 7u)
#define F_COUNT(w) (((w) >> 22) & 0x1Fu)
#define F_SUB(w) ((w) >> 27)

#define MESSAGES 4u
#define ENC_SIZE 96u
static struct msg messages[MESSAGES];
static struct msg decoded[MESSAGES];
static uint8_t encoded[MESSAGES][ENC_SIZE] __attribute__((aligned(4)));
static uint32_t encoded_len[MESSAGES];

struct ostream {
    uint8_t *buf; /* 0: only count */
    uint32_t pos;
};

static void put_byte(struct ostream *s, uint32_t b) {
    if (s->buf) s->buf[s->pos] = (uint8_t)b;
    s->pos++;
}

static void put_varint(struct ostream *s, uint32_t v) {
    while (v >= 0x80u) {
        put_byte(s, (v & 0x7Fu) | 0x80u);
        v >>= 7;
    }
    put_byte(s, v);
}

static uint32_t load_width(const uint8_t *p, uint32_t width) {
    return width == 1u ? *p : width == 2u ? *(const uint16_t *)p : *(const uint32_t *)p;
}

static void store_width(uint8_t *p, uint32_t width, uint32_t v) {
    if (width == 1u) *p = (uint8_t)v;
    else if (width == 2u) *(uint16_t *)p = (uint16_t)v;
    else *(uint32_t *)p = v;
}

static MB_NOINLINE void encode(struct ostream *s, const uint32_t *table, const uint8_t *obj) {
    for (; *table; table++) {
        uint32_t f = *table, type = F_TYPE(f), width = F_WIDTH(f);
        const uint8_t *p = obj + F_OFFSET(f);
        uint32_t wire = (type == T_VARINT || type == T_SVARINT) ? 0u : 2u;
        put_varint(s, (F_TAG(f) << 3) | wire);
        if (type == T_VARINT) {
            put_varint(s, load_width(p, width));
        } else if (type == T_SVARINT) {
            int32_t v = (int32_t)load_width(p, width);
            put_varint(s, ((uint32_t)v << 1) ^ (uint32_t)(v >> 31));
        } else if (type == T_BYTES) {
            uint32_t n = p[-1];
            put_varint(s, n);
            for (uint32_t i = 0; i < n; i++) put_byte(s, p[i]);
        } else if (type == T_SUBMSG) { /* encoded twice: sized, then written */
            struct ostream size = {0, 0};
            encode(&size, field_tables[F_SUB(f)], p);
            put_varint(s, size.pos);
            encode(s, field_tables[F_SUB(f)], p);
        } else { /* packed: the count byte follows the array */
            uint32_t n = p[F_COUNT(f) * width];
            struct ostream size = {0, 0};
            for (uint32_t i = 0; i < n; i++) put_varint(&size, load_width(p + i * width, width));
            put_varint(s, size.pos);
            for (uint32_t i = 0; i < n; i++) put_varint(s, load_width(p + i * width, width));
        }
    }
}

/* The input stream: every byte comes through a function pointer that advances the struct. */
struct istream;
typedef int (*read_fn)(struct istream *s, uint8_t *b);
struct istream {
    read_fn read;
    const uint8_t *state;
    uint32_t left;
};

static MB_NOINLINE int buffer_read(struct istream *s, uint8_t *b) {
    if (s->left == 0u) return 0;
    *b = *s->state;
    s->state++;
    s->left--;
    return 1;
}

static int get_varint(struct istream *s, uint32_t *v) {
    uint8_t b;
    uint32_t r = 0, shift = 0;
    do {
        if (shift > 28u || !s->read(s, &b)) return 0;
        r |= (uint32_t)(b & 0x7Fu) << shift;
        shift += 7u;
    } while (b & 0x80u);
    *v = r;
    return 1;
}

static MB_NOINLINE int decode(struct istream *s, const uint32_t *table, uint8_t *obj) {
    while (s->left) {
        uint32_t key, v;
        if (!get_varint(s, &key)) return 0;
        const uint32_t *t = table;
        while (*t && F_TAG(*t) != (key >> 3)) t++;
        uint32_t f = *t;
        if (!f) return 0;
        uint32_t type = F_TYPE(f), width = F_WIDTH(f);
        uint8_t *p = obj + F_OFFSET(f);
        if (type == T_VARINT || type == T_SVARINT) {
            if (!get_varint(s, &v)) return 0;
            if (type == T_SVARINT) v = (v >> 1) ^ (0u - (v & 1u));
            store_width(p, width, v);
            continue;
        }
        uint32_t len;
        if (!get_varint(s, &len) || len > s->left) return 0;
        struct istream sub = {s->read, s->state, len};
        if (type == T_BYTES) {
            if (len > F_COUNT(f)) return 0;
            p[-1] = (uint8_t)len;
            for (uint32_t i = 0; i < len; i++)
                if (!sub.read(&sub, &p[i])) return 0;
        } else if (type == T_SUBMSG) {
            if (!decode(&sub, field_tables[F_SUB(f)], p)) return 0;
        } else {
            uint32_t n = 0;
            while (sub.left) {
                if (n >= F_COUNT(f) || !get_varint(&sub, &v)) return 0;
                store_width(p + n * width, width, v);
                n++;
            }
            p[F_COUNT(f) * width] = (uint8_t)n;
        }
        s->state += len;
        s->left -= len;
    }
    return 1;
}

/* ---- the USB descriptors ---- */
static const uint8_t config_descriptor[] = {
    9, 2, 75, 0, 2, 1, 0, 0x80, 50,          /* configuration, total length 75 */
    9, 4, 0, 0, 1, 3, 1, 1, 0,               /* interface 0: HID keyboard */
    9, 0x21, 0x11, 0x01, 0, 1, 0x22, 63, 0,  /* HID descriptor */
    7, 5, 0x81, 3, 8, 0, 10,                 /* endpoint 1 IN, interrupt, 8 bytes */
    8, 0x0B, 1, 2, 2, 2, 1, 0,               /* interface association */
    9, 4, 1, 0, 2, 10, 0, 0, 0,              /* interface 1: data */
    5, 0x24, 0, 0x10, 0x01,                  /* class-specific header */
    7, 5, 0x82, 2, 64, 0, 0,                 /* endpoint 2 IN, bulk, 64 bytes */
    7, 5, 0x02, 2, 0x40, 0x00, 0,            /* endpoint 2 OUT, bulk, 64 bytes */
    6, 0x30, 0, 0, 0, 0,                     /* a companion record */
};

static MB_NOINLINE uint32_t walk_descriptors(uint32_t h, uint32_t *endpoints) {
    const uint8_t *p = config_descriptor, *end = p + get_le16(p + 2);
    uint32_t n = 0;
    while (p < end) {
        uint32_t len = p[0], type = p[1];
        if (len < 2u) break;
        if (type == 5u) {
            h = mb_mix(h, p[2] | ((uint32_t)p[3] << 8) | (get_le16(p + 4) << 16));
            n++;
        } else if (type == 4u) {
            h = mb_mix(h, p[2] | ((uint32_t)p[5] << 8));
        }
        p += len;
    }
    *endpoints = n;
    return h;
}

/* ---- the topics ---- */
#define FILTERS 8u
#define TOPICS 8u
static const char *const filters[FILTERS] = {
    "sensors/+/temperature", "sensors/#", "actuators/valve/+/state", "+/status", "fleet/vehicle/42/telemetry/gps",
    "fleet/vehicle/+/telemetry/#", "#", "config/device/update",
};
static const char *const topics[TOPICS] = {
    "sensors/kitchen/temperature", "sensors/kitchen/humidity", "actuators/valve/7/state", "gateway/status",
    "fleet/vehicle/42/telemetry/gps", "fleet/vehicle/17/telemetry/battery/cell3", "config/device/updates",
    "config/device/update",
};
/* bit f of entry t: filter f matches topic t */
static const uint8_t expected_matches[TOPICS] = {0x43, 0x42, 0x44, 0x48, 0x70, 0x60, 0x40, 0xC0};

static MB_NOINLINE int topic_matches(const char *topic, const char *filter) {
    for (;;) {
        char f = *filter;
        if (f == '#') return 1;
        if (f == '+') {
            while (*topic && *topic != '/') topic++;
            filter++;
            continue;
        }
        char t = *topic;
        if (f != t) return 0;
        if (f == 0) return 1;
        topic++;
        filter++;
    }
}

/* ---- the sensor FIFO ---- */
#define SAMPLES 32u
#define SAMPLE_BYTES 20u
static uint8_t fifo[4u + SAMPLES * SAMPLE_BYTES] __attribute__((aligned(4)));
static int16_t accel[3][SAMPLES], gyro[3][SAMPLES], temperature[SAMPLES];
static uint32_t stamps[SAMPLES];
static int16_t packed_values[SAMPLES][7];

static MB_NOINLINE uint32_t unpack_samples(void) {
    uint32_t n = get_le32(fifo);
    if (n > SAMPLES) n = SAMPLES;
    for (uint32_t i = 0; i < n; i++) {
        const uint8_t *s = fifo + 4u + i * SAMPLE_BYTES;
        if (s[0] != 0xA5u) continue;
        temperature[i] = (int16_t)get_be16(s + 1);
        for (uint32_t k = 0; k < 3u; k++) {
            accel[k][i] = (int16_t)get_be16(s + 3 + 2u * k);
            gyro[k][i] = (int16_t)get_be16(s + 9 + 2u * k);
        }
        uint32_t a = s[15], b = s[16], c = s[17];
        MB_KEEP(a);
        MB_KEEP(b);
        stamps[i] = (a << 16) | (b << 8) | c;
    }
    return n;
}

/* ---- the kernel ---- */
static uint32_t last_result;
static int run_ok;

static uint32_t packets_run(int check) {
    uint32_t h = MB_SEED;
    free_top = 0;
    for (uint32_t i = 0; i < BUFS; i++) free_stack[free_top++] = (uint8_t)(BUFS - 1u - i);

    for (uint32_t k = 0; k < PACKETS; k++) {
        uint32_t len = packet_sizes[k];
        struct pbuf *p = build(len, k);
        if (!p) {
            run_ok = 0;
            continue;
        }
        uint32_t n = 0;
        for (struct pbuf *q = p; q; q = q->next) n++;
        h = mb_mix(h, n);
        uint32_t got = echo(p, &h);
        h = mb_mix(h, got);
        if (got != len) run_ok = 0;
        h = mb_sum_words(h, (const uint32_t *)payload_out, got / 4u);
        if (check)
            for (uint32_t i = 0; i < len; i++)
                if (payload_out[i] != payload_src[i]) run_ok = 0;
        chain_free(p);
    }

    for (uint32_t m = 0; m < MESSAGES; m++) {
        struct ostream s = {encoded[m], 0};
        encode(&s, msg_fields, (const uint8_t *)&messages[m]);
        encoded_len[m] = s.pos;
        h = mb_sum_bytes(h, encoded[m], s.pos);
        uint32_t *d = (uint32_t *)&decoded[m];
        for (uint32_t i = 0; i < sizeof(struct msg) / 4u; i++) d[i] = 0u;
        struct istream in = {buffer_read, encoded[m], s.pos};
        h = mb_mix(h, (uint32_t)decode(&in, msg_fields, (uint8_t *)&decoded[m]));
        h = mb_sum_words(h, d, sizeof(struct msg) / 4u);
    }

    uint32_t endpoints;
    h = walk_descriptors(h, &endpoints);
    h = mb_mix(h, endpoints);
    if (endpoints != 3u) run_ok = 0;

    for (uint32_t t = 0; t < TOPICS; t++) {
        uint32_t m = 0;
        for (uint32_t f = 0; f < FILTERS; f++) m |= (uint32_t)topic_matches(topics[t], filters[f]) << f;
        h = mb_mix(h, m);
        if (m != expected_matches[t]) run_ok = 0;
    }

    h = mb_mix(h, unpack_samples());
    h = mb_sum_halves(h, (const uint16_t *)accel, 3u * SAMPLES);
    h = mb_sum_halves(h, (const uint16_t *)gyro, 3u * SAMPLES);
    h = mb_sum_halves(h, (const uint16_t *)temperature, SAMPLES);
    h = mb_sum_words(h, stamps, SAMPLES);
    return h;
}

void system_packets_init(void) {
    uint32_t s = 0x9AC7u;
    for (uint32_t i = 0; i < sizeof payload_src; i++) payload_src[i] = (uint8_t)mb_rand(&s);
    for (uint32_t i = 0; i < BUFS; i++) pbufs[i].index = (uint8_t)i;
    for (uint32_t m = 0; m < MESSAGES; m++) {
        struct msg *g = &messages[m];
        g->id = mb_rand(&s) >> (m * 7u);
        g->temperature = (int32_t)(mb_rand(&s) % 8000u) - 3000;
        g->flags = (uint16_t)mb_rand(&s);
        g->priority = (uint8_t)(m * 3u + 1u);
        g->name_len = (uint8_t)(5u + m * 3u);
        for (uint32_t i = 0; i < g->name_len; i++) g->name[i] = (uint8_t)('a' + (mb_rand(&s) % 26u));
        g->sub.a = mb_rand(&s) >> 3;
        g->sub.b = (uint16_t)(mb_rand(&s) >> 20);
        g->values_count = (uint8_t)(2u + m);
        for (uint32_t i = 0; i < g->values_count; i++) g->values[i] = mb_rand(&s) >> (i * 4u);
    }
    fifo[0] = SAMPLES;
    for (uint32_t i = 0; i < SAMPLES; i++) {
        uint8_t *p = fifo + 4u + i * SAMPLE_BYTES;
        p[0] = 0xA5u;
        for (uint32_t k = 0; k < 7u; k++) {
            int16_t v = (int16_t)mb_rand(&s);
            packed_values[i][k] = v;
            p[1u + 2u * k] = (uint8_t)((uint16_t)v >> 8);
            p[2u + 2u * k] = (uint8_t)v;
        }
        p[15] = (uint8_t)(i >> 4);
        p[16] = (uint8_t)(i * 17u);
        p[17] = (uint8_t)(i * 29u);
    }
}

uint32_t system_packets_call(void) {
    run_ok = 1;
    last_result = packets_run(0);
    return last_result;
}

static int bytes_equal(const void *a, const void *b, uint32_t n) {
    const uint8_t *x = a, *y = b;
    for (uint32_t i = 0; i < n; i++)
        if (x[i] != y[i]) return 0;
    return 1;
}

int system_packets_verify(void) {
    if (!run_ok) return 0;
    run_ok = 1;
    uint32_t h = packets_run(1);
    if (!run_ok || h != last_result) return 0;
    for (uint32_t m = 0; m < MESSAGES; m++)
        if (!bytes_equal(&decoded[m], &messages[m], sizeof(struct msg))) return 0;
    for (uint32_t i = 0; i < SAMPLES; i++) {
        if (temperature[i] != packed_values[i][0]) return 0;
        for (uint32_t k = 0; k < 3u; k++)
            if (accel[k][i] != packed_values[i][1u + k] || gyro[k][i] != packed_values[i][4u + k]) return 0;
        if (stamps[i] != (((i >> 4) << 16) | ((i * 17u & 0xFFu) << 8) | (i * 29u & 0xFFu))) return 0;
    }
    return 1;
}
