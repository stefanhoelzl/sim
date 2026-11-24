/* STM32L552 as modeled by Renode 1.17.0 stm32l552.repl: flash 512 KB, SRAM1 192 KB. */
MEMORY
{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 512K
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 192K
}
INCLUDE sections.ld
