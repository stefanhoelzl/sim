/* The handlers' work, measured (run.py budget): one kernel of dmabench (KERNEL), compiled as for the mix, behind
 * vectors that read BenchCounter's UP before and after its handler. It prints per line, and for SysTick as line 10, how
 * often the handler ran and the most bench cycles, at one per instruction, that it took. */
#include "bench.h"
#include "dmabench.h"

#define CAT(a, b) a##b
#define NAME(kernel, part) CAT(kernel, part)
extern const struct dmabench_handlers NAME(KERNEL, _handlers);
void NAME(KERNEL, _init)(void);
uint32_t NAME(KERNEL, _call)(void);
int NAME(KERNEL, _verify)(void);

static volatile uint32_t entries[11], longest[11];

static void measured(uint32_t line, void (*handler)(void)) {
    uint32_t start = BCOUNTER->UP;
    handler();
    uint32_t took = BCOUNTER->UP - start;
    entries[line]++;
    if (took > longest[line]) longest[line] = took;
}
#define LINE(n)                                                                                                        \
    void Line##n##_Handler(void) { measured(n, NAME(KERNEL, _handlers).line[n]); }
LINE(0)
LINE(1)
LINE(2)
LINE(3)
LINE(4)
LINE(5)
LINE(6)
LINE(7)
LINE(8)
LINE(9)
void SysTick_Handler(void) { measured(10, NAME(KERNEL, _handlers).tick); }

int main(void) {
    NAME(KERNEL, _init)();
    bench_start_trigger();
    for (uint32_t k = 0; k < CALLS; k++) NAME(KERNEL, _call)();
    bench_stop_trigger();
    int ok = NAME(KERNEL, _verify)();
    bench_printf("handlers\n"); /* an empty output has no dump on Renode */
    for (uint32_t n = 0; n < 11; n++)
        if (entries[n]) bench_printf("line %u: %u entries, %u\n", (unsigned)n, (unsigned)entries[n], (unsigned)longest[n]);
    return ok ? 0 : 1;
}
