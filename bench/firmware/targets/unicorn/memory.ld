/* Unicorn (13e771fc7:legacy/bench/firmware/targets/unicorn): the CPU-only machine's layout;
 * tools/bench/unicorn/run.c maps exactly these regions. The runner stops at each BKPT through its exception hook, so
 * the common start-up serves.
 * MEMORY only: tools/bench/build.py passes the section layout, common/sections.ld or sections-ram.ld, as a second -T
 * after this file. */
MEMORY
{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 2M
    RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 768K
}
