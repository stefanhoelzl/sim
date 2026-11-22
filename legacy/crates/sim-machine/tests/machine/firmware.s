@ Test firmware for the machine tests (crates/sim-machine/tests/machine). Regenerate firmware.rs after a change:
@   ./x env python3 crates/sim-machine/tests/firmware.py crates/sim-machine/tests/machine
@ The reset handler counts boots and runs program number MODE (SRAM word 0).
@ The labels whose addresses firmware.rs exports:
@ labels: after_cpsie fault_loop it_loop idle busy_loop dma_window_next stack_window_ret wb_stop_next stm_stop_next
@ labels: ldr_stop_next ldm_stop_next chain_stop_target nz_reset nz_flags nz_exception nz_debug nz_debug_bkpt
@ labels: tap_loop tap_cross tap_other bp_mid bp_it bp_wake bp_ret bp_guest_at

    .syntax unified
    .cpu cortex-m33
    .thumb

    .equ SRAM, 0x20000000
    .equ DEV, 0x40000000           @ test device (Device)
    .equ DMAC, 0x40001000          @ test DMA controller (Dma)
    .equ MBOX, 0x40001400          @ test window (Mailbox), its interrupt on IRQ 1
    .equ AIRCR, 0xE000ED0C
    .equ CCR, 0xE000ED14
    .equ HFSR, 0xE000ED2C
    .equ CFSR, 0xE000ED28
    .equ BFAR, 0xE000ED38
    .equ ISER0, 0xE000E100
    .equ ISPR0, 0xE000E200
    .equ SCR, 0xE000ED10

    @ SRAM words
    .equ MODE, 0
    .equ IRQS, 4
    .equ IPSR_AT, 8
    .equ HFSR_AT, 12
    .equ CFSR_AT, 16
    .equ A, 20
    .equ B, 24
    .equ C, 28
    .equ D, 32
    .equ LOOPS, 36
    .equ REARM, 40
    .equ STACKED_PC, 44
    .equ BOOTS, 48
    .equ BFAR_AT, 52
    .equ SVCS, 56
    .equ TICKS, 60
    .equ E, 64
    .equ F, 68
    .equ G, 72

    @ fp.rs: SRAM words of fp_exc_test and its PendSV handler, and the FP control registers
    .equ H_LR, 76                  @ EXC_RETURN seen by the handler
    .equ H_FPCCR, 80               @ FPCCR on entry
    .equ H_FPCAR, 84               @ FPCAR on entry
    .equ H_SP, 88                  @ SP on entry
    .equ H_SLOT, 92                @ the frame word at SP + 0x20 on entry (S0 of an eagerly stacked frame)
    .equ H_FPCCR2, 96              @ FPCCR after the handler's FP instruction (if any)
    .equ H_SLOT2, 100              @ the frame word at SP + 0x20 after it
    .equ CFG_FPCCR, 104            @ input: FPCCR value to program
    .equ CFG_HFP, 108              @ input: nonzero: the handler executes an FP instruction
    .equ CTRL_FP, 112              @ CONTROL after the thread's FP instructions
    .equ CTRL_RET, 116             @ CONTROL after the return from the handler
    .equ CPACR, 0xE000ED88
    .equ ICSR, 0xE000ED04
    .equ FPCCR, 0xE000EF34
    .equ FPCAR, 0xE000EF38
    .equ FP_CTRL, 0xE0002000
    .equ FP_COMP0, 0xE0002008

    @ Device registers
    .equ ALARM, 4
    .equ ACK, 8
    .equ DMA, 12
    .equ ATTRS, 20
    .equ STAMP, 24
    .equ POWEROFF, 28
    .equ DMA_DST, 32
    .equ COPY, 36
    .equ FIRE, 40

    @ Dma and Mailbox registers
    .equ DMAC_SRC, 0
    .equ DMAC_DST, 4
    .equ DMAC_LEN, 8
    .equ DMAC_GO, 16
    .equ MBOX_ACK, 0x40

    @ The ticker of lazy.rs: COUNT (pure read), ARM (a write starts its timer after that many ns)
    .equ TICKER, 0x40003000
    .equ T_COUNT, 0
    .equ T_ARM, 4

    @ Copier (deferred writer, deferred.rs) at COPIER and its registers
    .equ COPIER, 0x40002000
    .equ CP_SRC, 0
    .equ CP_DST, 4
    .equ CP_LEN, 8
    .equ CP_COUNT, 12

    @ The rearmer of routed.rs: ARM and AGAIN (a write starts its one timer after that many ns), FIRED (pure read)
    .equ REARMER, 0x40003400
    .equ VTOR, 0xE000ED08
    .equ SYST_CSR, 0xE000E010
    .equ SYST_RVR, 0xE000E014

    @ The block copier of alloc.rs (models.rs BlockCopier, its interrupt on IRQ 2) and its registers
    .equ BLOCKCP, 0x40003800
    .equ BC_SRC, 0
    .equ BC_DST, 4
    .equ BC_LEN, 8
    .equ BC_ACK, 16

    .text
vectors:
    .word 0x20010000
    .word reset
    .word fault            @ NMI
    .word fault            @ HardFault
    .word fault            @ MemManage
    .word fault            @ BusFault
    .word fault            @ UsageFault
    .word fault
    .word 0, 0, 0
    .word svcall
    .word fault            @ DebugMonitor
    .word 0
    .word fp_pendsv        @ PendSV
    .word systick          @ SysTick
    .word dev_irq          @ IRQ 0
    .word mbox_irq         @ IRQ 1
    .word block_irq        @ IRQ 2

    .text
    .thumb_func
reset:
    ldr r0, =SRAM
    ldr r1, [r0, #BOOTS]
    adds r1, #1
    str r1, [r0, #BOOTS]
    ldr r1, [r0, #MODE]
    adr r2, programs
    ldr r2, [r2, r1, lsl #2]
    bx r2

    .align 2
programs:
    .word idle             @ 0
    .word busy             @ 1
    .word cpsie_test       @ 2
    .word sev_test         @ 3
    .word semihost         @ 4
    .word ccr_test         @ 5
    .word it_test          @ 6
    .word wfi_test         @ 7
    .word svc_test         @ 8
    .word fault_test       @ 9
    .word priv_test        @ 10
    .word armstate_test    @ 11
    .word flash_test       @ 12
    .word power_test       @ 13
    .word systick_test     @ 14
    .word wfi_masked       @ 15
    .word stack_test       @ 16
    .word vtor_test        @ 17
    .word fetch_test       @ 18
    .word ramcode          @ 19
    .word sevonpend_test   @ 20
    .word dma_window_test  @ 21
    .word stack_window_test @ 22
    .word wb_stop_test     @ 23
    .word stm_stop_test    @ 24
    .word chain_stop_test  @ 25
    .word xpage_test       @ 26
    .word edge_load_test   @ 27
    .word adjacent_test    @ 28
    .word flags_test       @ 29
    .word tap_test         @ 30
    .word copier_test      @ 31
    .word copier_code      @ 32
    .word copier_poll      @ 33
    .word copier_spin      @ 34
    .word copier_lockup    @ 35
    .word pure_poll        @ 36
    .word arm_spin         @ 37
    .word stm_rearm        @ 38
    .word copier_routed    @ 39
    .word stkof_test       @ 40
    .word stkof_zero_test  @ 41
    .word fp_exc_test      @ 42
    .word fp_nocp_user_test @ 43
    .word fpscr_test       @ 44
    .word bp_test          @ 45
    .word ldr_stop_test    @ 46
    .word ldm_stop_test    @ 47
    .word adjacent_code_test @ 48
    .word block_copy_test  @ 49
    .word bp_guest_test    @ 50

    .thumb_func
fault:
    mrs r0, ipsr
    ldr r1, =SRAM
    str r0, [r1, #IPSR_AT]
    ldr r2, =HFSR
    ldr r0, [r2]
    str r0, [r1, #HFSR_AT]
    ldr r2, =CFSR
    ldr r0, [r2]
    str r0, [r1, #CFSR_AT]
    ldr r2, =BFAR
    ldr r0, [r2]
    str r0, [r1, #BFAR_AT]
fault_loop:
    b fault_loop

    .thumb_func
svcall:
    bx lr

    .thumb_func
systick:
    ldr r0, =SRAM
    ldr r1, [r0, #TICKS]
    adds r1, #1
    str r1, [r0, #TICKS]
    bx lr

    @ Counts interrupts, records the stacked PC, acknowledges and re-arms the alarm with REARM ns (if any).
    .thumb_func
dev_irq:
    ldr r0, =SRAM
    ldr r1, [r0, #IRQS]
    adds r1, #1
    str r1, [r0, #IRQS]
    ldr r1, [sp, #24]
    str r1, [r0, #STACKED_PC]
    ldr r2, =DEV
    str r1, [r2, #ACK]
    ldr r1, [r0, #REARM]
    cbz r1, 1f
    str r1, [r2, #ALARM]
1:  bx lr

    .thumb_func
idle:
    b idle

    @ Busy work with an interrupt every 500 ns and a DMA copy every 700 ns.
    .thumb_func
busy:
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r5, =SRAM
    movs r1, #250
    lsls r1, r1, #1
    str r1, [r5, #REARM]
    ldr r4, =DEV
    str r1, [r4, #ALARM]
    movs r1, #175
    lsls r1, r1, #2
    str r1, [r4, #DMA]
    ldr r3, =0x20001000
    movs r6, #1
busy_loop:
    adds r6, r6, #3
    eor r6, r6, r6, lsl #5
    and r7, r6, #0x3C
    str r6, [r3, r7]
    ldr r0, [r5, #LOOPS]
    adds r0, #1
    str r0, [r5, #LOOPS]
    b busy_loop

    @ CPSIE with an interrupt pending: taken right after the CPSIE.
    .thumb_func
cpsie_test:
    cpsid i
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r0, =ISPR0
    str r1, [r0]
    nop
    cpsie i
    .global after_cpsie
after_cpsie:
    nop
    nop
cpsie_loop:
    b cpsie_loop

    @ SEV and AIRCR.SYSRESETREQ between time stamps; MODE becomes idle for the reboot.
    .thumb_func
sev_test:
    ldr r4, =DEV
    ldr r5, =SRAM
    ldr r1, [r4, #STAMP]
    sev
    ldr r2, [r4, #STAMP]
    wfe
    str r1, [r5, #A]
    str r2, [r5, #B]
    movs r0, #0
    str r0, [r5, #MODE]
    ldr r1, =AIRCR
    ldr r2, =0x05FA0004
    ldr r3, [r4, #STAMP]
    str r3, [r5, #C]
    str r2, [r1]
sev_loop:
    b sev_loop

    @ Semihosting: SYS_WRITE0 "hello", then SYS_EXIT with ADP_Stopped_ApplicationExit.
    .thumb_func
semihost:
    movs r0, #4
    ldr r1, =hello
    bkpt #0xAB
    movs r0, #0x18
    ldr r1, =0x20026
    bkpt #0xAB
semihost_loop:
    b semihost_loop

    @ Enables CCR.DIV_0_TRP (a translation configuration change), then divides by zero.
    .thumb_func
ccr_test:
    ldr r0, =CCR
    ldr r1, [r0]
    orr r1, r1, #0x10
    str r1, [r0]
    movs r2, #0
    sdiv r3, r1, r2
ccr_loop:
    b ccr_loop

    @ An interrupt in the middle of an IT block: the alarm write is the IT block's second instruction.
    .thumb_func
it_test:
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r4, =DEV
    ldr r5, =SRAM
    movs r1, #0
    movs r6, #0
    movs r7, #0
    cmp r1, #0
    itttt eq
    addeq r6, r6, #1
    streq r1, [r4, #ALARM]
    addeq r6, r6, #2
    addeq r6, r6, #4
    str r6, [r5, #A]
    movs r1, #1
    cmp r1, #0
    ite eq
    addeq r7, r7, #1
    addne r7, r7, #8
    str r7, [r5, #B]
it_loop:
    b it_loop

    @ WFI until an alarm 20 us later.
    .thumb_func
wfi_test:
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r4, =DEV
    ldr r5, =SRAM
    ldr r1, =20000
    str r1, [r4, #ALARM]
    wfi
    ldr r1, [r4, #STAMP]
    str r1, [r5, #A]
wfi_loop:
    b wfi_loop

    @ Time stamps around a NOP and around an SVC whose handler only returns.
    .thumb_func
svc_test:
    ldr r4, =DEV
    ldr r5, =SRAM
    ldr r1, [r4, #STAMP]
    nop
    ldr r2, [r4, #STAMP]
    svc #0
    ldr r3, [r4, #STAMP]
    str r1, [r5, #A]
    str r2, [r5, #B]
    str r3, [r5, #C]
svc_loop:
    b svc_loop

    @ A load from an unmapped address.
    .thumb_func
fault_test:
    ldr r0, =0x60000000
    ldr r1, [r0]
    b fault_test

    @ The privilege of the CPU's accesses, before and after dropping privilege; an LDRT while privileged is
    @ unprivileged.
    .thumb_func
priv_test:
    ldr r4, =DEV
    ldr r5, =SRAM
    ldr r1, [r4, #ATTRS]
    str r1, [r5, #A]
    ldrt r3, [r4, #ATTRS]
    str r3, [r5, #C]
    movs r0, #1
    msr control, r0
    isb
    ldr r2, [r4, #ATTRS]
    str r2, [r5, #B]
priv_loop:
    b priv_loop

    @ An interworking branch to an even address: Arm state, INVSTATE on the next instruction.
    .thumb_func
armstate_test:
    ldr r1, =armstate_loop
    bic r1, r1, #1
    bx r1
armstate_loop:
    b armstate_loop

    @ A store to flash.
    .thumb_func
flash_test:
    ldr r0, =0x08000000
    str r0, [r0]
flash_loop:
    b flash_loop

    @ Powers itself off for 5 us (the device's power switch), after selecting idle for the next boot.
    .thumb_func
power_test:
    ldr r4, =DEV
    ldr r5, =SRAM
    movs r0, #0
    str r0, [r5, #MODE]
    ldr r1, =5000
    str r1, [r4, #POWEROFF]
power_loop:
    ldr r0, [r5, #LOOPS]
    adds r0, #1
    str r0, [r5, #LOOPS]
    b power_loop

    @ SysTick every 1000 processor cycles.
    .thumb_func
systick_test:
    ldr r0, =SYST_RVR
    ldr r1, =999
    str r1, [r0]
    ldr r0, =SYST_CSR
    movs r1, #7
    str r1, [r0]
systick_loop:
    b systick_loop

    @ WFI with PRIMASK set: the alarm 5 us later wakes the core without the interrupt being taken.
    .thumb_func
wfi_masked:
    cpsid i
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r4, =DEV
    ldr r5, =SRAM
    ldr r1, =5000
    str r1, [r4, #ALARM]
    wfi
    ldr r1, [r4, #STAMP]
    str r1, [r5, #A]
wfi_masked_loop:
    b wfi_masked_loop

    @ An SVC with the main stack pointer at an unmapped address: the stacking faults.
    .thumb_func
stack_test:
    ldr r0, =0x60000100
    msr msp, r0
    svc #0
stack_loop:
    b stack_loop

    @ An SVC with the vector table at an unmapped address: vector fetches fault, then lockup.
    .thumb_func
vtor_test:
    ldr r0, =VTOR
    ldr r1, =0x60000000
    str r1, [r0]
    svc #0
vtor_loop:
    b vtor_loop

    @ A branch to an unmapped address.
    .thumb_func
fetch_test:
    ldr r0, =0x60000001
    bx r0

    @ Code in SRAM, overwritten between two calls by the copy a store to COPY starts (a device timer at the
    @ store's time: the block ends at the store).
    .thumb_func
ramcode:
    ldr r4, =DEV
    ldr r5, =SRAM
    ldr r0, =0x20003000
    str r0, [r4, #DMA_DST]
    ldr r1, =0x47702002
    str r1, [r0]
    ldr r2, =0x20001000
    ldr r1, =0x47702001
    str r1, [r2]
    adds r6, r0, #1
    blx r6
    str r0, [r5, #A]
    movs r1, #1
    str r1, [r4, #COPY]
    blx r6
    str r0, [r5, #B]
ramcode_loop:
    b ramcode_loop

    @ SCR.SEVONPEND with IRQ 0 disabled: the alarm 2 us later pends it while the core polls ISPR0 (the run
    @ ends by its budget at the alarm); then SEVONPEND is cleared and WFE does not wait (the pend set the
    @ event register).
    .thumb_func
sevonpend_test:
    ldr r0, =SCR
    movs r1, #0x10
    str r1, [r0]
    ldr r4, =DEV
    ldr r5, =SRAM
    ldr r1, =2000
    str r1, [r4, #ALARM]
    ldr r2, =ISPR0
1:  ldr r3, [r2]
    cmp r3, #0
    beq 1b
    movs r1, #0
    str r1, [r0]
    wfe
    ldr r1, [r4, #STAMP]
    str r1, [r5, #A]
sevonpend_loop:
    b sevonpend_loop

    @ IRQ 1 (the mailbox): records the stacked PC in C and B at entry in D, counts in E, acknowledges.
    .thumb_func
mbox_irq:
    ldr r0, =SRAM
    ldr r1, [sp, #24]
    str r1, [r0, #C]
    ldr r1, [r0, #B]
    str r1, [r0, #D]
    ldr r1, [r0, #E]
    adds r1, #1
    str r1, [r0, #E]
    ldr r2, =MBOX
    str r1, [r2, #MBOX_ACK]
    bx lr

    @ The test DMA copies 4 words from SRAM 0x20001000 into the mailbox at the time of the CPU's store to its
    @ GO register (its timer, in the store's instant); the mailbox interrupt (IRQ 1) is taken right after that
    @ store (B still 0). Then the busy program.
    .thumb_func
dma_window_test:
    ldr r0, =ISER0
    movs r1, #2
    str r1, [r0]
    ldr r4, =DMAC
    ldr r5, =SRAM
    ldr r1, =0x20001000
    str r1, [r4, #DMAC_SRC]
    ldr r1, =MBOX
    str r1, [r4, #DMAC_DST]
    movs r1, #4
    str r1, [r4, #DMAC_LEN]
    str r1, [r4, #DMAC_GO]
    .global dma_window_next
dma_window_next:
    movs r1, #1
    str r1, [r5, #B]
    b busy

    @ An SVC with the main stack pointer at SRAM word F (in a window); with G = 1 from unprivileged Thread
    @ mode (CONTROL.nPRIV). Back from the handler: A = 1.
    .thumb_func
stack_window_test:
    ldr r5, =SRAM
    ldr r0, [r5, #F]
    msr msp, r0
    ldr r1, [r5, #G]
    msr control, r1
    isb
    svc #0
    .global stack_window_ret
stack_window_ret:
    movs r1, #1
    str r1, [r5, #A]
stack_window_loop:
    b stack_window_loop
    @ Exit requests end the block after their instruction, with all of its writes done (stop tails). These
    @ programs use stop_vectors, whose interrupt handler also records the stacked r0 in D.
    @ An alarm write with base writeback; the next instruction overwrites the base unread.
    .thumb_func
wb_stop_test:
    bl use_stop_vectors
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r0, =DEV + ALARM
    movs r1, #0
    str r1, [r0], #4
wb_stop_next:
    movs r0, #0
wb_stop_loop:
    b wb_stop_loop

    @ An STM whose first store (the alarm) requests the exit: the later stores (ACK, then the DMA period
    @ 1 ms, which never elapses in the test) and the writeback complete before the interrupt.
    .thumb_func
stm_stop_test:
    bl use_stop_vectors
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r0, =DEV + ALARM
    movs r1, #0
    movs r2, #0
    ldr r3, =1000000
    stmia r0!, {r1, r2, r3}
stm_stop_next:
    movs r0, #0
stm_stop_loop:
    b stm_stop_loop

    @ A read with an effect (FIRE starts the alarm now) requests the exit: the instruction completes with the
    @ loaded value in r0, which the interrupt stacks.
    .thumb_func
ldr_stop_test:
    bl use_stop_vectors
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r2, =DEV + FIRE
    ldr r0, [r2]
ldr_stop_next:
    movs r1, #0
ldr_stop_loop:
    b ldr_stop_loop

    @ An LDM whose first load (FIRE) requests the exit: r0 gets that load's value, the second load completes.
    .thumb_func
ldm_stop_test:
    bl use_stop_vectors
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r2, =DEV + FIRE
    ldmia r2, {r0, r1}
ldm_stop_next:
    ldr r3, =SRAM
    str r1, [r3, #A]
ldm_stop_loop:
    b ldm_stop_loop

    @ CPSIE with the interrupt pending as the last instruction of a block whose successor (CPSID, translated
    @ and linked in the first pass) is linked: the exit request returns to the dispatcher, so the interrupt
    @ is taken before the CPSID (chaining into it would mask the interrupt again).
    .thumb_func
chain_stop_test:
    bl use_stop_vectors
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r4, =DEV
    ldr r5, =SRAM
    movs r6, #0
    cpsid i
1:  cpsie i
chain_stop_target:
    cpsid i
    adds r6, #1
    str r6, [r5, #A]
    cmp r6, #2
    beq chain_stop_loop
    movs r1, #0
    str r1, [r4, #ALARM]
    b 1b
chain_stop_loop:
    b chain_stop_loop

    @ Unaligned word stores that run from SRAM page 0x20002000 into the next page, which holds translated
    @ code (execution.md "Dynamic addresses", "Code-write detection"): a function at 0x20003000
    @ (movs r0, #n; bx lr) is called once (translated),
    @ then a store at 0x20002FFE rewrites its first instruction and the next call must run the new one. The
    @ first store's address is a constant of its block (literal pool), the second's is loaded from SRAM
    @ (the page-table path). Results in A (2), B (3) and C (4).
    .thumb_func
xpage_test:
    ldr r5, =SRAM
    ldr r0, =0x20003000
    ldr r1, =0x47702002
    str r1, [r0]
    adds r6, r0, #1
    blx r6
    str r0, [r5, #A]
    ldr r1, =0x20030000
    ldr r2, =0x20002FFE
    str r1, [r2]
    dsb
    isb
    blx r6
    str r0, [r5, #B]
    str r2, [r5, #E]
    ldr r3, [r5, #E]
    ldr r1, =0x20040000
    str r1, [r3]
    dsb
    isb
    blx r6
    str r0, [r5, #C]
xpage_loop:
    b xpage_loop

    @ An unaligned word load at 0x2000FFFE, the last bytes of SRAM, runs into unmapped memory: a BusFault
    @ (HardFault here). The address is loaded from SRAM (the page-table path). A = 1 before the load; B
    @ stays 0 (the load never completes).
    .thumb_func
edge_load_test:
    ldr r5, =SRAM
    ldr r2, =0x2000FFFE
    str r2, [r5, #E]
    ldr r3, [r5, #E]
    movs r0, #1
    str r0, [r5, #A]
    ldr r1, [r3]
    str r1, [r5, #B]
edge_load_loop:
    b edge_load_loop

    @ With a second SRAM region mapped right after SRAM (the test adds it at 0x20010000): an unaligned
    @ word store at 0x2000FFFE writes two bytes into each region, and word loads there read them back,
    @ once through the page table (B) and once at a constant address (C).
    .thumb_func
adjacent_test:
    ldr r5, =SRAM
    ldr r2, =0x2000FFFE
    str r2, [r5, #E]
    ldr r3, [r5, #E]
    ldr r1, =0x44332211
    str r1, [r3]
    ldr r0, [r3]
    str r0, [r5, #B]
    ldr r4, =0x2000FFFE
    ldr r0, [r4]
    str r0, [r5, #C]
    movs r0, #1
    str r0, [r5, #A]
adjacent_loop:
    b adjacent_loop

    @ With a second SRAM region mapped right after SRAM (the test adds it at 0x20010000): the 32-bit instruction
    @ `movw r0, #0x1234` has its first halfword in SRAM (0x2000FFFE) and its second in the other region,
    @ followed by `bx lr` there. A = r0 after the call.
    .thumb_func
adjacent_code_test:
    ldr r5, =SRAM
    ldr r2, =0x2000FFFE
    ldr r1, =0xF241
    strh r1, [r2]
    ldr r3, =0x20010000
    ldr r1, =0x2034
    strh r1, [r3]
    ldr r1, =0x4770
    strh r1, [r3, #2]
    adds r6, r2, #1
    blx r6
    str r0, [r5, #A]
adjacent_code_loop:
    b adjacent_code_loop

    @ Flag-setting add and subtract on run-time operands: E pairs (a, b) at SRAM+0x100 (written by the test);
    @ per pair, 12 words at SRAM+0x200 upwards: ADDS a+b and APSR, SUBS a-b and APSR, APSR of CMN a, b,
    @ APSR of CMP a, b, RSBS 0-a and APSR, QADD a+b and APSR, QSUB a-b and APSR (each APSR read by MRS;
    @ NZCVQ cleared before ADDS, QADD and QSUB). A = 1 when done.
    .thumb_func
flags_test:
    ldr r5, =SRAM
    ldr r6, [r5, #E]
    add r0, r5, #0x100
    add r1, r5, #0x200
    movs r7, #0
flags_loop:
    ldm r0!, {r2, r3}
    msr apsr_nzcvq, r7
    adds r4, r2, r3
    mrs r12, apsr
    stm r1!, {r4, r12}
    subs r4, r2, r3
    mrs r12, apsr
    stm r1!, {r4, r12}
    cmn r2, r3
    mrs r12, apsr
    str r12, [r1], #4
    cmp r2, r3
    mrs r12, apsr
    str r12, [r1], #4
    rsbs r4, r2, #0
    mrs r12, apsr
    stm r1!, {r4, r12}
    msr apsr_nzcvq, r7
    qadd r4, r2, r3
    mrs r12, apsr
    stm r1!, {r4, r12}
    msr apsr_nzcvq, r7
    qsub r4, r2, r3
    mrs r12, apsr
    stm r1!, {r4, r12}
    subs r6, #1
    bne flags_loop
    movs r0, #1
    str r0, [r5, #A]
flags_done:
    b flags_done

    .thumb_func
use_stop_vectors:
    ldr r0, =VTOR
    ldr r1, =stop_vectors
    str r1, [r0]
    bx lr

    .thumb_func
stop_irq:
    ldr r0, =SRAM
    ldr r1, [r0, #IRQS]
    adds r1, #1
    str r1, [r0, #IRQS]
    ldr r1, [sp, #24]
    str r1, [r0, #STACKED_PC]
    ldr r1, [sp]
    str r1, [r0, #D]
    ldr r2, =DEV
    str r1, [r2, #ACK]
    bx lr

    .ltorg

    @ The vector table of the stop-tail programs (IRQ 0: stop_irq).
    .align 7
stop_vectors:
    .word 0x20010000
    .word reset
    .word fault            @ NMI
    .word fault            @ HardFault
    .word fault            @ MemManage
    .word fault            @ BusFault
    .word fault            @ UsageFault
    .word fault
    .word 0, 0, 0
    .word svcall
    .word fault            @ DebugMonitor
    .word 0
    .word fault            @ PendSV
    .word systick          @ SysTick
    .word stop_irq         @ IRQ 0
hello:
    .asciz "hello\n"

    @ ---- APSR.N and APSR.Z through every conversion (flag_words.rs). These programs are entered through the
    @ reset vector (the test writes it), so the first instruction runs with the reset flags.

    @ r12 = the conditions that hold, without changing a flag: bit k for EQ NE CS CC MI PL VS VC HI LS GE LT GT
    @ LE (k = 0..13) through IT blocks, bits 16, 17, 18 for EQ, MI, GT through conditional branches.
    .macro conds
    mov r12, #0
    it eq
    orreq r12, r12, #0x1
    it ne
    orrne r12, r12, #0x2
    it cs
    orrcs r12, r12, #0x4
    it cc
    orrcc r12, r12, #0x8
    it mi
    orrmi r12, r12, #0x10
    it pl
    orrpl r12, r12, #0x20
    it vs
    orrvs r12, r12, #0x40
    it vc
    orrvc r12, r12, #0x80
    it hi
    orrhi r12, r12, #0x100
    it ls
    orrls r12, r12, #0x200
    it ge
    orrge r12, r12, #0x400
    it lt
    orrlt r12, r12, #0x800
    it gt
    orrgt r12, r12, #0x1000
    it le
    orrle r12, r12, #0x2000
    bne 1f
    orr r12, r12, #0x10000
1:  bpl 2f
    orr r12, r12, #0x20000
2:  ble 3f
    orr r12, r12, #0x40000
3:
    .endm

    .align 2
    @ The flags at reset: (APSR, conditions) at SRAM 0x400.
    .thumb_func
nz_reset:
    mrs r3, apsr
    conds
    ldr r5, =SRAM
    add r9, r5, #0x400
    stm r9!, {r3, r12}
    b nz_done

    @ For E entries (a, b, psr) at SRAM 0x100: MSR APSR_nzcvq with psr, then (APSR, conditions); then for
    @ ADDS, SUBS, ANDS, MULS of a and b, each after the same MSR: (result, APSR, conditions); then MSR APSR_g
    @ (GE only, N and Z kept from MULS): (APSR, conditions). From SRAM 0x400.
    .thumb_func
nz_flags:
    ldr r5, =SRAM
    ldr r6, [r5, #E]
    add r8, r5, #0x100
    add r9, r5, #0x400
nz_flags_loop:
    ldm r8!, {r0, r1, r7}
    msr apsr_nzcvq, r7
    mrs r3, apsr
    conds
    stm r9!, {r3, r12}
    msr apsr_nzcvq, r7
    adds r2, r0, r1
    mrs r3, apsr
    conds
    stm r9!, {r2, r3, r12}
    msr apsr_nzcvq, r7
    subs r2, r0, r1
    mrs r3, apsr
    conds
    stm r9!, {r2, r3, r12}
    msr apsr_nzcvq, r7
    ands r2, r0, r1
    mrs r3, apsr
    conds
    stm r9!, {r2, r3, r12}
    msr apsr_nzcvq, r7
    mov r2, r1
    muls r2, r0, r2
    mrs r3, apsr
    conds
    stm r9!, {r2, r3, r12}
    mov r3, #0
    msr apsr_g, r3
    mrs r3, apsr
    conds
    stm r9!, {r3, r12}
    subs r6, #1
    bne nz_flags_loop
    movs r0, #1
    str r0, [r5, #A]
nz_done:
    b nz_done

    @ With nz_vectors (SVCall: nz_svc), for E entries (a, b, psr) at SRAM 0x100: MSR APSR_nzcvq with psr and
    @ SVC, then (APSR, conditions); ADDS of a and b and SVC, then (result, APSR, conditions). nz_svc records
    @ the stacked XPSR before each and returns with its N, Z, C, V inverted. From SRAM 0x400 (r4).
    .thumb_func
nz_exception:
    ldr r0, =VTOR
    ldr r1, =nz_vectors
    str r1, [r0]
    ldr r5, =SRAM
    ldr r6, [r5, #E]
    add r8, r5, #0x100
    add r4, r5, #0x400
nz_exception_loop:
    ldm r8!, {r0, r1, r7}
    msr apsr_nzcvq, r7
    svc #0
    mrs r3, apsr
    conds
    stm r4!, {r3, r12}
    adds r2, r0, r1
    svc #0
    mrs r3, apsr
    conds
    stm r4!, {r2, r3, r12}
    subs r6, #1
    bne nz_exception_loop
    movs r0, #1
    str r0, [r5, #A]
    b nz_done

    .thumb_func
nz_svc:
    ldr r0, [sp, #28]
    str r0, [r4], #4
    eor r0, r0, #0xF0000000
    str r0, [sp, #28]
    bx lr

    @ ADDS of F and G, then a halt at the BKPT nz_debug_bkpt (the debugger reads and writes the XPSR there and
    @ resumes after it), then (result, APSR, conditions) at SRAM 0x400.
    .thumb_func
nz_debug:
    ldr r5, =SRAM
    ldr r0, [r5, #F]
    ldr r1, [r5, #G]
    add r9, r5, #0x400
    adds r2, r0, r1
nz_debug_bkpt:
    bkpt #0
    mrs r3, apsr
    conds
    stm r9!, {r2, r3, r12}
    movs r0, #1
    str r0, [r5, #A]
    b nz_done

    .ltorg

    @ The vector table of the nz_exception program (SVCall: nz_svc).
    .align 7
nz_vectors:
    .word 0x20010000
    .word reset
    .word fault            @ NMI
    .word fault            @ HardFault
    .word fault            @ MemManage
    .word fault            @ BusFault
    .word fault            @ UsageFault
    .word fault
    .word 0, 0, 0
    .word nz_svc           @ SVCall
    .word fault            @ DebugMonitor
    .word 0
    .word fault            @ PendSV
    .word fault            @ SysTick

    @ Taps and dynamic layers (taps.rs): loads at constant addresses (MOVW/MOVT; the JIT bakes their host
    @ addresses), each in its own block: a word at 0x20004000, a word at 0x20004FFE that crosses into the page
    @ at 0x20005000, a word at 0x20006000 (stored to E); then a load from the window at 0x40003000 (taps.rs
    @ places a Device there, aliased at 0x50003000) and the loop count in LOOPS.
    .thumb_func
tap_test:
    ldr r5, =SRAM
    b tap_loop
tap_loop:
    movw r0, #0x4000
    movt r0, #0x2000
    ldr r1, [r0]
    b tap_cross
tap_cross:
    movw r2, #0x4FFE
    movt r2, #0x2000
    ldr r3, [r2]
    b tap_other
tap_other:
    movw r4, #0x6000
    movt r4, #0x2000
    ldr r6, [r4]
    str r6, [r5, #E]
    movw r4, #0x3000
    movt r4, #0x4000
    ldr r6, [r4]
    ldr r7, [r5, #LOOPS]
    adds r7, #1
    str r7, [r5, #LOOPS]
    b tap_loop

    .ltorg

    @ Deferred writers (deferred.rs): the copier copies 64 words from 0x20008000 to 0x20009000 while the core
    @ loops over the words: it reads destination word k, logs it at 0x2000A000 + 4k, stores the loop count to
    @ source word k (ahead of the copy or behind it), and stores the copier's count register to F.
    .thumb_func
copier_test:
    ldr r4, =COPIER
    ldr r5, =SRAM
    ldr r1, =0x20008000
    str r1, [r4, #CP_SRC]
    ldr r3, =0x20009000
    str r3, [r4, #CP_DST]
    movs r0, #64
    str r0, [r4, #CP_LEN]
    ldr r2, =0x2000A000
    movs r6, #0
copier_loop:
    ldr r0, [r3, r6]
    str r0, [r2, r6]
    ldr r7, [r5, #LOOPS]
    adds r7, #1
    str r7, [r5, #LOOPS]
    str r7, [r1, r6]
    ldr r0, [r4, #CP_COUNT]
    str r0, [r5, #F]
    adds r6, #4
    and r6, r6, #0xFC
    b copier_loop

    @ Code from a copier's destination (deferred.rs): the test fills 0x2000C000 with `movs r0, #0xFF; bx lr`;
    @ the copier copies the 16 functions `movs r0, #k; bx lr` of copier_code_src there, one per word, while the
    @ core calls the 16 functions in turn and logs each result at 0x2000A000 + 4k. With G set, the first function
    @ runs once before the copy starts (its page then holds translated code).
    .thumb_func
copier_code:
    ldr r4, =COPIER
    ldr r5, =SRAM
    ldr r3, =0x2000C001
    ldr r0, [r5, #G]
    cbz r0, 1f
    blx r3
1:  adr r0, copier_code_src
    str r0, [r4, #CP_SRC]
    ldr r0, =0x2000C000
    str r0, [r4, #CP_DST]
    movs r0, #16
    str r0, [r4, #CP_LEN]
    ldr r2, =0x2000A000
    movs r7, #0
copier_code_loop:
    adds r6, r3, r7
    blx r6
    str r0, [r2, r7]
    adds r7, #4
    and r7, r7, #0x3C
    ldr r1, [r5, #LOOPS]
    adds r1, #1
    str r1, [r5, #LOOPS]
    b copier_code_loop

    .align 2
copier_code_src:
    .word 0x47702000, 0x47702001, 0x47702002, 0x47702003, 0x47702004, 0x47702005, 0x47702006, 0x47702007
    .word 0x47702008, 0x47702009, 0x4770200A, 0x4770200B, 0x4770200C, 0x4770200D, 0x4770200E, 0x4770200F

    .ltorg

    @ Overdue beats (deferred.rs): the copier copies 16 words from 0x20008000 to 0x20009000; the core waits a few
    @ beats in registers only, then stores 0xFFFFFFFF to every source word (the beats due before a store copy
    @ the old word), polls destination word 14 (counting LOOPS) until it is non-zero and copies the destination
    @ to 0x2000A000. No access to the copier's registers after the start.
    .thumb_func
copier_poll:
    ldr r4, =COPIER
    ldr r5, =SRAM
    ldr r1, =0x20008000
    str r1, [r4, #CP_SRC]
    ldr r3, =0x20009000
    str r3, [r4, #CP_DST]
    movs r0, #16
    str r0, [r4, #CP_LEN]
    movs r0, #60
1:  subs r0, #1
    bne 1b
    mvns r0, r0
    movs r6, #0
2:  str r0, [r1, r6]
    adds r6, #4
    cmp r6, #64
    bne 2b
3:  ldr r7, [r5, #LOOPS]
    adds r7, #1
    str r7, [r5, #LOOPS]
    ldr r0, [r3, #56]
    cmp r0, #0
    beq 3b
    ldr r2, =0x2000A000
    movs r6, #0
4:  ldr r0, [r3, r6]
    str r0, [r2, r6]
    adds r6, #4
    cmp r6, #64
    bne 4b
5:  b 5b

    @ An exact catch-up's timer ends the run (deferred.rs): the copier copies the 16 functions of copier_code_src
    @ to 0x2000C000 while the core calls the first one in a loop (its first fetch makes the copier exact),
    @ counting LOOPS and logging the result at 0x2000A000 and the last count with the old code at 0x2000A004.
    .thumb_func
copier_spin:
    ldr r4, =COPIER
    ldr r5, =SRAM
    ldr r0, =copier_code_src
    str r0, [r4, #CP_SRC]
    ldr r0, =0x2000C000
    str r0, [r4, #CP_DST]
    movs r0, #16
    str r0, [r4, #CP_LEN]
    ldr r2, =0x2000A000
    ldr r3, =0x2000C001
copier_spin_loop:
    blx r3
    str r0, [r2]
    ldr r1, [r5, #LOOPS]
    adds r1, #1
    str r1, [r5, #LOOPS]
    cmp r0, #0xFF
    bne copier_spin_loop
    str r1, [r2, #4]
    b copier_spin_loop

    .ltorg

    @ A run that ends in lockup while the copier copies (deferred.rs): the core starts a copy of 16 words from
    @ 0x20008000 to 0x20009000, then faults into lockup (vector table where nothing is); the run ends once the
    @ copy is done (nothing else can wake the core).
    .thumb_func
copier_lockup:
    ldr r4, =COPIER
    ldr r1, =0x20008000
    str r1, [r4, #CP_SRC]
    ldr r3, =0x20009000
    str r3, [r4, #CP_DST]
    movs r0, #16
    str r0, [r4, #CP_LEN]
    movs r0, #40
1:  subs r0, #1
    bne 1b
    ldr r0, =VTOR
    ldr r1, =0x60000000
    str r1, [r0]
    svc #0
2:  b 2b

    @ lazy.rs: ARM the ticker (100 ns), poll its pure COUNT until the timer fired; A = the device's time stamp
    @ (ns) then, B = COUNT; then 50 more pure reads and SYS_EXIT.
    .thumb_func
pure_poll:
    ldr r4, =SRAM
    ldr r5, =TICKER
    ldr r6, =DEV
    movs r1, #100
    str r1, [r5, #T_ARM]
1:  ldr r0, [r5, #T_COUNT]
    cmp r0, #0
    beq 1b
    ldr r3, [r6, #STAMP]
    str r0, [r4, #B]
    str r3, [r4, #A]
    movs r2, #50
2:  ldr r0, [r5, #T_COUNT]
    subs r2, #1
    bne 2b
    movs r0, #0x18
    ldr r1, =0x20026
    bkpt #0xAB
pure_poll_loop:
    b pure_poll_loop

    @ lazy.rs: ARM the ticker (100 ns), then spin.
    .thumb_func
arm_spin:
    ldr r5, =TICKER
    movs r1, #100
    str r1, [r5, #T_ARM]
arm_spin_loop:
    b arm_spin_loop

    @ routed.rs: twice an STM whose first store arms the rearmer's timer at once (before the run's deadline) and
    @ whose second re-arms it 1 ms later (after it); the second time both stores take their routes. Each pass logs
    @ the timer's expiries so far to A and counts in LOOPS; then spins.
    .thumb_func
stm_rearm:
    ldr r4, =SRAM
    movs r6, #2
1:  ldr r0, =REARMER
    movs r1, #0
    ldr r2, =1000000
    stmia r0!, {r1, r2}
    ldr r1, [r0]
    str r1, [r4, #A]
    ldr r3, [r4, #LOOPS]
    adds r3, #1
    str r3, [r4, #LOOPS]
    subs r6, #1
    bne 1b
stm_rearm_loop:
    b stm_rearm_loop

    @ deferred.rs: copier_test with the copy started by the second store to CP_LEN: the first (no words) asks for
    @ no range, so the second takes the key's route and asks for the first grant inside the routed write.
    .thumb_func
copier_routed:
    ldr r4, =COPIER
    movs r0, #0
    str r0, [r4, #CP_LEN]
    b copier_test

    @ stack_limit.rs: MSPLIM just below the stack pointer is the first non-zero limit (a translation
    @ configuration change: the next run flushes), then SUB SP moves SP below it: STKOF, SP unchanged, and the
    @ instruction after the SUB does not run.
    .thumb_func
stkof_test:
    ldr r0, =0x2000FF00
    msr msplim, r0
    sub sp, sp, #0x200
    movs r3, #1
    ldr r1, =SRAM
    str r3, [r1, #A]
stkof_loop:
    b stkof_loop

    @ The same with MSPLIM = 0: no limit, no configuration change, no fault.
    .thumb_func
stkof_zero_test:
    movs r0, #0
    msr msplim, r0
    sub sp, sp, #0x200
    movs r3, #1
    ldr r1, =SRAM
    str r3, [r1, #A]
stkof_zero_loop:
    b stkof_zero_loop

    .ltorg

    @ fp.rs (fp-and-stack-limit.md "Guarantees"). Full CP10/CP11 access, FPCCR := CFG_FPCCR, S0 := 1.5 and S1 := 2.5 in
    @ Thread mode (the first FP instruction creates the context when ASPEN is set), a sentinel pattern in the 128
    @ bytes below SP, then PendSV. The handler (fp_pendsv) records what it sees; the thread records S0, S1 and
    @ CONTROL after the return.
    .fpu fpv5-sp-d16
    .thumb_func
fp_exc_test:
    ldr r5, =SRAM
    ldr r0, =CPACR
    ldr r1, =0x00F00000
    str r1, [r0]
    ldr r0, =FPCCR
    ldr r1, [r5, #CFG_FPCCR]
    str r1, [r0]
    dsb
    isb
    ldr r1, =0x3FC00000
    vmov s0, r1
    ldr r1, =0x40200000
    vmov s1, r1
    mrs r2, control
    str r2, [r5, #CTRL_FP]
    mov r2, sp
    subs r2, r2, #0x80
    ldr r3, =0xDEADBEEF
    movs r4, #32
fp_exc_fill:
    str r3, [r2], #4
    subs r4, r4, #1
    bne fp_exc_fill
    ldr r0, =ICSR
    ldr r1, =0x10000000
    str r1, [r0]
    dsb
    isb
    vmov r2, s0
    str r2, [r5, #A]
    vmov r2, s1
    str r2, [r5, #B]
    mrs r2, control
    str r2, [r5, #CTRL_RET]
fp_exc_loop:
    b fp_exc_loop

    @ PendSV of fp_exc_test: records LR, FPCCR, FPCAR, SP and the word at SP + 0x20, then (CFG_HFP) loads S0 with
    @ 4.0, which preserves the interrupted FP context when it is still pending, and records FPCCR and the word
    @ at SP + 0x20 again.
    .thumb_func
fp_pendsv:
    ldr r0, =SRAM
    str lr, [r0, #H_LR]
    ldr r1, =FPCCR
    ldr r2, [r1]
    str r2, [r0, #H_FPCCR]
    ldr r1, =FPCAR
    ldr r2, [r1]
    str r2, [r0, #H_FPCAR]
    str sp, [r0, #H_SP]
    @ SP + 0x20 is inside the stack only for an extended frame (EXC_RETURN.FType = 0, bit 4)
    movs r2, #0
    tst lr, #0x10
    bne fp_pendsv_basic
    ldr r2, [sp, #0x20]
fp_pendsv_basic:
    str r2, [r0, #H_SLOT]
    ldr r1, [r0, #CFG_HFP]
    cmp r1, #0
    beq fp_pendsv_done
    ldr r1, =0x40800000
    vmov s0, r1
fp_pendsv_done:
    ldr r1, =FPCCR
    ldr r2, [r1]
    str r2, [r0, #H_FPCCR2]
    movs r2, #0
    tst lr, #0x10
    bne fp_pendsv_basic2
    ldr r2, [sp, #0x20]
fp_pendsv_basic2:
    str r2, [r0, #H_SLOT2]
    bx lr

    @ CPACR.CP10 = 0b01: privileged access only. In unprivileged Thread mode an FP instruction is NOCP, which a
    @ disabled UsageFault escalates to HardFault (the `fault` handler records it).
    .thumb_func
fp_nocp_user_test:
    ldr r0, =CPACR
    ldr r1, =0x00500000
    str r1, [r0]
    dsb
    isb
    mrs r0, control
    orr r0, r0, #1
    msr control, r0
    isb
    vmov s0, r1
    ldr r1, =SRAM
    movs r3, #1
    str r3, [r1, #A]
fp_nocp_user_loop:
    b fp_nocp_user_loop

    @ CMSIS CoreValidation TC_CoreFunc_FPSCR (CMSIS/CoreValidation/Source/CV_CoreFunc.c): write the complement of
    @ FPSCR, read it back, restore. A = the original, B = the complement as read, C = after the restore.
    .thumb_func
fpscr_test:
    ldr r0, =CPACR
    ldr r1, =0x00F00000
    str r1, [r0]
    dsb
    isb
    vmrs r4, fpscr
    mvn r1, r4
    vmsr fpscr, r1
    vmrs r2, fpscr
    vmsr fpscr, r4
    vmrs r3, fpscr
    ldr r5, =SRAM
    str r4, [r5, #A]
    str r2, [r5, #B]
    str r3, [r5, #C]
fpscr_loop:
    b fpscr_loop

    @ Breakpoint targets of breakpoints.rs (the probe sets an FPB comparator on one): r6 gets one bit per instruction
    @ that ran. bp_mid is in the middle of a block, bp_it the IT block's second instruction, bp_wake the first
    @ instruction after a WFI woken with PRIMASK set (the first block of a run), bp_ret the return address of
    @ the interrupt taken after the CPSIE (the first block after an exception return). A = 7, B = 31, C = 95,
    @ D = 223 once all ran.
    .thumb_func
bp_test:
    ldr r0, =ISER0
    movs r1, #1
    str r1, [r0]
    ldr r4, =DEV
    ldr r5, =SRAM
    movs r6, #0
    adds r6, #1
bp_mid:
    adds r6, #2
    adds r6, #4
    str r6, [r5, #A]
    movs r1, #0
    cmp r1, #0
    itte eq
    addeq r6, r6, #8
bp_it:
    addeq r6, r6, #16
    addne r6, r6, #32
    str r6, [r5, #B]
    cpsid i
    movs r1, #200
    str r1, [r4, #ALARM]
    wfi
bp_wake:
    adds r6, r6, #64
    str r6, [r5, #C]
    cpsie i
bp_ret:
    adds r6, r6, #128
    str r6, [r5, #D]
bp_loop:
    ldr r0, [r5, #LOOPS]
    adds r0, #1
    str r0, [r5, #LOOPS]
    b bp_loop

    @ bp_guest_test (breakpoints.rs): the guest arms FPB comparator 0 at bp_guest_at itself (the debugger set
    @ C_DEBUGEN), so the next run stops before it; after the halt it disables the FPB (KEY, ENABLE clear) and runs
    @ through bp_guest_at once more. A counts the passes (2 once both ran).
    .thumb_func
bp_guest_test:
    ldr r5, =SRAM
    ldr r4, =FP_COMP0
    ldr r0, =bp_guest_at
    movs r1, #1
    orrs r0, r1
    str r0, [r4]
    ldr r4, =FP_CTRL
    movs r1, #3
    str r1, [r4]
    movs r6, #0
bp_guest_at:
    adds r6, #1
    str r6, [r5, #A]
    cmp r6, #2
    bge bp_guest_loop
    movs r1, #2
    str r1, [r4]
    b bp_guest_at
bp_guest_loop:
    ldr r0, [r5, #LOOPS]
    adds r0, #1
    str r0, [r5, #LOOPS]
    b bp_guest_loop

    .ltorg

    @ block_copy_test: enables IRQ 2, then starts block after block on the block copier (1 KiB from SRAM + 0xD000
    @ to SRAM + 0xE000) and sleeps until its handler saw the block's end: the end of every block clears the copier's
    @ grants (a flip), then the exception stacks on the stack page (SRAM + 0xF000) next to the copy's pages. After
    @ each block it stores to the 12 SRAM pages from SRAM + 0x1000, so each flip makes them slow again.
    .thumb_func
block_copy_test:
    ldr r0, =ISER0
    movs r1, #4
    str r1, [r0]
    ldr r4, =BLOCKCP
    ldr r5, =SRAM
    ldr r1, =SRAM + 0xD000
    str r1, [r4, #BC_SRC]
    ldr r1, =SRAM + 0xE000
    str r1, [r4, #BC_DST]
block_next:
    movs r1, #0
    str r1, [r5, #F]
    mov r1, #1024
    str r1, [r4, #BC_LEN]
1:  wfi
    ldr r1, [r5, #F]
    cmp r1, #0
    beq 1b
    ldr r1, =SRAM + 0x1000
    movs r2, #12
2:  str r2, [r1]
    add r1, r1, #0x1000
    subs r2, #1
    bne 2b
    ldr r1, [r5, #LOOPS]
    adds r1, #1
    str r1, [r5, #LOOPS]
    b block_next

    .thumb_func
block_irq:
    ldr r0, =BLOCKCP
    str r0, [r0, #BC_ACK]
    ldr r0, =SRAM
    movs r1, #1
    str r1, [r0, #F]
    bx lr

    .ltorg
