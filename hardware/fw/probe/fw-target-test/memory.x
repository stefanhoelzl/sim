/* The STM32U575ZI's memory in its nonsecure aliases (TZEN = 0): 2 MB of main flash at 0x08000000
   [RM0456 Rev 7 §2.3.2 Figure 4 p.142], and SRAM1 alone, 192 KB at 0x20000000 [RM0456 Rev 7 §2.3.3 Table 7 p.149],
   the SRAM present on every STM32U575/585 whatever the state of SRAM2 and SRAM3. */
MEMORY {
    FLASH : ORIGIN = 0x08000000, LENGTH = 2048K
    RAM : ORIGIN = 0x20000000, LENGTH = 192K
}
