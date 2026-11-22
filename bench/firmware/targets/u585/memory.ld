/* STM32U585: flash 2 MB, SRAM1..3 768 KB contiguous (RM0456 Rev 7 memory map). */
MEMORY
{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 2M
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 768K
}
INCLUDE sections.ld
