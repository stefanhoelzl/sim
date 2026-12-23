@ What every program shares: the vector table at the code window's start, the handler of an unexpected exception, the
@ registers' names, and the macros (tests/vectors/README.md, "The programs"). A program includes this file first.
@
@ R10 is the log's pointer into the data window and R11 the System Control Space's base, from the start state; no entry
@ stacks them, and only a macro names them. A macro uses R2 and R3 alone, which an entry stacks, and changes no flag but
@ in LOGFRAME. A value goes through MOVW and MOVT, so no program has a literal pool.
    .syntax unified
    .cpu cortex-m33
    .thumb

@ The built registers, as offsets from R11.
    .equ SYST_CSR, 0x010
    .equ SYST_RVR, 0x014
    .equ SYST_CVR, 0x018
    .equ NVIC_ISER0, 0x100
    .equ NVIC_ISER1, 0x104
    .equ NVIC_ISER2, 0x108
    .equ NVIC_ISER3, 0x10C
    .equ NVIC_ICER0, 0x180
    .equ NVIC_ICER1, 0x184
    .equ NVIC_ICER2, 0x188
    .equ NVIC_ICER3, 0x18C
    .equ NVIC_ISPR0, 0x200
    .equ NVIC_ISPR1, 0x204
    .equ NVIC_ISPR2, 0x208
    .equ NVIC_ISPR3, 0x20C
    .equ NVIC_ICPR0, 0x280
    .equ NVIC_ICPR1, 0x284
    .equ NVIC_ICPR2, 0x288
    .equ NVIC_ICPR3, 0x28C
    .equ NVIC_IPR0, 0x400
    .equ NVIC_IPR1, 0x404
    .equ NVIC_IPR2, 0x408
    .equ NVIC_IPR3, 0x40C
    .equ NVIC_IPR4, 0x410
    .equ NVIC_IPR5, 0x414
    .equ NVIC_IPR6, 0x418
    .equ NVIC_IPR7, 0x41C
    .equ NVIC_IPR8, 0x420
    .equ NVIC_IPR9, 0x424
    .equ NVIC_IPR10, 0x428
    .equ NVIC_IPR11, 0x42C
    .equ NVIC_IPR12, 0x430
    .equ NVIC_IPR13, 0x434
    .equ NVIC_IPR14, 0x438
    .equ NVIC_IPR15, 0x43C
    .equ NVIC_IPR16, 0x440
    .equ NVIC_IPR17, 0x444
    .equ NVIC_IPR18, 0x448
    .equ NVIC_IPR19, 0x44C
    .equ NVIC_IPR20, 0x450
    .equ NVIC_IPR21, 0x454
    .equ NVIC_IPR22, 0x458
    .equ NVIC_IPR23, 0x45C
    .equ NVIC_IPR24, 0x460
    .equ NVIC_IPR25, 0x464
    .equ NVIC_IPR26, 0x468
    .equ NVIC_IPR27, 0x46C
    .equ NVIC_IPR28, 0x470
    .equ NVIC_IPR29, 0x474
    .equ NVIC_IPR30, 0x478
    .equ NVIC_IPR31, 0x47C
    .equ ICSR, 0xD04
    .equ SHPR1, 0xD18
    .equ SHPR2, 0xD1C
    .equ SHPR3, 0xD20

@ TIM6's DIER, whose bit 0 is the line of interrupt 49: its update flag is set before every program.
    .equ LINE_REGISTER, 0x4000100C
@ The stack window, where both stack pointers stay, and a counter in the data window, away from the log.
    .equ STACK_WINDOW, 0x2001B000
    .equ COUNTER, 0x2001A000

@ The entry of the program.
    .macro PROGRAM
    .global start
    .thumb_func
start:
    .endm

@ The head of the handler `name`, one of link.ld's: its Thumb bit and its label.
    .macro HANDLER name
    .global \name
    .thumb_func
\name:
    .endm

@ The program's end at BKPT `number`.
    .macro END number
    bkpt #\number
    .endm

@ Sets the register `reg` to `value`.
    .macro VALUE reg, value
    movw \reg, #(\value) & 0xFFFF
    movt \reg, #((\value) >> 16) & 0xFFFF
    .endm

@ Logs the register `reg`: one store with its increment, so that a log's word that a handler preempts stays whole.
    .macro LOG reg
    str \reg, [r10], #4
    .endm

@ Logs the number `value`, 16 bits: a mark.
    .macro MARK value
    movw r3, #\value
    LOG r3
    .endm

@ Logs the built register `name`.
    .macro LOGREG name
    LOAD r2, \name
    LOG r2
    .endm

@ Loads the built register `name` into `reg`.
    .macro LOAD reg, name
    ldr \reg, [r11, #\name]
    .endm

@ Writes `value` to the built register `name`; its effects are there for the next instruction [DDI0553 rB.z §B8.3 p.268].
    .macro STORE name, value
    VALUE r2, \value
    str r2, [r11, #\name]
    dsb
    isb
    .endm

@ Drives the line of interrupt 49 to `level`, 0 or 1; the read back, the DSB, and the ISB make its order exact.
    .macro LINE level
    VALUE r3, LINE_REGISTER
    movw r2, #\level
    str r2, [r3]
    ldr r2, [r3]
    dsb
    isb
    .endm

@ CPSIE of `flags`, i or f, seen by the next instruction [DDI0553 rB.z §B3.32 p.145].
    .macro UNMASK flags
    cpsie \flags
    isb
    .endm

@ Writes `value` to the mask register `mask`, or to CONTROL, seen by the next instruction [DDI0553 rB.z §B3.4 p.73].
    .macro SPECIAL name, value
    movw r2, #\value
    msr \name, r2
    isb
    .endm

@ Sets the stack pointer `sp`, msp or psp, to `offset` in the stack window.
    .macro STACK sp, offset
    VALUE r2, STACK_WINDOW + \offset
    msr \sp, r2
    .endm

@ Sets the process stack pointer to the address of the built register `name`, outside the stack window.
    .macro PSP_AT name
    add r2, r11, #\name
    msr psp, r2
    .endm

@ In a handler, logs the frame of its entry on the stack that LR names: R0 to R3, R12, LR, and the xPSR; not the return
@ address, which the M33 and sim stack differently for an asynchronous exception.
    .macro LOGFRAME
    tst lr, #4
    ite eq
    mrseq r3, msp
    mrsne r3, psp
    .irp offset, 0, 4, 8, 12, 16, 20, 28
    ldr r2, [r3, #\offset]
    LOG r2
    .endr
    .endm

@ Adds 1 to the counter; `reg` holds the sum.
    .macro COUNT reg
    VALUE r3, COUNTER
    ldr \reg, [r3]
    add \reg, \reg, #1
    str \reg, [r3]
    .endm

@ Loads the counter into `reg`.
    .macro COUNTED reg
    VALUE r3, COUNTER
    ldr \reg, [r3]
    .endm

@ Clears the event register, which no debugger's write reaches: SEV sets it, and WFE clears a set one without a sleep.
    .macro CLEAR_EVENT
    sev
    wfe
    .endm

@ Stops SysTick on its processor clock, and clears its count with COUNTFLAG, then its pending bit.
    .macro STOP_TIMER
    STORE SYST_CSR, 1 << 2
    STORE SYST_CVR, 0
    STORE ICSR, 1 << 25
    .endm

@ The vector table: the main stack's top, the entry, and a handler for each exception, link.ld's default where the
@ program has none; 126 interrupts.
    .section .text
    .global table
table:
    .word 0x2001D000, start
    .word h_nmi, h_hardfault, h_memmanage, h_busfault, h_usagefault
    .word unexpected, unexpected, unexpected, unexpected
    .word h_svcall, h_debugmonitor, unexpected, h_pendsv, h_systick
    .altmacro
    .macro INTERRUPT_VECTOR number
    .word h_irq\number
    .endm
    .set interrupt, 0
    .rept 126
    INTERRUPT_VECTOR %interrupt
    .set interrupt, interrupt + 1
    .endr
    .noaltmacro

@ An exception that the program doesn't expect: its number in the log, and the end at a BKPT of its own. It reads no fault
@ status, whose registers aren't built.
    HANDLER unexpected
    mrs r3, ipsr
    LOG r3
    END 0xEE
