/* The output into bench_out and the end in BKPT #0 (bench.h). The formatter is legacy's
 * (4aadb1006:legacy/bench/firmware/common/bench.c): enough for CoreMark's ee_printf calls (HAS_FLOAT 0) and the ports. */
#include "bench.h"

char bench_out[BENCH_OUT_SIZE];
uint32_t bench_out_len;

static void put(char c) {
    if (bench_out_len < BENCH_OUT_SIZE) bench_out[bench_out_len++] = c;
}

static void put_uint(unsigned long v, unsigned base, int width, char pad, int neg) {
    char tmp[24];
    int n = 0;
    do {
        tmp[n++] = "0123456789abcdef"[v % base];
        v /= base;
    } while (v);
    if (neg) {
        if (pad == '0') put('-');
        else tmp[n++] = '-';
        width--;
    }
    for (int i = n; i < width; i++) put(pad);
    while (n) put(tmp[--n]);
}

void bench_vprintf(const char *fmt, va_list ap) {
    while (*fmt) {
        if (*fmt != '%') {
            put(*fmt++);
            continue;
        }
        fmt++;
        char pad = ' ';
        int width = 0, lng = 0;
        if (*fmt == '0') {
            pad = '0';
            fmt++;
        }
        while (*fmt >= '0' && *fmt <= '9') width = width * 10 + (*fmt++ - '0');
        while (*fmt == 'l') {
            lng++;
            fmt++;
        }
        char c = *fmt ? *fmt++ : 0;
        switch (c) {
        case 's':
            for (const char *s = va_arg(ap, const char *); *s; s++) put(*s);
            break;
        case 'd': {
            long v = lng ? va_arg(ap, long) : va_arg(ap, int);
            put_uint(v < 0 ? (unsigned long)-v : (unsigned long)v, 10, width, pad, v < 0);
            break;
        }
        case 'u': put_uint(lng ? va_arg(ap, unsigned long) : va_arg(ap, unsigned), 10, width, pad, 0); break;
        case 'x': put_uint(lng ? va_arg(ap, unsigned long) : va_arg(ap, unsigned), 16, width, pad, 0); break;
        default: break;
        }
    }
}

void bench_printf(const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    bench_vprintf(fmt, ap);
    va_end(ap);
}

BENCH_BOOT void bench_exit(int ok) {
    register uint32_t r0 __asm("r0") = ok ? 1u : 0u;
    for (;;) __asm volatile("bkpt #0" : : "r"(r0) : "memory");
}
