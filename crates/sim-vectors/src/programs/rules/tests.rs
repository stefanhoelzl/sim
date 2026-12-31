//! The rules of a program's text: a text that keeps them, and one that breaks each.

use super::*;

/// A program of the lines `body` between its head and its end.
fn program(body: &str) -> String {
    format!(".include \"common.inc\"\nPROGRAM\n{body}\nEND 0\n")
}

/// Fails unless the program with `body` is refused with `why`.
fn refused(body: &str, why: &str) {
    let e = check(&program(body)).expect_err(body);
    assert!(e.contains(why), "{body}: {e}");
}

/// Every line of the list, in a program that keeps the rules, with the blocks it names.
#[test]
fn a_program_of_every_line_keeps_the_rules() {
    let text = "@ a comment\n    .include \"common.inc\"\n\n  PROGRAM\nCLEAR_EVENT @ first\n\
        VALUE lr, 0x10 | 1 << 4\nVALUE r12, 1\nLOG lr\nMARK 1\nLOGREG NVIC_IPR31\nLOAD r9, SYST_CVR\n\
        STORE ICSR, 1 << 28 | 1 << 26\nSTORE SYST_CSR, 7\nLINE 1\nUNMASK f\nSPECIAL basepri, 0x40\n\
        STACK psp, 0x1804\nLOGFRAME\nCOUNT r2\nCOUNTED r0\nmovw r4, #0\nmvn r4, r4\n1:  adds r0, r0, #1\n\
        2:\nsubs r0, r0, #1\ncmp r0, #0x10\ntst r1, #1\nb 2f\nbeq 1b\nbne 1b\nsvc #0\nudf #1\nsev\nwfe\nwfi\n\
        cpsid i\nmrs r2, ipsr\nmsr apsr_nzcvq, r4\nSTOP_TIMER\nEND 0\nHANDLER h_irq125\nHANDLER h_pendsv\nbx lr\n";
    let facts = check(text).expect("the program keeps the rules");
    // The FPU's lines are `fp.inc`'s programs' alone.
    let all = Need::ALL.into_iter().filter(|n| *n != Need::Fp);
    assert_eq!(facts.needs, all.collect());
    assert!(!facts.leaves_stack);
}

/// The blocks are those that the text names; `PSP_AT` leaves the stack window.
#[test]
fn the_facts_are_the_texts() {
    for (body, needs) in [
        ("MARK 1", &[][..]),
        ("LOGREG SHPR2", &[Need::Scb]),
        ("STORE NVIC_ICER3, 1", &[Need::Nvic]),
        ("LOGREG SYST_RVR", &[Need::Systick]),
        ("LINE 0", &[Need::Line]),
        ("wfi", &[Need::Sleep]),
        ("sev", &[Need::Sleep]),
        ("STOP_TIMER", &[Need::Scb, Need::Systick]),
    ] {
        let facts = check(&program(body)).expect(body);
        assert_eq!(facts.needs, needs.iter().copied().collect(), "{body}");
    }
    let facts = check(&program("PSP_AT NVIC_IPR16")).expect("the macro is listed");
    assert!(facts.leaves_stack);
}

/// The log: no line names R10 or R11 by any of their names, in a range, or by a name of the file's own.
#[test]
fn a_line_that_names_the_logs_registers_is_refused() {
    for operand in [
        "r10", "r11", "sl", "fp", "R10", "sp", "r13", "pc", "r15", "r01",
    ] {
        refused(&format!("movw {operand}, #1"), "isn't Register");
        refused(&format!("LOG {operand}"), "isn't RegisterOrLr");
    }
    for line in ["push {r8-r12}", "log .req r10", "stmia r0!, {r1}"] {
        refused(line, "not a line of a program");
    }
}

/// The stacks: a stack pointer moves by `STACK` alone, to a multiple of 4 in the window with room for frames.
#[test]
fn a_stack_outside_its_window_is_refused() {
    for line in ["push r0", "msr msp, r0", "mov sp, r0", "sub sp, sp, #8"] {
        let e = check(&program(line)).expect_err(line);
        assert!(e.starts_with("line 3: "), "{line}: {e}");
    }
    for offset in ["0", "0x3FC", "0x2004", "0x802", "x"] {
        refused(&format!("STACK psp, {offset}"), "isn't StackOffset");
    }
    refused("STACK sp, 0x800", "isn't One");
}

/// The barriers: an instruction that needs one stands in a macro alone.
#[test]
fn an_access_or_a_mask_without_its_macro_is_refused() {
    for line in [
        "str r2, [r11, #0xD04]",
        "ldr r2, [r0]",
        "strb r0, [r1]",
        "cpsie i",
        "CPSIE i",
        "dsb",
        "isb",
        "store ICSR, 1",
    ] {
        refused(line, "not a line of a program");
    }
    refused("msr primask, r0", "isn't One");
    refused("msr control, r0", "isn't One");
}

/// The registers: the table's by their names alone, and no number of an address of the private peripheral bus.
#[test]
fn a_register_that_isnt_built_is_refused() {
    for name in [
        "NVIC_IABR0",
        "CFSR",
        "SHCSR",
        "VTOR",
        "AIRCR",
        "NVIC_ISER4",
        "NVIC_IPR32",
        "NVIC_ISER",
        "icsr",
        "0xD04",
        "ICSR + 8",
    ] {
        refused(&format!("LOGREG {name}"), "isn't Built");
        refused(&format!("STORE {name}, 1"), "isn't Built");
    }
    for number in [
        "0xE0000000",
        "0xE000ED0C",
        "3758157068",
        "0x70000000 << 1",
        "0xD0000000 | 0x20000000",
        "1 << 32",
        "1 << 64",
        "x << 1",
        "1 << x",
        "-1",
        "ICSR",
        "",
        "1 + 1",
    ] {
        refused(&format!("VALUE r0, {number}"), "isn't Value");
    }
    refused("STORE ICSR, 1 << 31", "an NMI bit");
    refused("STORE ICSR, 1 << 30 | 1", "an NMI bit");
    refused("SPECIAL control, 7", "a CONTROL above 3");
    assert!(check(&program("SPECIAL control, 3")).is_ok());
}

/// The handlers: a head by its macro, with a name of `link.ld`.
#[test]
fn a_handler_without_a_name_of_the_table_is_refused() {
    for name in ["h_irq126", "h_irq011", "h_svc", "pendsv", "h_reset"] {
        refused(&format!("HANDLER {name}"), "isn't Handler");
    }
    for line in ["h_pendsv:", ".thumb_func", "10: MARK 1", "bx r0x"] {
        assert!(check(&program(line)).is_err(), "{line}");
    }
}

/// No cycles: a program that writes `SYST_CSR` stops the timer right before each end, with CLKSOURCE kept.
#[test]
fn a_timer_that_runs_at_an_end_is_refused() {
    refused("STORE SYST_CSR, 5\nMARK 1", "STOP_TIMER doesn't stop");
    refused(
        "STORE SYST_CSR, 5\nSTOP_TIMER\nEND 1\nMARK 1",
        "STOP_TIMER doesn't stop",
    );
    refused("STORE SYST_CSR, 3\nSTOP_TIMER", "CLKSOURCE 0");
    assert!(check(&program("STORE SYST_CSR, 5\nSTOP_TIMER")).is_ok());
}

/// The event register: a program with a WFE clears it first.
#[test]
fn a_wfe_without_a_cleared_event_is_refused() {
    refused("wfe", "without CLEAR_EVENT");
    refused("MARK 1\nCLEAR_EVENT\nwfe", "without CLEAR_EVENT");
    assert!(check(&program("CLEAR_EVENT\nMARK 1\nwfe")).is_ok());
}

/// A directive, a macro, data, a constant, or an instruction of the file's own is refused with its line.
#[test]
fn a_line_that_isnt_known_is_refused() {
    for line in [
        ".macro MINE",
        ".word 0xE000ED0C",
        ".inst 0xBF30",
        ".equ X, 1",
        "X = 1",
        ".ltorg",
        "ldr r0, =1",
        "add r0, r0, #1",
        "nop",
        "/* MARK 1 */",
        "MARK 1; cpsie i",
    ] {
        let e = check(&program(line)).expect_err(line);
        assert!(e.starts_with("line 3: "), "{line}: {e}");
    }
    refused("MARK", "not 1 operands");
    refused("MARK 1, 2", "not 1 operands");
    refused("wfi 1", "not 0 operands");
    refused(".include \"other.inc\"", "isn't One");
}

/// A program starts with the shared file and its entry, once each, and has an end.
#[test]
fn a_program_without_its_head_or_its_end_is_refused() {
    let head = "not the shared file, then PROGRAM";
    refused("PROGRAM", head);
    refused(".include \"common.inc\"", head);
    for text in ["", "PROGRAM\nEND 0", ".include \"common.inc\"\nEND 0"] {
        assert!(check(text).expect_err(text).contains(head), "{text}");
    }
    let e = check(".include \"common.inc\"\nPROGRAM\nMARK 1");
    assert_eq!(e, Err("no END".into()));
}
