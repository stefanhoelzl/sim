/* The section layout of every ELF but membench-code's (taken from 4aadb1006:legacy/bench/firmware/common/sections.ld): code,
 * constants, and the vector table in flash, .data loaded there and copied to RAM by the start-up. A target's
 * targets/<target>/memory.ld holds MEMORY { FLASH, RAM } only; tools/bench/build.py passes this file as a second -T
 * after it (specs/planned/memory-access/code-in-ram-firmware.md). */
ENTRY(Reset_Handler)

SECTIONS
{
    .text : ALIGN(1024)
    {
        KEEP(*(.vectors))
        *(.boot .text .text.*)
        *(.rodata .rodata.*)
        . = ALIGN(4);
    } > FLASH

    .ARM.exidx : { *(.ARM.exidx*) } > FLASH

    .data : ALIGN(4)
    {
        __data_start = .;
        *(.data .data.*)
        . = ALIGN(4);
        __data_end = .;
    } > RAM AT > FLASH
    __data_load = LOADADDR(.data);

    .bss (NOLOAD) : ALIGN(4)
    {
        __bss_start = .;
        *(.bss .bss.* COMMON)
        . = ALIGN(4);
        __bss_end = .;
    } > RAM

    __stack_top = ORIGIN(RAM) + LENGTH(RAM);
    /* at least 8 KB of stack between .bss and the top of RAM */
    ASSERT(__bss_end + 8192 <= __stack_top, "RAM overflow: no room for the stack")

    /DISCARD/ : { *(.ARM.attributes) *(.comment) }
}
