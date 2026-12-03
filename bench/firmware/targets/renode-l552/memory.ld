/* STM32L552 as modeled by Renode 1.17.0 stm32l552.repl (13e771fc7:legacy/bench/firmware/targets/renode-l552):
 * flash 512 KB, SRAM1 192 KB. The trigger handler (startup.c) sits alone in the last 4 KB of the flash: no other code
 * shares a page with the debugger's one breakpoint (specs/planned/cortex-m-core/competitor-benchmark.md "The
 * triggers").
 * MEMORY and the trigger's section only: tools/bench/build.py passes the section layout, common/sections.ld or
 * sections-ram.ld, as a second -T after this file. */
MEMORY
{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 512K - 4K
    TRIG  (rx)  : ORIGIN = 0x0807F000, LENGTH = 4K
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 192K
}

SECTIONS
{
    .trigger : { KEEP(*(.trigger)) } > TRIG
}
