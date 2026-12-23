@ The rule for a line [DDI0553 rB.z §B12.2 p.294], clause by clause, with RAISE, LOWER, WORD (the register's byte offset),
@ BIT, SETUP, and LABEL (the handler's) of the file that includes it. The mark before each value names its clause.
start:
    SETUP
    MARK 0x10                       @ the line low, the interrupt disabled: 0
    LOGREG ISPR + WORD
    RAISE
    MARK 0x11                       @ high, inactive, disabled: pends
    LOGREG ISPR + WORD
    SET ICPR + WORD, BIT
    MARK 0x12                       @ a clear while it is high and inactive: still pending
    LOGREG ISPR + WORD
    LOWER
    MARK 0x13                       @ low again: the pending state stays
    LOGREG ISPR + WORD
    SET ICPR + WORD, BIT
    MARK 0x14                       @ a clear while it is low: 0
    LOGREG ISPR + WORD
    RAISE
    LOWER
    MARK 0x15                       @ a pulse, disabled: pends
    LOGREG ISPR + WORD
    SET ICPR + WORD, BIT
    movs r7, #0
    mov r9, r7
    SET ISER + WORD, BIT
    MARK 0x20
    RAISE                           @ taken: entry 1, and entry 2 of the line that entry 1 left high
    MARK 0x21
    RAISE                           @ taken: entry 3, and entry 4 of the pulse inside entry 3
    MARK 0x22
    LOGREG ISPR + WORD
    LOGREG IABR + WORD
    bkpt #0
    LABEL
    add.w r9, r9, #1
    str r9, [r10], #4
    LOGREG ISPR + WORD              @ the entry cleared it, the line high: 0
    cmp r9, #1
    beq 1f
    cmp r9, #3
    beq 3f
    LOWER                           @ entries 2 and 4
    bx lr
1:  LOWER
    MARK 0x31                       @ a fall while active: 0
    LOGREG ISPR + WORD
    RAISE
    MARK 0x32                       @ a rise while active: pends
    LOGREG ISPR + WORD
    SET ICPR + WORD, BIT
    MARK 0x33                       @ a clear while it is high and active: 0
    LOGREG ISPR + WORD
    bx lr                           @ the return samples the high line
3:  LOWER
    RAISE
    LOWER
    MARK 0x34                       @ a pulse while active: pending, the line low
    LOGREG ISPR + WORD
    bx lr
