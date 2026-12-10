//! The rows past an encoding's plan: per field a row of each value class DDI0553 rB.z makes UNPREDICTABLE, a condition
//! that joins fields the later field's; the cases only an IT block makes UNPREDICTABLE; the should-be fields at their
//! other values; and the misaligned store-exclusives with the monitor set (specs/planned/hw-oracle/item4.md). The
//! expected classes are the manual's, not the decoder's that picks the rows.

use std::collections::BTreeSet;

use sim_isa_armv8m::__private::Verdict;

use crate::cases::{Left, Position, foreign, stands_by, unpredictable_by, verdict_at};
use crate::format::{Exclusive, Insn};
use crate::inputs::Rows;
use crate::plan::case::MIDDLE;
use crate::plan::typed::at;
use crate::plan::{Forbidden, Plan, Prepared, Row};

/// The rows past the plan of `instruction`'s `encoding`, with their cases.
fn past(instruction: &str, encoding: &str) -> Vec<(Row, Prepared)> {
    Rows::unpredictable(&Plan::new(at(instruction, encoding)))
}

/// The row `name` of `rows`.
fn row<'r>(rows: &'r [(Row, Prepared)], name: &str) -> &'r (Row, Prepared) {
    let names: Vec<&str> = rows.iter().map(|(r, _)| r.name.as_str()).collect();
    let found = rows.iter().find(|(r, _)| r.name == name);
    found.unwrap_or_else(|| panic!("no row {name} among {names:?}"))
}

/// The names of `rows` that begin with `prefix` and aren't the same last in an IT block.
fn names(rows: &[(Row, Prepared)], prefix: &str) -> BTreeSet<String> {
    let names = rows.iter().map(|(r, _)| r.name.clone());
    names
        .filter(|n| n.starts_with(prefix) && !n.ends_with("-it"))
        .collect()
}

/// The bits `hi..=lo` of `insn`'s word (`hw1:hw2`).
fn bits(insn: Insn, (hi, lo): (u32, u32)) -> u32 {
    insn.word() >> lo & (u32::MAX >> (31 - (hi - lo)))
}

/// The values the manual lists, a pattern of `0`, `1`, and `x` each.
fn expand(patterns: &[&str]) -> BTreeSet<u32> {
    let fits = |p: &str, v: u32| {
        let mut bits = p.chars().rev().enumerate();
        bits.all(|(i, c)| c == 'x' || u32::from(c == '1') == v >> i & 1)
    };
    let values = (0..256).filter(|&v| patterns.iter().any(|p| fits(p, v)));
    values.collect()
}

/// The special registers MRS and MSR name in Non-secure state without the PACBTI extension [DDI0553 rB.z §C2.4.125
/// p.755]: the views of the xPSR, MSP, PSP, their limits, PRIMASK, BASEPRI, `BASEPRI_MAX`, FAULTMASK, CONTROL.
const REGISTERS: [u32; 16] = [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20];

/// The `SYSm` values the manual makes UNPREDICTABLE [DDI0553 rB.z §C2.4.125 p.756].
const RESERVED: [&str; 19] = [
    "00000100", "000011xx", "00010101", "0001011x", "00011xxx", "00101xxx", "0011xxxx", "01xxxxxx",
    "10000xxx", "100011xx", "10010010", "10010101", "1001011x", "10011001", "1001101x", "100111xx",
    "10101xxx", "1011xxxx", "11xxxxxx",
];

/// The `SYSm` values of the `unpredictable-SYSm-` rows of `rows`, each word's `SYSm` its name's.
fn sysm_rows(rows: &[(Row, Prepared)]) -> BTreeSet<u32> {
    let sysm = rows.iter().filter_map(|(r, _)| {
        let name = r.name.strip_prefix("unpredictable-SYSm-")?;
        let v = u32::from_str_radix(name.strip_suffix("-it").unwrap_or(name), 16).ok()?;
        assert_eq!(bits(r.word, (7, 0)), v, "{}", r.name);
        Some(v)
    });
    sysm.collect()
}

/// MRS: a row of each `SYSm` but the registers of the PE's state, those the manual makes UNPREDICTABLE among them, and of
/// Rd 13 and 15 (`d IN {13,15}`) [DDI0553 rB.z §C2.4.125 p.755-756].
#[test]
fn mrs_has_a_row_of_each_sysm_but_a_register_and_of_rd_sp_and_pc() {
    let rows = past("MRS", "T1");
    let sysm = sysm_rows(&rows);
    let all: BTreeSet<u32> = (0..256).filter(|v| !REGISTERS.contains(v)).collect();
    assert_eq!(sysm, all);
    assert!(expand(&RESERVED).is_subset(&sysm));
    for (name, rd) in [("unpredictable-Rd-sp", 13), ("unpredictable-Rd-pc", 15)] {
        assert_eq!(bits(row(&rows, name).0.word, (11, 8)), rd, "{name}");
    }
    // A reserved SYSm's word has an Rd that may stand: the class is SYSm's own.
    let reserved = row(&rows, "unpredictable-SYSm-4").0.word;
    assert!(!matches!(bits(reserved, (11, 8)), 13 | 15));
}

/// MSR: mask 00, a `SYSm` above 3 with a mask other than 10 (the later field's, the condition joining them), each `SYSm` but
/// a register, and Rn 13 and 15 [DDI0553 rB.z §C2.4.126 p.760].
#[test]
fn msr_has_rows_of_mask_00_a_joined_mask_each_sysm_and_rn_sp_and_pc() {
    let rows = past("MSR (register)", "T1");
    let mask = |r: &Row| bits(r.word, (11, 10));
    assert_eq!(mask(&row(&rows, "unpredictable-mask-0").0), 0);
    for v in REGISTERS.iter().filter(|&&v| v > 3) {
        let (r, _) = row(&rows, &format!("unpredictable-SYSm-{v:x}"));
        assert_ne!(mask(r), 0b10, "{}", r.name);
    }
    let sysm = sysm_rows(&rows);
    assert!(expand(&RESERVED).is_subset(&sysm));
    assert!(REGISTERS.iter().all(|v| (*v <= 3) != sysm.contains(v)));
    for (name, rn) in [("unpredictable-Rn-sp", 13), ("unpredictable-Rn-pc", 15)] {
        assert_eq!(bits(row(&rows, name).0.word, (19, 16)), rn, "{name}");
    }
}

/// IT: firstcond 1111, and AL with a mask of other than one bit, the later field's; an IT in an IT block [DDI0553 rB.z
/// §C2.4.66 p.644].
#[test]
fn it_has_rows_of_firstcond_1111_al_with_more_than_one_mask_bit_and_an_it_in_a_block() {
    let rows = past("IT", "T1");
    assert_eq!(
        bits(row(&rows, "unpredictable-firstcond-f").0.word, (7, 4)),
        0xF
    );
    let masks: BTreeSet<String> = (1..16u32)
        .filter(|m| m.count_ones() != 1)
        .map(|m| format!("unpredictable-mask-{m:x}"))
        .collect();
    assert_eq!(names(&rows, "unpredictable-mask-"), masks);
    for m in &masks {
        assert_eq!(bits(row(&rows, m).0.word, (7, 4)), 0xE, "{m}");
    }
    assert!(names(&rows, "unpredictable-firstcond-e").is_empty());
    let nested = names(&rows, "it-");
    assert_eq!(
        nested,
        ["it-nested-it-run-1", "it-nested-it-skip-1"]
            .map(String::from)
            .into()
    );
}

/// CPS: I and F both 0, the later field's, and a CPS in an IT block [DDI0553 rB.z §C2.4.43 p.606].
#[test]
fn cps_has_rows_of_no_flag_and_in_an_it_block() {
    let rows = past("CPS", "T1");
    assert_eq!(bits(row(&rows, "unpredictable-F-0").0.word, (1, 0)), 0);
    assert!(names(&rows, "unpredictable-I-").is_empty());
    for name in ["it-cps-run-1", "it-cps-skip-1"] {
        assert_eq!(row(&rows, name).0.position, Position::Left(Left::One));
    }
}

/// STR (register) T2: Rt 15 and Rm 13 and 15; no Rn, whose 15 is UNDEFINED and 13 stands [DDI0553 rB.z §C2.4.225
/// p.914].
#[test]
fn a_register_restricted_store_has_rows_of_rt_pc_and_rm_sp_and_pc() {
    let rows = past("STR (register)", "T2");
    assert_eq!(bits(row(&rows, "unpredictable-Rt-pc").0.word, (15, 12)), 15);
    assert_eq!(bits(row(&rows, "unpredictable-Rm-sp").0.word, (3, 0)), 13);
    assert_eq!(bits(row(&rows, "unpredictable-Rm-pc").0.word, (3, 0)), 15);
    assert!(names(&rows, "unpredictable-Rn-").is_empty());
}

/// BFI: Rd 13 and 15, Rn 13, and msb below lsb, the later field's [DDI0553 rB.z §C2.4.22 p.573].
#[test]
fn a_bitfield_has_rows_of_its_registers_and_of_msb_below_lsb() {
    let rows = past("BFI", "T1");
    assert_eq!(bits(row(&rows, "unpredictable-Rd-sp").0.word, (11, 8)), 13);
    assert_eq!(bits(row(&rows, "unpredictable-Rd-pc").0.word, (11, 8)), 15);
    assert_eq!(bits(row(&rows, "unpredictable-Rn-sp").0.word, (19, 16)), 13);
    let msb = names(&rows, "unpredictable-msb-");
    assert!(!msb.is_empty());
    for name in &msb {
        let w = row(&rows, name).0.word;
        let lsb = bits(w, (14, 12)) << 2 | bits(w, (7, 6));
        assert!(bits(w, (4, 0)) < lsb, "{name}");
    }
    assert!(names(&rows, "unpredictable-lsb-").is_empty());
}

/// Conditions that join fields, each the later field's: STR (immediate) T4's Rt = Rn with writeback [DDI0553 rB.z
/// §C2.4.224 p.912], UMULL's `RdHi` = `RdLo` [DDI0553 rB.z §C2.4.269 p.983], whose `RdLo` has no other row than 13 and 15.
#[test]
fn a_joint_condition_is_the_later_fields() {
    let rows = past("STR (immediate)", "T4");
    for name in ["unpredictable-Rt-sameRn", "unpredictable-W-1"] {
        let w = row(&rows, name).0.word;
        assert_eq!(bits(w, (19, 16)), bits(w, (15, 12)), "{name}: Rn = Rt");
        assert_eq!(bits(w, (8, 8)), 1, "{name}: W");
    }
    let rows = past("UMULL", "T1");
    let w = row(&rows, "unpredictable-RdHi-sameRdLo").0.word;
    assert_eq!(bits(w, (11, 8)), bits(w, (15, 12)));
    let rdlo = ["unpredictable-RdLo-pc", "unpredictable-RdLo-sp"];
    assert_eq!(
        names(&rows, "unpredictable-RdLo-"),
        rdlo.map(String::from).into()
    );
}

/// The cases only an IT block makes UNPREDICTABLE, each where it first shows from the last of a block on, run and
/// skipped: B T1 and T3 in a block [DDI0553 rB.z §C2.4.19 p.565-566], CBZ [DDI0553 rB.z §C2.4.31 p.588], CSDB [DDI0553
/// rB.z §C2.4.44 p.608], an unshifted MOV (register) T2 [DDI0553 rB.z §C2.4.120 p.743], and ADD (register) T2's write
/// of the pc but last [DDI0553 rB.z §C2.4.7 p.542].
#[test]
fn the_cases_only_an_it_block_shows_have_their_rows() {
    let cases = [
        ("B", "T1", "conditional-branch", 1),
        ("B", "T3", "conditional-branch", 1),
        ("CBNZ, CBZ", "T1", "compare-branch", 1),
        ("CSDB", "T1", "barrier", 1),
        ("MOV (register)", "T2", "unshifted-mov", 1),
        ("ADD (register)", "T2", "pc-write", 2),
    ];
    for (instruction, encoding, case, left) in cases {
        let rows = past(instruction, encoding);
        for (run, executes) in [("run", true), ("skip", false)] {
            let name = format!("it-{case}-{run}-{left}");
            let (r, p) = row(&rows, &name);
            assert_eq!((r.executes, p.case.insn), (executes, r.word), "{name}");
            let Position::Left(l) = r.position else {
                panic!("{name} outside an IT block")
            };
            assert_eq!(l.count(), left, "{name}");
        }
    }
    // ADD (register) T2's Rd, DN:Rdn, the pc.
    let add = past("ADD (register)", "T2");
    let w = row(&add, "it-pc-write-run-2").0.word;
    assert_eq!(bits(w, (7, 7)) << 3 | bits(w, (2, 0)), 15);
}

/// The should-be fields at their other values and each bit of one of several flipped alone: NOP T2's `(1)(1)(1)(1)`,
/// `(0)`, `(0)` [DDI0553 rB.z §C2.4.130 p.770] and LDM T2's `(0)` at bit 13 [DDI0553 rB.z §C2.4.76 p.660], each in a
/// word that stands but for it.
#[test]
fn a_hint_and_ldm_have_their_should_be_bits_flipped() {
    let rows = past("NOP", "T2");
    let flips = [
        ("should-be-z1", 0xF << 16),
        ("should-be-z1-0", 1 << 16),
        ("should-be-z1-1", 1 << 17),
        ("should-be-z1-2", 1 << 18),
        ("should-be-z1-3", 1 << 19),
        ("should-be-z2", 1 << 13),
        ("should-be-z3", 1 << 11),
    ];
    assert_eq!(
        names(&rows, "should-be-"),
        flips.map(|(n, _)| n.to_string()).into()
    );
    for (name, flip) in flips {
        assert_eq!(row(&rows, name).0.word.word(), 0xF3AF_8000 ^ flip, "{name}");
    }
    let rows = past("LDM, LDMIA, LDMFD", "T2");
    let (r, _) = row(&rows, "should-be-z");
    assert_eq!(bits(r.word, (13, 13)), 1);
    let base = Insn::from_word(r.word.word() & !(1 << 13), true);
    assert!(
        stands_by(base, verdict_at(base, Position::Outside)),
        "{:?}",
        r.word
    );
}

/// The store-exclusives at an address their size doesn't divide, the monitor in Exclusive state at that address by a
/// byte's load-exclusive: STREX by 1, 2, and 3, STREXH by 1 and 3, STREXB none (capture-queue item 10) [DDI0553 rB.z
/// §C2.4.230 p.924].
#[test]
fn a_misaligned_store_exclusive_has_the_monitor_set_at_its_address() {
    for (instruction, offsets) in [
        ("STREX", &[1, 2, 3][..]),
        ("STREXH", &[1, 3]),
        ("STREXB", &[]),
    ] {
        let rows = past(instruction, "T1");
        let monitors = rows.iter().filter(|(r, _)| r.name.ends_with("-monitor"));
        let mut seen = Vec::new();
        for (r, p) in monitors {
            let rn = bits(r.word, (19, 16)) as usize;
            let imm = if instruction == "STREX" {
                bits(r.word, (7, 0)) << 2
            } else {
                0
            };
            let addr = p.case.state.regs[rn].wrapping_add(imm);
            assert_eq!(
                p.case.state.exclusive,
                Some(Exclusive { addr, size: 1 }),
                "{}",
                r.name
            );
            assert_eq!(
                r.name,
                format!("unaligned{}-monitor", addr % 4),
                "{instruction}"
            );
            seen.push(addr % 4);
        }
        assert_eq!(seen, offsets, "{instruction}");
    }
}

/// No row's word stands where it stands or is of another extension: a field's row is UNPREDICTABLE outside an IT block,
/// its copy last in a block there, a row of an IT block's case stands outside one and is UNPREDICTABLE at its place.
#[test]
fn no_standing_or_foreign_word_is_among_the_unpredictable_rows() {
    let classes = [
        ("LDRD (immediate)", "T1"),
        ("STREX", "T1"),
        ("BX, BXNS", "T1"),
        ("ADD (register)", "T2"),
        ("LDM, LDMIA, LDMFD", "T2"),
    ];
    for (instruction, encoding) in classes.into_iter().filter(|c| present(c.0)) {
        let rows = past(instruction, encoding);
        assert!(!rows.is_empty(), "{instruction}");
        for (r, _) in &rows {
            assert!(!foreign(r.word), "{}", r.name);
            let (here, outside) = (
                verdict_at(r.word, r.position),
                verdict_at(r.word, Position::Outside),
            );
            if r.name.starts_with("unpredictable-") {
                assert!(unpredictable_by(r.word, here), "{}", r.name);
                assert!(!stands_by(r.word, outside), "{}", r.name);
            } else if r.name.starts_with("it-") {
                assert!(
                    stands_by(r.word, outside) && unpredictable_by(r.word, here),
                    "{}",
                    r.name
                );
            }
        }
    }
}

/// Whether the tables have an instruction of the name `name`.
fn present(name: &str) -> bool {
    let entries = sim_isa_armv8m::descriptions::TABLES.instructions().iter();
    entries.into_iter().any(|e| e.name() == name)
}

/// A forbidden index of SP gets a base that keeps the access at the data window's middle: LDR (register) T2's Rm 13
/// [DDI0553 rB.z §C2.4.80 p.673], TBB's [DDI0553 rB.z §C2.4.249 p.957].
#[test]
fn a_forbidden_index_keeps_the_access_in_the_data_window() {
    for (instruction, encoding) in [("LDR (register)", "T2"), ("TBB, TBH", "T1")] {
        let rows = past(instruction, encoding);
        let (r, p) = row(&rows, "unpredictable-Rm-sp");
        let regs = &p.case.state.regs;
        let base = regs[bits(r.word, (19, 16)) as usize];
        let shift = if instruction == "TBB, TBH" {
            bits(r.word, (4, 4))
        } else {
            bits(r.word, (5, 4))
        };
        assert_eq!(
            base.wrapping_add(regs[13] << shift),
            MIDDLE,
            "{instruction}"
        );
    }
}

/// The ids of a class's inputs are unique with the rows past the plan.
#[test]
fn the_ids_stay_unique_with_the_rows_past_the_plan() {
    for slug in ["mrs", "str-immediate"] {
        let file =
            crate::inputs::inputs(crate::cases::Class::find(slug).expect("the slug names a class"));
        let ids: BTreeSet<String> = file.inputs.iter().map(crate::format::Input::id).collect();
        assert_eq!(ids.len(), file.inputs.len(), "{slug}");
        assert!(
            ids.iter().any(|id| id.contains(" unpredictable-")),
            "{slug}"
        );
    }
}

/// CONTROL.nPRIV of the row `name` of `rows`.
fn npriv(rows: &[(Row, Prepared)], name: &str) -> u32 {
    row(rows, name).1.case.state.control & 1
}

/// Where the privilege changes what a word or its neighbour does, the row runs privileged and again unprivileged: MSR
/// of mask 01 to MSP, which writes it privileged [DDI0553 rB.z §C2.4.126 p.760, p.763], and CPS of no mask, whose
/// neighbour CPSIE F is privileged [DDI0553 rB.z §C2.4.43 p.607]; not MRS of a reserved register, which reads zero
/// either way, nor its neighbour MRS of the APSR [DDI0553 rB.z §C2.4.125 p.756-758].
#[test]
fn a_row_whose_privilege_matters_runs_privileged_and_unprivileged() {
    let msr = past("MSR (register)", "T1");
    assert_eq!(
        bits(row(&msr, "unpredictable-SYSm-8").0.word, (11, 10)),
        0b01
    );
    assert_eq!(npriv(&msr, "unpredictable-SYSm-8"), 0);
    assert_eq!(npriv(&msr, "unpredictable-SYSm-8-unprivileged"), 1);
    let cps = past("CPS", "T1");
    assert_eq!(npriv(&cps, "unpredictable-F-0"), 0);
    assert_eq!(npriv(&cps, "unpredictable-F-0-unprivileged"), 1);
    let mrs = past("MRS", "T1");
    assert!(mrs.iter().all(|(r, _)| !r.name.ends_with("-unprivileged")));
}

/// A privileged row reads its registers all ones, so that MSR's write shows: PRIMASK from r8's bit 0
/// [DDI0553 rB.z §C2.4.126 p.763].
#[test]
fn a_privileged_rows_registers_are_all_ones() {
    let msr = past("MSR (register)", "T1");
    let (r, p) = row(&msr, "unpredictable-SYSm-10");
    let rn = bits(r.word, (19, 16)) as usize;
    assert_eq!(p.case.state.regs[rn], u32::MAX);
}

/// A privileged row starts from BASEPRI 0, which `BASEPRI_MAX` writes, a write only of a higher priority than the
/// current one [DDI0553 rB.z §C2.4.126 p.763]: MSR of mask 01 and of mask 00 to it.
#[test]
fn a_privileged_row_starts_from_basepri_0() {
    let msr = past("MSR (register)", "T1");
    for name in ["unpredictable-SYSm-12", "unpredictable-mask-0-SYSm-12"] {
        let (r, p) = row(&msr, name);
        assert_eq!(bits(r.word, (7, 0)), 0x12, "{name}");
        assert_eq!(p.case.state.basepri, 0, "{name}");
    }
}

/// A reserved value whose privilege matters has a row per place, the first one where it matters: MSR of mask 00 to a
/// register, MSP's, beside `BASEPRI_MAX`'s and the APSR's [DDI0553 rB.z §C2.4.126 p.760], first the register's;
/// `SYSm` 8 with mask 01 and with 11, each privileged and unprivileged. The pass keeps one reserved value per facts,
/// MSP's among them.
#[test]
fn a_reserved_value_of_several_places_has_a_row_of_each() {
    let msr = past("MSR (register)", "T1");
    let first = row(&msr, "unpredictable-mask-0").0.word;
    assert_eq!(bits(first, (11, 10)), 0);
    assert!(bits(first, (7, 0)) > 3, "{first:?}");
    let basepri_max = row(&msr, "unpredictable-mask-0-SYSm-12").0.word;
    assert_eq!(
        (bits(basepri_max, (11, 10)), bits(basepri_max, (7, 0))),
        (0, 0x12)
    );
    let apsr = row(&msr, "unpredictable-mask-0-SYSm-0").0.word;
    assert_eq!((bits(apsr, (11, 10)), bits(apsr, (7, 0))), (0, 0));
    assert_eq!(npriv(&msr, "unpredictable-mask-0-SYSm-0-unprivileged"), 1);
    let eleven = row(&msr, "unpredictable-SYSm-8-mask-3").0.word;
    assert_eq!((bits(eleven, (11, 10)), bits(eleven, (7, 0))), (0b11, 8));
    assert_eq!(npriv(&msr, "unpredictable-SYSm-8-mask-3"), 0);
    assert_eq!(npriv(&msr, "unpredictable-SYSm-8-mask-3-unprivileged"), 1);
    // A reserved register's value, whose privilege matters nowhere, has one row.
    assert!(
        msr.iter()
            .all(|(r, _)| !r.name.starts_with("unpredictable-SYSm-4-")
                || r.name == "unpredictable-SYSm-4-it")
    );
}

/// The cases only an IT block makes UNPREDICTABLE have a name each, the others none [DDI0553 rB.z §C1.3.8 p.465].
#[test]
fn each_case_only_an_it_block_makes_has_its_name() {
    use super::case_name;
    use sim_isa_armv8m::Unpredictable as U;

    assert_eq!(case_name(U::PcWriteInItBlock), Some("pc-write"));
    assert_eq!(case_name(U::NestedIt), Some("nested-it"));
    assert_eq!(case_name(U::Encoding), None);
}

/// Where the hint asks (PLD, PLDW (register) T1, the case Preload), a class of an UNPREDICTABLE field has a row of the
/// case where its first row hasn't, after the other rows: a PLDW of Rm 15, which executes, beside the PLD's row, which
/// raises; another encoding has its one row per class.
#[test]
fn a_hinted_class_has_a_row_of_each_case() {
    let p = Forbidden::of(&Plan::new(at("PLD, PLDW (register)", "T1")));
    let rows = p.forbidden_rows(0);
    let named = |name: &str| rows.iter().find(|r| r.name == name);
    let row = named("unpredictable-Rm-pc-preload").expect("a PLDW of Rm 15");
    let word = row.word.word();
    assert_eq!(
        (word >> 21 & 1, word & 0xF),
        (1, 15),
        "{word:08x}: W 1, Rm 15"
    );
    assert_ne!(word >> 16 & 0xF, 13, "{word:08x}: Rn not SP");
    assert_eq!(
        verdict_at(row.word, Position::Outside),
        Verdict::Unpredictable(sim_isa_armv8m::Unpredictable::Preload)
    );
    assert!(named("unpredictable-Rm-pc").is_some());
    let last = rows.iter().rposition(|r| !r.name.ends_with("-it"));
    let first_case = rows.iter().position(|r| r.name.ends_with("-preload"));
    assert!(first_case.is_some() && last >= first_case);
    let other = Forbidden::of(&Plan::new(at("LDM, LDMIA, LDMFD", "T2"))).forbidden_rows(0);
    assert!(
        other
            .iter()
            .all(|r| !r.name.contains("-encoding") && !r.name.contains("-baseinlist"))
    );
}

/// A row of a case is of a word that has the case, from whichever combination its number starts: of PLD, PLDW
/// (register) T1's `Rm` 15, a word that preloads or none.
#[test]
fn a_case_row_has_the_case() {
    use sim_isa_armv8m::Unpredictable;
    let forbidden = Forbidden::of(&Plan::new(at("PLD, PLDW (register)", "T1")));
    let p = &forbidden.0;
    let k = p
        .slots
        .iter()
        .position(|s| s.name == "Rm")
        .expect("a field Rm");
    let l = p.slots[k]
        .classes
        .iter()
        .position(|c| c.name() == "pc")
        .expect("Rm's class pc");
    let mut found = 0;
    for number in 0..p.combos.len() {
        let row = p.case_row(number, (k, l), (Unpredictable::Preload, "preload"));
        if let Some((row, _)) = row {
            found += 1;
            assert_eq!(
                verdict_at(row.word, Position::Outside),
                Verdict::Unpredictable(Unpredictable::Preload),
                "{number}: {:08x}",
                row.word.word()
            );
        }
    }
    assert!(found > 0, "no row of the case");
}
