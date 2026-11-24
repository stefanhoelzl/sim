/* Same layout as the U585 target; the Unicorn runner maps exactly these regions. */
MEMORY
{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 2M
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 768K
}
INCLUDE sections.ld
