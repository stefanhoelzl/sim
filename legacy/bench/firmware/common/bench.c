/* Results and exit via Arm semihosting (BKPT 0xAB): SYS_WRITE0 for output, SYS_EXIT to stop. */
#include <stdarg.h>
#include <stdint.h>

#include "bench.h"

#define SYS_WRITE0 0x04u
#define SYS_EXIT 0x18u
#define ADP_STOPPED_APPLICATION_EXIT 0x20026u
#define ADP_STOPPED_RUNTIME_ERROR_UNKNOWN 0x20023u

static uint32_t semihost(uint32_t op, uintptr_t arg) {
    register uint32_t r0 __asm("r0") = op;
    register uintptr_t r1 __asm("r1") = arg;
    __asm volatile("bkpt 0xab" : "+r"(r0) : "r"(r1) : "memory");
    return r0;
}

void bench_puts(const char *s) { semihost(SYS_WRITE0, (uintptr_t)s); }

/* Minimal formatter: %s %c %d %i %u %x %X %p with optional '0' flag, width and 'l' modifiers. Enough for the
 * scenarios and CoreMark's ee_printf calls (HAS_FLOAT = 0). */
static char *fmt_uint(char *p, char *end, unsigned long v, unsigned base, int upper, int width, char pad, int neg) {
    char tmp[24];
    int n = 0;
    const char *digits = upper ? "0123456789ABCDEF" : "0123456789abcdef";
    do {
        tmp[n++] = digits[v % base];
        v /= base;
    } while (v);
    if (neg) {
        if (pad == '0' && p < end) *p++ = '-';
        else tmp[n++] = '-';
        width--;
    }
    for (int i = n; i < width && p < end; i++) *p++ = pad;
    while (n && p < end) *p++ = tmp[--n];
    return p;
}

static void vformat(char *buf, unsigned size, const char *fmt, va_list ap) {
    char *p = buf, *end = buf + size - 1;
    while (*fmt && p < end) {
        if (*fmt != '%') {
            *p++ = *fmt++;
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
        case 's': {
            const char *s = va_arg(ap, const char *);
            while (*s && p < end) *p++ = *s++;
            break;
        }
        case 'c': *p++ = (char)va_arg(ap, int); break;
        case 'd':
        case 'i': {
            long v = lng ? va_arg(ap, long) : va_arg(ap, int);
            p = fmt_uint(p, end, v < 0 ? (unsigned long)-v : (unsigned long)v, 10, 0, width, pad, v < 0);
            break;
        }
        case 'u': p = fmt_uint(p, end, lng ? va_arg(ap, unsigned long) : va_arg(ap, unsigned), 10, 0, width, pad, 0); break;
        case 'x':
        case 'X':
            p = fmt_uint(p, end, lng ? va_arg(ap, unsigned long) : va_arg(ap, unsigned), 16, c == 'X', width, pad, 0);
            break;
        case 'p': p = fmt_uint(p, end, (uintptr_t)va_arg(ap, void *), 16, 0, 8, '0', 0); break;
        case '%': *p++ = '%'; break;
        default: break;
        }
    }
    *p = 0;
}

void bench_printf(const char *fmt, ...) {
    char buf[256];
    va_list ap;
    va_start(ap, fmt);
    vformat(buf, sizeof buf, fmt, ap);
    va_end(ap);
    bench_puts(buf);
}

/* CoreMark's output hook (core_portme.h: HAS_PRINTF 0). */
int ee_printf(const char *fmt, ...) {
    char buf[256];
    va_list ap;
    va_start(ap, fmt);
    vformat(buf, sizeof buf, fmt, ap);
    va_end(ap);
    bench_puts(buf);
    return 0;
}

void bench_exit(int ok) {
    bench_printf("BENCH-END %s\n", ok ? "ok" : "fail");
    for (;;) semihost(SYS_EXIT, ok ? ADP_STOPPED_APPLICATION_EXIT : ADP_STOPPED_RUNTIME_ERROR_UNKNOWN);
}
