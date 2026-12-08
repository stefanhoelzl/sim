/* Renode's trigger handler (specs/planned/cortex-m-core/competitor-benchmark.md "The triggers"). Renode 1.17.0 takes a
 * BKPT as DebugMonitor; common/startup.c points it and HardFault at Trigger_Handler. The handler sits alone on its page
 * (memory.ld), and the harness's GDB breaks only at its first instruction, where it reads the stacked frame; the
 * handler moves the stacked pc past the BKPT and returns. The frame is on the main stack (no thread runs on the process
 * stack at a trigger); its return address, the BKPT's, is at offset 24. */
__attribute__((naked, section(".trigger"))) void Trigger_Handler(void) {
    __asm volatile("ldr r1, [sp, #24]\n"
                   "adds r1, #2\n"
                   "str r1, [sp, #24]\n"
                   "bx lr\n");
}
