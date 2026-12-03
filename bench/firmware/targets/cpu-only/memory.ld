/* The CPU-only machine (crates/sim-model-cortex-m, testing::cpu_only): the STM32U585's flash, 2 MB, and SRAM1 to
 * SRAM3, 768 KB contiguous (RM0456 Rev 7 memory map). No peripherals and no clock setup: the core runs at its
 * configured 160 MHz.
 * MEMORY only: tools/bench/build.py passes the section layout, common/sections.ld or sections-ram.ld, as a second -T
 * after this file. */
MEMORY
{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 2M
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 768K
}
