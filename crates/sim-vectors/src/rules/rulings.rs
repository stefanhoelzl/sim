//! The tests of the rulings: the encodings that have one, and the words and states each names, at their limits; and of
//! the words the rules don't let stand because a ruling would name them.

use super::*;
use crate::cases::{Class, Position, allowed};
use crate::format::XPSR_T;
use crate::format::layout;
use crate::plan::Plan;

/// A state with every register `value`, the condition of no IT block.
fn state(value: u32) -> State {
    State {
        regs: [value; 16],
        xpsr: XPSR_T,
        msp: 0,
        psp: 0,
        primask: 0,
        faultmask: 0,
        basepri: 0,
        control: 0,
        mem: Vec::new(),
        exclusive: None,
    }
}

/// ITSTATE 0x08: EQ, the last of its block, Z clear.
const SKIPPED: u32 = XPSR_T | 0b10 << 10;

/// The exception the rule of `instruction`'s `encoding` gives the case of `word` from `state`.
fn ruled(instruction: &str, encoding: &str, word: u32, state: &State) -> Option<Exception> {
    let rule = rule(instruction, encoding).unwrap();
    rule.ruling(word, state).map(|r| r.exception().clone())
}

/// Whether the rule lets `word` stand outside an IT block.
fn stands(instruction: &str, encoding: &str, word: u32) -> bool {
    let rule = rule(instruction, encoding).unwrap();
    allowed(rule, rule.fields_of(word), Position::Outside)
}

#[test]
fn the_encodings_with_a_ruling() {
    let of = |exception: &Exception| -> Vec<String> {
        let rules = RULES.iter();
        let set = rules.filter(|r| r.rules(exception));
        set.map(|r| format!("{} {}", r.instruction, r.encoding))
            .collect()
    };
    assert_eq!(of(&Exception::Bkpt), ["BKPT T1"]);
    assert_eq!(
        of(&Exception::UndefInstr),
        [
            "STRT T1",
            "STRBT T1",
            "STRHT T1",
            "STR (immediate) T3",
            "STR (immediate) T4",
            "STR (register) T2",
            "STRB (immediate) T2",
            "STRB (immediate) T3",
            "STRB (register) T2",
            "STRH (immediate) T2",
            "STRH (immediate) T3",
            "STRH (register) T2",
            "LDRD (immediate) T1",
            "STRD (immediate) T1",
        ]
    );
    assert_eq!(
        of(&Exception::Unaligned),
        [
            "STREX T1",
            "STREXH T1",
            "LDA T1",
            "LDAH T1",
            "STL T1",
            "STLH T1",
            "STLEX T1",
            "STLEXH T1",
            "LDRD (immediate) T1",
            "STRD (immediate) T1",
            "LDM, LDMIA, LDMFD T1",
            "LDM, LDMIA, LDMFD T2",
            "LDMDB, LDMEA T1",
            "STM, STMIA, STMEA T1",
            "STM, STMIA, STMEA T2",
            "STMDB, STMFD T1",
        ]
    );
    let all = RULES.iter().filter(|r| !r.rulings.is_empty()).count();
    assert_eq!(all, 1 + 12 + 16);
}

/// BKPT executes whatever its condition [DDI0553 rB.z §C2.4.25 p.579].
#[test]
fn bkpts_names_every_case() {
    let skipped = State {
        xpsr: SKIPPED,
        ..state(1)
    };
    for s in [state(0), skipped] {
        assert_eq!(ruled("BKPT", "T1", 0xBE00, &s), Some(Exception::Bkpt));
    }
}

/// The word with the register `t` (bits 15:12) and the base `n` (bits 19:16) in it.
const fn with(word: u32, t: u32, n: u32) -> u32 {
    word | n << 16 | t << 12
}

/// The stores' words of Rn and Rt 0, and whether Rt may be SP (STR's) [DDI0553 rB.z §C2.4.224-228, §C2.4.233-236]. The
/// second halfwords are `[Rn, #-1]` of the P, U, W forms, and Rm R1.
const STORES: [(&str, &str, u32, bool); 12] = [
    ("STR (immediate)", "T3", 0xF8C0_0001, true),
    ("STR (immediate)", "T4", 0xF840_0C01, true),
    ("STR (register)", "T2", 0xF840_0001, true),
    ("STRB (immediate)", "T2", 0xF880_0001, false),
    ("STRB (immediate)", "T3", 0xF800_0C01, false),
    ("STRB (register)", "T2", 0xF800_0001, false),
    ("STRH (immediate)", "T2", 0xF8A0_0001, false),
    ("STRH (immediate)", "T3", 0xF820_0C01, false),
    ("STRH (register)", "T2", 0xF820_0001, false),
    ("STRT", "T1", 0xF840_0E01, false),
    ("STRBT", "T1", 0xF800_0E01, false),
    ("STRHT", "T1", 0xF820_0E01, false),
];

#[test]
fn a_store_with_a_pc_base_is_undefined_unless_its_condition_fails() {
    for (instruction, encoding, word, _) in STORES {
        for n in 0..16 {
            for mut s in [state(layout::DATA), state(layout::DATA + 1)] {
                let of = |s: &State| ruled(instruction, encoding, with(word, 12, n), s);
                let expected = (n == 15).then_some(Exception::UndefInstr);
                assert_eq!(of(&s), expected, "{instruction} {encoding} {n}");
                s.xpsr = SKIPPED;
                assert_eq!(of(&s), None, "{instruction} {encoding} {n} skipped");
            }
        }
    }
}

/// UNPREDICTABLE and UNDEFINED is UNPREDICTABLE [DDI0553 rB.z §C1.3.4 p.463 RNZWQ]: an Rt of PC, or of SP but STR's, an
/// Rm of SP or PC, with a base of the pc as with another.
#[test]
fn a_store_of_an_unpredictable_rt_or_rm_doesnt_stand_whatever_its_base() {
    for (instruction, encoding, word, sp) in STORES {
        // STRT is LDRT's twin: no SP [§C2.4.236].
        for n in [1, 14, 15] {
            for t in 0..16 {
                let expected = t != 15 && (sp || t != 13);
                let found = stands(instruction, encoding, with(word, t, n));
                assert_eq!(found, expected, "{instruction} {encoding} t {t} n {n}");
            }
            for m in (0..16).filter(|_| instruction.ends_with("(register)")) {
                let found = stands(instruction, encoding, with(word & !15 | m, 12, n));
                assert_eq!(found, m != 13 && m != 15, "{instruction} m {m} n {n}");
            }
        }
    }
}

/// A base of the pc with writeback [DDI0553 rB.z §C1.4.3 p.468 RDRSS], and the nearest words: W 0, Rn 14.
#[test]
fn a_store_with_writeback_to_the_pc_doesnt_stand() {
    for (instruction, encoding, offset) in [
        ("STR (immediate)", "T4", 0xF840_0C01),
        ("STRB (immediate)", "T3", 0xF800_0C01),
        ("STRH (immediate)", "T3", 0xF820_0C01),
    ] {
        // Post-indexed, down and up, and pre-indexed, down and up.
        for writeback in [0x900, 0xB00, 0xD00, 0xF00] {
            let word = offset & !0xF00 | writeback;
            for (n, expected) in [(14, true), (15, false)] {
                let found = stands(instruction, encoding, with(word, 12, n));
                assert_eq!(found, expected, "{instruction} {writeback:#x} n {n}");
            }
            // Into Rt.
            assert!(!stands(instruction, encoding, with(word, 12, 12)));
        }
        assert!(
            stands(instruction, encoding, with(offset, 12, 15)),
            "no writeback"
        );
        assert!(
            stands(instruction, encoding, with(offset, 12, 12)),
            "no writeback"
        );
    }
}

/// With P 0 and W 0 the P, U, W forms are UNDEFINED, and UNPREDICTABLE of an Rt that another form can't have
/// [DDI0553 rB.z §C1.3.4 p.463 RNZWQ]: PC and SP, SP alone of a load (§C2.4.81, §C2.4.90, §C2.4.94, §C2.4.98), PC alone of
/// STR (§C2.4.224), PC of LDR within an IT block but last (§C2.4.78).
#[test]
fn an_undefined_puw_form_of_an_unpredictable_rt_doesnt_stand() {
    let cases: [(&str, &str, u32, &[u32]); 8] = [
        ("STR (immediate)", "T4", 0xF840_0800, &[15]),
        ("STRB (immediate)", "T3", 0xF800_0800, &[13, 15]),
        ("STRH (immediate)", "T3", 0xF820_0800, &[13, 15]),
        ("LDR (immediate)", "T4", 0xF850_0800, &[]),
        ("LDRB (immediate)", "T3", 0xF810_0800, &[13]),
        ("LDRH (immediate)", "T3", 0xF830_0800, &[13]),
        ("LDRSB (immediate)", "T2", 0xF910_0800, &[13]),
        ("LDRSH (immediate)", "T2", 0xF930_0800, &[13]),
    ];
    for (instruction, encoding, word, not) in cases {
        let rule = rule(instruction, encoding).unwrap();
        // U 0 and U 1.
        for word in [word, word | 0x200] {
            for t in 0..16 {
                let f = rule.fields_of(with(word, t, 1));
                let name = format!("{instruction} {word:x} t {t}");
                let stands = allowed(rule, f, Position::Outside);
                assert_eq!(stands, !not.contains(&t), "{name}");
                let within = allowed(rule, f, Position::Left(2));
                let pc_load = instruction == "LDR (immediate)" && t == 15;
                assert_eq!(within, stands && !pc_load, "{name}");
            }
        }
    }
}

/// The accesses that must be aligned [DDI0553 rB.z §B7.6 p.228 RCWNS], their words with the base R2, and to what.
#[test]
fn an_unaligned_access_raises_unaligned_unless_its_condition_fails() {
    for (instruction, encoding, word, size) in [
        ("LDA", "T1", 0xE8D2_1FAF, 4),
        ("LDAH", "T1", 0xE8D2_1F9F, 2),
        ("STL", "T1", 0xE8C2_1FAF, 4),
        ("STLH", "T1", 0xE8C2_1F9F, 2),
        ("STREX", "T1", 0xE842_1000, 4),
        ("STREX", "T1", 0xE842_1001, 4),
        ("STREXH", "T1", 0xE8C2_1F50, 2),
        ("STLEX", "T1", 0xE8C2_1FE0, 4),
        ("STLEXH", "T1", 0xE8C2_1FD0, 2),
        // [R2, #4], [R2], #4, [R2, #4]!.
        ("LDRD (immediate)", "T1", 0xE9D2_0101, 4),
        ("LDRD (immediate)", "T1", 0xE8F2_0101, 4),
        ("LDRD (immediate)", "T1", 0xE9F2_0101, 4),
        ("STRD (immediate)", "T1", 0xE9C2_0101, 4),
        ("STRD (immediate)", "T1", 0xE8E2_0101, 4),
        ("LDM, LDMIA, LDMFD", "T1", 0xCA03, 4),
        ("LDM, LDMIA, LDMFD", "T2", 0xE892_0003, 4),
        ("LDMDB, LDMEA", "T1", 0xE912_0003, 4),
        ("STM, STMIA, STMEA", "T1", 0xC203, 4),
        ("STM, STMIA, STMEA", "T2", 0xE882_0003, 4),
        ("STMDB, STMFD", "T1", 0xE902_0003, 4),
        // P 0 and W 0: another instruction's space, UNDEFINED [§C2.3.2.2.3].
        ("LDRD (immediate)", "T1", 0xE8D2_0101, 1),
        ("STRD (immediate)", "T1", 0xE8C2_0101, 1),
    ] {
        for offset in 0..8 {
            // The other registers aligned the other way: only R2 counts.
            let mut s = state(layout::DATA + offset + 1);
            s.regs[2] = layout::DATA + offset;
            let expected = (offset % size != 0).then_some(Exception::Unaligned);
            let found = ruled(instruction, encoding, word, &s);
            assert_eq!(found, expected, "{instruction} {word:x} {offset}");
            s.xpsr = SKIPPED;
            assert_eq!(
                ruled(instruction, encoding, word, &s),
                None,
                "{instruction} skipped"
            );
        }
    }
}

/// A byte's access is always aligned, a load-exclusive's check is the access's, which the oracles have.
#[test]
fn the_other_exclusives_and_acquires_have_no_ruling() {
    for instruction in [
        "STREXB", "STLEXB", "LDREX", "LDREXB", "LDREXH", "LDAEX", "LDAEXH", "LDAB", "STLB",
    ] {
        assert!(
            rule(instruction, "T1").unwrap().rulings.is_empty(),
            "{instruction}"
        );
    }
}

/// This ISA's BASEPRI keeps 4 priority bits [DDI0553 rB.z §B3.13 p.94], MSP and PSP no bits 1:0 [100230 r1p0-08 §C.3
/// p.121]; another register's value is as the plan gives it: CONTROL's without FPCA and SFPA, the others' as given.
#[test]
fn a_value_written_to_basepri_has_no_low_bits() {
    let class = Class::find("msr-register").unwrap();
    let msr = class.rule(0).unwrap();
    let plan = Plan::new(class, 0, msr);
    let mut low = [0; 256];
    let mut drawn = [0; 256];
    // A design row takes only the values its register keeps; the rows again with each level of Rn's value, the ones the
    // fix changes too, show what the fix leaves.
    let counts = plan.counts();
    let c = (0..counts.len())
        .position(|c| plan.level_name(c, 0).starts_with("n:"))
        .unwrap();
    let rows = plan.design().rows.into_iter().flat_map(|row| {
        (0..counts[c]).map(move |l| {
            let mut row = row.clone();
            row.levels[c] = l;
            row
        })
    });
    for row in rows {
        let case = plan.case(&row).unwrap().case;
        let f = msr.fields_of(case.insn.word());
        let sysm = f.get('x') as usize;
        drawn[sysm] += 1;
        low[sysm] |= case.state.regs[f.get('n') as usize] & 0xFF;
    }
    for sysm in [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20] {
        assert!(drawn[sysm] > 20, "{sysm}");
        let expected = match sysm {
            8 | 9 => 0xFC,
            17 | 18 => 0xF0,
            20 => 0xF3,
            _ => 0xFF,
        };
        assert_eq!(low[sysm], expected, "{sysm}");
    }
}

/// PLDW with Rn 15 and PLD or PLDW (register) with Rm SP or the pc are UNPREDICTABLE [DDI0553 rB.z §C2.4.139 p.787,
/// §C1.4.1 p.467 RJMVZ, §C2.4.141 p.790]; PLD with Rn 15 is the literal's, which the tables decode apart.
#[test]
fn pldw_of_the_pc_and_a_register_preload_of_sp_or_the_pc_are_unpredictable() {
    for (encoding, word, unpredictable) in [
        ("PLD, PLDW (immediate) T1", 0xF8BF_F001, true),
        ("PLD, PLDW (immediate) T1", 0xF8B1_F001, false),
        ("PLD, PLDW (immediate) T2", 0xF83F_FC01, true),
        ("PLD, PLDW (register) T1", 0xF83F_F001, true),
        ("PLD, PLDW (register) T1", 0xF811_F00D, true),
        ("PLD, PLDW (register) T1", 0xF81F_F00F, false),
        ("PLD, PLDW (register) T1", 0xF831_F002, false),
    ] {
        let (instruction, encoding) = encoding.rsplit_once(' ').unwrap();
        let rule = rule(instruction, encoding).unwrap();
        assert_eq!(
            rule.forbids(rule.fields_of(word)),
            unpredictable,
            "{word:08x}"
        );
    }
}
