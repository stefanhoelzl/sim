@ The clear registers take both back: interrupt 11, pended and then cleared by NVIC_ICPR0, isn't taken once enabled; and
@ pended under PRIMASK, then disabled by NVIC_ICER0, it isn't taken once PRIMASK is 0, and stays pending.
    .include "common.inc"
    PROGRAM
    STORE NVIC_ISPR0, 1 << 11
    LOGREG NVIC_ICPR0
    STORE NVIC_ICPR0, 1 << 11
    LOGREG NVIC_ISPR0
    STORE NVIC_ISER0, 1 << 11
    MARK 1
    cpsid i
    STORE NVIC_ISPR0, 1 << 11
    LOGREG NVIC_ICER0
    STORE NVIC_ICER0, 1 << 11
    LOGREG NVIC_ISER0
    UNMASK i
    MARK 2
    LOGREG NVIC_ISPR0
    END 0
