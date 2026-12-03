/* The section layout of membench-code's ELFs (specs/planned/memory-access/code-in-ram-firmware.md), whose code runs
 * from RAM: in flash only the vector table and the section .boot (bench.h's BENCH_BOOT: Reset_Handler,
 * Exception_Handler, bench_exit, QEMU's Trigger_Handler), all that may run before the start-up's copy; the code, its
 * literal pools, and the constants in the output section .data, in RAM with its load address in flash, which
 * Reset_Handler's .data loop copies. A target's targets/<target>/memory.ld holds MEMORY { FLASH, RAM } only;
 * tools/bench/build.py passes this file as a second -T after it. */
ENTRY(Reset_Handler)

SECTIONS
{
    .boot : ALIGN(1024)
    {
        KEEP(*(.vectors))
        *(.boot)
        . = ALIGN(4);
    } > FLASH

    .ARM.exidx : { *(.ARM.exidx*) } > FLASH

    .data : ALIGN(4)
    {
        __data_start = .;
        *(.text .text.*)
        *(.rodata .rodata.*)
        /* The writable data and .bss start on a 4 KB page with no code: Unicorn never marks a page with translated
         * code dirty, so every store to such a page takes its slow path (Unicorn 2.1.3 qemu/accel/tcg/cputlb.c). */
        . = ALIGN(4096);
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
