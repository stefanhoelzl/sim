/* The RP2350B module's memory, as embassy's examples/rp235x/memory.x: 2 MB of flash (the smaller of the module's
   flash sizes) and the striped SRAM. embassy-rp places the IMAGE_DEF block in .start_block, within the first 4 KB of
   flash, where the boot ROM looks for it. */
MEMORY {
    FLASH : ORIGIN = 0x10000000, LENGTH = 2048K
    RAM : ORIGIN = 0x20000000, LENGTH = 512K
    SRAM4 : ORIGIN = 0x20080000, LENGTH = 4K
    SRAM5 : ORIGIN = 0x20081000, LENGTH = 4K
}

SECTIONS {
    .start_block : ALIGN(4)
    {
        __start_block_addr = .;
        KEEP(*(.start_block));
        KEEP(*(.boot_info));
    } > FLASH
} INSERT AFTER .vector_table;

/* .text starts after the boot block */
_stext = ADDR(.start_block) + SIZEOF(.start_block);

SECTIONS {
    .bi_entries : ALIGN(4)
    {
        __bi_entries_start = .;
        KEEP(*(.bi_entries));
        . = ALIGN(4);
        __bi_entries_end = .;
    } > FLASH
} INSERT AFTER .text;

SECTIONS {
    .end_block : ALIGN(4)
    {
        __end_block_addr = .;
        KEEP(*(.end_block));
    } > FLASH
} INSERT AFTER .uninit;

PROVIDE(start_to_end = __end_block_addr - __start_block_addr);
PROVIDE(end_to_start = __start_block_addr - __end_block_addr);

/* The stack reserve: the stack grows down from the top of RAM (cortex-m-rt's _stack_start) towards the end of the
   static data in RAM (__euninit), the bridge's arena among it, and keeps at least 32 KiB. The link fails when the
   static data leaves less, so the arena's ARENA_BYTES is the largest multiple of 4 KiB that still links. Not
   cortex-m-rt's _stack_end: the .end_block above follows .uninit in FLASH, so _stack_end lands in flash. */
_stack_reserve = 32K;
ASSERT(_stack_start - __euninit >= _stack_reserve, "the static data leaves less than the 32 KiB stack reserve");
