use super::*;
use crate::format::{Exclusive, SPSEL, XPSR_T};
use crate::toy::Toy;

fn initial(exclusive: Option<Exclusive>) -> State {
    let mut regs = [0; 16];
    regs[13] = 0x1030_0400;
    State {
        regs,
        xpsr: XPSR_T,
        msp: 0x1030_0800,
        psp: 0x1030_0400,
        primask: 1,
        faultmask: 1,
        basepri: 0x40,
        control: SPSEL | 1,
        mem: vec![],
        exclusive,
    }
}

/// The halfwords of `code`, in memory order.
fn halfwords(code: &[u8]) -> Vec<u16> {
    code.chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect()
}

/// The encodings were checked with the pinned `arm-none-eabi-as` (`MSR <spec_reg>, Rn`: `F38n 88ss`, `SYSm` `ss`
/// [DDI0553 rB.z §C2.4.126]; the `SYSm` values [DDI0553 rB.z §C2.4.125]).
#[test]
fn the_prelude_sets_the_event_register_clears_the_limits_sets_the_stack_pointers_the_masks_control_last_then_the_monitor()
 {
    let p = Prelude::of(&initial(None));
    assert_eq!(
        halfwords(&p.code),
        [
            0xBF40, // SEV
            0xF387, 0x880A, // MSR MSPLIM, r7
            0xF387, 0x880B, // MSR PSPLIM, r7
            0xF381, 0x8808, // MSR MSP, r1
            0xF382, 0x8809, // MSR PSP, r2
            0xF383, 0x8810, // MSR PRIMASK, r3
            0xF384, 0x8811, // MSR BASEPRI, r4
            0xF385, 0x8813, // MSR FAULTMASK, r5
            0xF386, 0x8814, // MSR CONTROL, r6
            0xF3BF, 0x8F2F, // CLREX
        ]
    );
    assert_eq!(p.regs, [0, 0x1030_0800, 0x1030_0400, 1, 0x40, 1, 3, 0]);
    assert_eq!(p.end(), layout::PRELUDE + 38);
}

#[test]
fn a_set_monitor_is_a_load_exclusive_of_its_size_from_its_address() {
    for (size, hw) in [
        (4, [0xE850, 0x0F00]),
        (2, [0xE8D0, 0x0F5F]),
        (1, [0xE8D0, 0x0F4F]),
    ] {
        let p = Prelude::of(&initial(Some(Exclusive {
            addr: 0x1020_0010,
            size,
        })));
        assert_eq!(halfwords(&p.code)[17..], hw, "LDREX of {size}");
        assert_eq!(p.regs[0], 0x1020_0010);
    }
}

#[test]
fn an_io_error_is_an_oracle_io_error() {
    let e: OracleError = std::io::Error::other("boom").into();
    assert_eq!(e, OracleError::Io("boom".into()));
    assert_eq!(e.to_string(), "oracle I/O: boom");
}

/// An oracle that traces its accesses gives those of its last step; one that doesn't, none.
#[test]
fn an_oracle_gives_the_accesses_it_traces() {
    struct Silent;
    impl Oracle for Silent {
        fn name(&self) -> &'static str {
            "silent"
        }
        fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError> {
            Toy::new("t").step(initial, insn)
        }
    }
    let mut state = initial(None);
    state.regs[0] = layout::DATA;
    let mut toy = Toy::new("a");
    assert_eq!(toy.accesses(), []);
    assert!(toy.step(&state, Insn::Narrow(0xbf00)).is_ok());
    let read = Access {
        addr: layout::DATA,
        size: 4,
        write: false,
    };
    assert_eq!(toy.accesses(), [read]);
    let mut silent = Silent;
    assert!(silent.step(&state, Insn::Narrow(0xbf00)).is_ok());
    assert_eq!((silent.name(), silent.accesses()), ("silent", &[][..]));
}

/// The regions of a pc: 0x1010 bytes below it rounded down to 4 and 0x2030 bytes from there, within the code
/// window; the data window; the stack window.
#[test]
fn the_regions_of_a_pc_lie_in_the_windows() {
    let code_end = layout::CODE + layout::CODE_SIZE;
    let windows = [
        (layout::DATA, layout::DATA + layout::DATA_SIZE),
        (layout::STACK, layout::STACK_TOP),
    ];
    let pc = layout::CODE + 0xA5AE;
    let [code, data, stack] = regions(pc);
    assert_eq!(code, (layout::CODE + 0x959C, layout::CODE + 0xB5CC));
    assert_eq!([data, stack], windows);
    assert_eq!(
        regions(layout::CODE + 2)[0],
        (layout::CODE, layout::CODE + 0x1020)
    );
    assert_eq!(regions(code_end - 2)[0], (code_end - 0x1014, code_end));
    assert_eq!(regions(0x10)[0], (layout::CODE, layout::CODE));
}

/// A case's error names it, but a stop.
#[test]
fn an_error_of_a_case_names_it() {
    let id = "T1 00";
    for (e, named) in [
        (
            OracleError::Io("x".into()),
            OracleError::Io("T1 00: x".into()),
        ),
        (
            OracleError::Protocol("x".into()),
            OracleError::Protocol("T1 00: x".into()),
        ),
        (
            OracleError::Engine("x".into()),
            OracleError::Engine("T1 00: x".into()),
        ),
        (OracleError::Stopped, OracleError::Stopped),
    ] {
        assert_eq!(e.of_case(id), named);
    }
}

/// MOVW R8 (MOV T3), MOVT R8, and BXNS R8 to the Non-secure part, its bit 0 clear: checked with the pinned
/// `arm-none-eabi-as` [DDI0553 rB.z §C2.4.119, §C2.4.122, §C2.4.29].
#[test]
fn the_secure_part_enters_non_secure_state_at_the_non_secure_part() {
    assert_eq!(layout::PRELUDE, 0x1800);
    assert_eq!(
        halfwords(&prelude_secure()),
        [
            0xF641, 0x0800, // MOVW r8, #0x1800
            0xF2C0, 0x0800, // MOVT r8, #0
            0x4744, // BXNS r8
        ]
    );
}

/// The windows and the oracles' areas: the windows in RAM of both the AN521 and the STM32U585, the stack after the
/// data; the Secure area's first 4 KiB of SSRAM0's Secure alias, the Non-secure area the next 4 KiB of its
/// Non-secure alias.
#[test]
fn the_layout_keeps_the_windows_and_the_oracles_areas_apart() {
    assert_eq!((layout::CODE, layout::CODE_SIZE), (0x2000_0000, 128 << 10));
    assert_eq!((layout::DATA, layout::DATA_SIZE), (0x2800_0000, 12 << 10));
    assert_eq!(
        (layout::STACK, layout::STACK_TOP),
        (layout::DATA + layout::DATA_SIZE, 0x2800_4000)
    );
    for secure in [
        layout::VECTOR_TABLE,
        layout::HANDLERS,
        layout::PRELUDE_SECURE,
    ] {
        assert!((0x1000_0000..0x1000_1000).contains(&secure), "{secure:#x}");
    }
    let non_secure = layout::NON_SECURE..layout::NON_SECURE + layout::NON_SECURE_SIZE;
    for at in [
        layout::VECTOR_TABLE_NS,
        layout::HANDLERS_NS,
        layout::PRELUDE,
    ] {
        assert!(non_secure.contains(&at), "{at:#x}");
    }
    assert_eq!(non_secure, 0x1000..0x2000);
}
