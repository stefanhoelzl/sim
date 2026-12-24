@ ICSR by each unprivileged form in privileged Thread mode; no claim but its end.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, ICSR, 0, 0x14000000
    READ_UNPRIVILEGED ldrt, ICSR, 0
    READ_UNPRIVILEGED ldrht, ICSR, 2
    READ_UNPRIVILEGED ldrsht, ICSR, 2
    READ_UNPRIVILEGED ldrbt, ICSR, 3
    READ_UNPRIVILEGED ldrsbt, ICSR, 3
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE_UNPRIVILEGED strt, ICSR, 0, 0x14000000
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE_UNPRIVILEGED strht, ICSR, 2, 0x1400
    LOGREG ICSR
    WRITE str.w, ICSR, 0, 0xA000000
    WRITE_UNPRIVILEGED strbt, ICSR, 3, 0x14
    LOGREG ICSR
    END 0
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr
