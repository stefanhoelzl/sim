use super::*;
use crate::format::XPSR_T;

/// Whether `insn` stands at `position`, by the translator's verdict there.
fn stands(insn: Insn, position: Position) -> bool {
    stands_by(insn, verdict_at(insn, position))
}

/// What the tables find for `insn`: the instruction's and the encoding's index.
fn found(insn: Insn) -> Option<(usize, usize)> {
    match insn {
        Insn::Narrow(hw) => TABLES.find16(hw),
        Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
    }
}

/// `insn` as one word, `hw1:hw2` for a 32-bit one.
fn word(insn: Insn) -> u32 {
    match insn {
        Insn::Narrow(hw) => u32::from(hw),
        Insn::Wide(hw1, hw2) => u32::from(hw1) << 16 | u32::from(hw2),
    }
}

#[test]
fn the_classes_are_the_described_instructions_and_the_undefined_words() {
    let all = Class::all();
    assert_eq!(all.len(), Armv8m::INSTRUCTIONS.len() + 1);
    assert_eq!(all[0], Class::Described(0));
    assert_eq!(
        *all.last().expect("the classes are not empty"),
        Class::Undefined
    );
    for (class, entry) in all.iter().zip(Armv8m::INSTRUCTIONS) {
        assert_eq!(class.name(), entry.name());
        let names: Vec<&str> = entry.encodings().iter().map(Encoding::name).collect();
        assert_eq!(class.encodings(), names);
    }
    assert_eq!(Class::Undefined.name(), "undefined");
    assert_eq!(Class::Undefined.encodings(), ["T16", "T32"]);
}

#[test]
fn a_class_is_found_by_its_slug() {
    let slug = |name: &str| {
        let class = Class::all()
            .into_iter()
            .find(|c| c.name() == name)
            .expect("a class of the name exists");
        class.slug()
    };
    assert_eq!(slug("ADD (immediate)"), "add-immediate");
    assert_eq!(slug("PLD, PLDW (immediate)"), "pld-pldw-immediate");
    assert_eq!(
        slug("MOV, MOVS (register-shifted register)"),
        "mov-movs-register-shifted-register"
    );
    assert_eq!(Class::Undefined.slug(), "undefined");
    let mut slugs: Vec<String> = Class::all().into_iter().map(Class::slug).collect();
    for (s, class) in slugs.iter().zip(Class::all()) {
        assert_eq!(Class::find(s), Some(class), "{s}");
    }
    slugs.sort();
    slugs.dedup();
    assert_eq!(slugs.len(), Class::all().len(), "the slugs are unique");
    assert_eq!(Class::find("no-such-class"), None);
}

#[test]
fn an_undefined_word_is_none_of_the_tables_nor_an_instruction_they_leave_out() {
    for wide in [false, true] {
        let words = undefined(wide);
        assert!(words.len() > 100, "{}", words.len());
        for insn in words {
            assert_eq!(found(insn), None, "{insn}");
            assert_eq!(matches!(insn, Insn::Wide(..)), wide);
            assert!(!foreign(insn), "{insn}");
        }
    }
}

#[test]
fn sg_tt_bxns_and_blxns_are_left_out_by_the_tables() {
    for (insn, what) in [
        (Insn::Wide(0xE97F, 0xE97F), "SG"),
        (Insn::Wide(0xE84A, 0xF080), "TT"),
        (Insn::Narrow(0x4734), "BXNS"),
        (Insn::Narrow(0x47B4), "BLXNS"),
    ] {
        assert!(foreign(insn), "{what}");
    }
    assert!(!foreign(Insn::Narrow(0x4730)));
}

/// A 32-bit word's first halfword starts with 0b11101, 0b11110, or 0b11111 [DDI0553 rB.z §C2.1 p.478]; its second one's
/// nibbles have each value, with each value of every other's.
#[test]
fn an_undefined_wide_word_is_of_each_32_bit_space_with_any_second_halfword() {
    let words: Vec<u32> = undefined(true).into_iter().map(word).collect();
    let spaces: BTreeSet<u32> = words.iter().map(|w| w >> 27).collect();
    assert_eq!(spaces, (0b11101..=0b11111).collect());
    for (a, b) in [(12, 8), (12, 4), (12, 0), (8, 4), (8, 0), (4, 0)] {
        let pairs: BTreeSet<(u32, u32)> =
            words.iter().map(|w| (w >> a & 15, w >> b & 15)).collect();
        assert_eq!(pairs.len(), 256, "{a} {b}");
    }
}

/// Every pair of values of two nibbles that an undefined word of 16 bits has is in one of them.
#[test]
fn the_undefined_narrow_words_show_every_pair_of_nibbles_there_is() {
    let nibbles = |w: u32| [12, 8, 4, 0].map(|at| (w >> at & 0xF) as usize);
    let pairs = |words: &[u32]| -> BTreeSet<Pair> {
        words
            .iter()
            .flat_map(|&w| pairs_of(&nibbles(w)).collect::<Vec<_>>())
            .collect()
    };
    let all: Vec<u32> = (0..0xE800)
        .filter(|&w| {
            let insn = Insn::from_word(w, false);
            found(insn).is_none() && !foreign(insn)
        })
        .collect();
    let chosen: Vec<u32> = undefined(false).into_iter().map(word).collect();
    assert_eq!(pairs(&chosen), pairs(&all));
    assert!(chosen.len() < all.len());
}

/// `ConditionHolds()` [DDI0553 rB.z §E2.1.56 p.1945-1946]: the flags N, Z, C, V (bits 3 to 0) a condition holds with
/// and fails with; its inverse the other way around.
#[test]
fn a_condition_passes_as_ddi0553_says() {
    let conditions: [(u32, &[u32], &[u32]); 7] = [
        (0, &[0b0100], &[0b1011]),
        (2, &[0b0010], &[0b1101]),
        (4, &[0b1000], &[0b0111]),
        (6, &[0b0001], &[0b1110]),
        (8, &[0b0010, 0b1011], &[0, 0b0110, 0b0100]),
        (10, &[0, 0b1001, 0b0110], &[0b1000, 0b0001]),
        (12, &[0, 0b1001], &[0b0100, 0b1101, 0b1000, 0b0001]),
    ];
    // ITSTATE: the condition, and the block's end mark.
    let passed = |itstate: u32, nzcv: u32| {
        condition_passed(nzcv << 28 | (itstate & 0b11) << 25 | (itstate >> 2) << 10 | XPSR_T)
    };
    for (condition, holds, fails) in conditions {
        let flags = holds.iter().map(|f| (f, true));
        for (&nzcv, hold) in flags.chain(fails.iter().map(|f| (f, false))) {
            for mark in [0b1000, 0b0001] {
                let itstate = condition << 4 | mark;
                assert_eq!(passed(itstate, nzcv), hold, "{condition} {nzcv:04b}");
                assert_eq!(
                    passed(itstate | 0x10, nzcv),
                    !hold,
                    "{condition} {nzcv:04b}"
                );
            }
        }
    }
    // AL in a block and outside one [§C1.3.2 p.462], with any flags.
    assert!((0..16).all(|nzcv| passed(0xE8, nzcv) && passed(0, nzcv)));
}

/// A word stands where the verdict at a word-aligned pc and its place isn't UNPREDICTABLE: UDIV's Rd SP is
/// [DDI0553 rB.z §C2.4.260 p.972]; a store with Rn 15 is UNDEFINED, which stands, its Rt SP too; an instruction of
/// another extension (SG) doesn't.
#[test]
fn a_word_stands_where_the_verdict_isnt_unpredictable() {
    let wide = |w: u32| Insn::from_word(w, true);
    assert!(stands(wide(0xFBB0_F1F0), Position::Outside));
    assert!(!stands(wide(0xFBB0_FDF0), Position::Outside));
    assert!(stands(wide(0xF8CF_0000), Position::Outside));
    assert!(stands(wide(0xF8CF_D000), Position::Outside));
    assert!(!stands(wide(0xE97F_E97F), Position::Outside));
}

/// In an IT block: a conditional branch nowhere [DDI0553 rB.z §C2.4.19 p.565], a write of the pc only last, an add
/// anywhere.
#[test]
fn a_word_stands_in_an_it_block_where_the_verdict_lets_it() {
    let narrow = |w: u32| Insn::from_word(w, false);
    let places = [
        Position::Outside,
        Position::Left(Left::One),
        Position::Left(Left::Two),
        Position::Left(Left::Four),
    ];
    let at = |w: u32| places.map(|p| stands(narrow(w), p));
    assert_eq!(at(0xD000), [true, false, false, false], "B T1");
    assert_eq!(at(0x4770), [true, true, false, false], "BX LR");
    assert_eq!(at(0x1888), [true, true, true, true], "ADDS R0, R1, R2");
}

/// LDRD (literal) is UNPREDICTABLE at a pc that isn't a multiple of 4 [DDI0553 rB.z §C2.4.86 pp.685-686]; UDIV stands at
/// either.
#[test]
fn a_word_needs_an_aligned_pc_where_it_is_unpredictable_at_the_pc_plus_2() {
    let wide = |w: u32| Insn::from_word(w, true);
    assert!(needs_aligned_pc(wide(0xE9DF_0100)));
    assert!(stands(wide(0xE9DF_0100), Position::Outside));
    assert!(!needs_aligned_pc(wide(0xFBB0_F1F0)));
}

/// The instructions left in an IT block set ITSTATE's lowest one bit [DDI0553 rB.z §C1.3.5 p.463]: bit 3 for the last,
/// bit 0 for the first of four.
#[test]
fn the_instructions_left_are_itstates_lowest_one() {
    assert_eq!(Left::ALL.map(Left::count), [1, 2, 3, 4]);
    assert_eq!(Left::ALL.map(Left::mark), [8, 4, 2, 1]);
}
