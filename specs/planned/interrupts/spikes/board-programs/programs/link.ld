/* A program at the start of the code window; a vector whose handler the program lacks goes to `unexpected`. */
ENTRY(start)
PROVIDE(h_nmi = unexpected | 1);
PROVIDE(h_hard = unexpected | 1);
PROVIDE(h_mem = unexpected | 1);
PROVIDE(h_bus = unexpected | 1);
PROVIDE(h_usage = unexpected | 1);
PROVIDE(h_svc = unexpected | 1);
PROVIDE(h_dm = unexpected | 1);
PROVIDE(h_pendsv = unexpected | 1);
PROVIDE(h_systick = unexpected | 1);
PROVIDE(h_irq11 = unexpected | 1);
PROVIDE(h_irq12 = unexpected | 1);
PROVIDE(h_irq49 = unexpected | 1);
SECTIONS { .text 0x20000000 : { *(.text) } }
