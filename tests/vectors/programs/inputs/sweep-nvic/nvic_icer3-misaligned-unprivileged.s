@ NVIC_ICER3: a load and a store of each width at each place that the width doesn't divide, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    READ ldr.w, NVIC_ICER3, 1
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    WRITE str.w, NVIC_ICER3, 1, 0xB796A5
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    READ ldr.w, NVIC_ICER3, 2
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    WRITE str.w, NVIC_ICER3, 2, 0xB796
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    READ ldr.w, NVIC_ICER3, 3
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    WRITE str.w, NVIC_ICER3, 3, 0xB7
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    READ ldrh.w, NVIC_ICER3, 1
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    WRITE strh.w, NVIC_ICER3, 1, 0x96A5
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    READ ldrh.w, NVIC_ICER3, 3
    svc #0
    LOGREG NVIC_ICER3
    WRITE str.w, NVIC_ICER3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISER3, 0, 0xF3E2D1C
    SPECIAL control, 1
    WRITE strh.w, NVIC_ICER3, 3, 0xB7
    svc #0
    LOGREG NVIC_ICER3
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
