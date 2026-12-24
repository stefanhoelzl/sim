@ NVIC_ISPR3: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    READ ldr.w, NVIC_ISPR3, 1
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    WRITE str.w, NVIC_ISPR3, 1, 0xB796A5
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    READ ldr.w, NVIC_ISPR3, 2
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    WRITE str.w, NVIC_ISPR3, 2, 0xB796
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    READ ldr.w, NVIC_ISPR3, 3
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    WRITE str.w, NVIC_ISPR3, 3, 0xB7
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    READ ldrh.w, NVIC_ISPR3, 1
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    WRITE strh.w, NVIC_ISPR3, 1, 0x96A5
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    READ ldrh.w, NVIC_ISPR3, 3
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0xFFFFFFFF
    WRITE str.w, NVIC_ISPR3, 0, 0xF3E2D1C
    WRITE strh.w, NVIC_ISPR3, 3, 0xB7
    LOGREG NVIC_ISPR3
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
