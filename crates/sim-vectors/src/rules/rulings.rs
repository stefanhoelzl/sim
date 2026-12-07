//! The words the rules don't let stand among a store's, a preload's, and the P, U, W forms', at their limits; and the value
//! MSR writes, as the plan's fix leaves it.

use super::*;
use crate::cases::{Class, Position, allowed};
use crate::plan::Plan;

/// Whether the rule lets `word` stand outside an IT block.
fn stands(instruction: &str, encoding: &str, word: u32) -> bool {
    let rule = rule(instruction, encoding).unwrap();
    allowed(rule, rule.fields_of(word), Position::Outside)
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
