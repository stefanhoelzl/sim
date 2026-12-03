/* mps2-an505 (13e771fc7:legacy/bench/firmware/targets/qemu-an505): code in SSRAM1 through its Secure alias
 * (QEMU sets init-svtor = 0x10000000), data in SSRAM2 through its Secure alias (QEMU 11.1.2 hw/arm/mps2-tz.c
 * an505_raminfo).
 * MEMORY only: tools/bench/build.py passes the section layout, common/sections.ld or sections-ram.ld, as a second -T
 * after this file. */
MEMORY
{
    FLASH (rx)  : ORIGIN = 0x10000000, LENGTH = 4M
    RAM   (rwx) : ORIGIN = 0x38000000, LENGTH = 2M
}
