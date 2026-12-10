/* Spike study code (specs/planned/connections/spikes/renode-instant.md): the STM32L552's flash and SRAM1 as
 * bench/firmware/targets/renode-l552/memory.ld has them. */
MEMORY
{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 512K
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 192K
}

SECTIONS
{
    .vectors : { KEEP(*(.vectors)) } > FLASH
    .text : { *(.text*) } > FLASH
    _estack = ORIGIN(RAM) + LENGTH(RAM);
}
