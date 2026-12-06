/* The runner in the STM32U575's SRAM2 [RM0456 r7 §2.3.2 Figure 4 p.142], written by the debugger, never flashed. The
   gate (the first 1 KiB: the stubs of the NMI, the faults, and DebugMonitor, the trampoline, the launch records) stays
   open to a case; the area after it (the vector table first, which VTOR needs 1 KiB-aligned) and the batch in SRAM3
   are closed by the MPU while the case runs. */
MEMORY {
    GATE : ORIGIN = 0x20030000, LENGTH = 1K
    AREA : ORIGIN = 0x20030400, LENGTH = 59K
}
ENTRY(reset_entry);
SECTIONS {
    .gate : { KEEP(*(.gate)); } > GATE
    .text : { KEEP(*(.vectors)); *(.text .text.*); } > AREA
    .rodata : { *(.rodata .rodata.*); } > AREA
    .data : { *(.data .data.*); } > AREA
    .bss (NOLOAD) : { . = ALIGN(4); __sbss = .; *(.bss .bss.*); *(COMMON); . = ALIGN(4); __ebss = .; } > AREA
    /DISCARD/ : { *(.ARM.exidx .ARM.exidx.* .ARM.extab.*); }
}
ASSERT(SIZEOF(.gate) <= 1024, "the gate is larger than 1 KiB");
ASSERT(__ebss <= 0x2003F000, "the runner reaches its stack");
