//! The combinations' tests: the design's rows show every pair a combination shows, and every allowed register and
//! number in each field; and, ignored and run by hand, the same of every encoding in a release run, and the plans of
//! eleven encodings for `./x perf stat -e instructions:u`.

use std::collections::{BTreeMap, BTreeSet};
use std::hint::black_box;

use crate::cases::Class;
use crate::items::Pair;
use crate::plan::Plan;
use crate::rules::{Rule, rule};

/// The class of `instruction`, the number of its `encoding`, and its rule.
fn place(instruction: &str, encoding: &str) -> (Class, usize, &'static Rule) {
    let class = Class::all()
        .into_iter()
        .find(|c| c.name() == instruction)
        .unwrap();
    let e = class
        .encodings()
        .iter()
        .position(|n| *n == encoding)
        .unwrap();
    (class, e, rule(instruction, encoding).unwrap())
}

/// The eleven encodings of the feature's spike.
const ELEVEN: [(&str, &str); 11] = [
    ("MLA", "T1"),
    ("SMLALBB, SMLALBT, SMLALTB, SMLALTT", "T1"),
    ("LDM, LDMIA, LDMFD", "T2"),
    ("STM, STMIA, STMEA", "T1"),
    ("LDRD (immediate)", "T1"),
    ("MOV (register)", "T3"),
    ("UBFX", "T1"),
    ("BFI", "T1"),
    ("MSR (register)", "T1"),
    ("IT", "T1"),
    ("STREX", "T1"),
];

/// Whether the design of `plan` shows every pair a combination shows, its cases their rows' levels, and each register and
/// number field every value a combination's word can have.
fn complete(plan: &Plan<'_>) -> (bool, String) {
    let rows = plan.design().rows;
    let parts = [Part::Pairs, Part::Registers, Part::Cases].map(|part| part.check(plan, &rows));
    let lines: Vec<&str> = parts.iter().map(|(_, line)| line.as_str()).collect();
    let line = format!("rows {}; {}", rows.len(), lines.join("; "));
    (parts.iter().all(|(ok, _)| *ok), line)
}

/// A part of [`complete`]: each is a test of its own per encoding, so that a test takes one part's time.
#[derive(Clone, Copy)]
enum Part {
    /// The rows show every pair a combination shows.
    Pairs,
    /// Each register and number field has every value a combination's word can have.
    Registers,
    /// Every case shows its row.
    Cases,
}

/// Whether each register and number field of the rows `rows` of `plan` has every value a combination's word can have,
/// and the line of [`Part::Registers`].
fn registers(plan: &Plan<'_>, rows: &[crate::plan::Row]) -> (bool, String) {
    let mut ok = true;
    let mut fields = Vec::new();
    let allowed_words = plan.allowed_words();
    for (letter, bits) in plan.registers() {
        let values = |words: &mut dyn Iterator<Item = u32>| {
            words.map(|w| bits.extract(w)).collect::<BTreeSet<u32>>()
        };
        let of_rows = values(&mut rows.iter().map(|r| r.word.word()));
        let allowed = values(&mut allowed_words.iter().copied());
        ok &= of_rows == allowed;
        fields.push(format!("{letter} {}/{}", of_rows.len(), allowed.len()));
    }
    (ok, format!("registers {}", fields.join(" ")))
}

impl Part {
    /// Whether the rows `rows` of `plan` hold the part, and its line.
    fn check(self, plan: &Plan<'_>, rows: &[crate::plan::Row]) -> (bool, String) {
        match self {
            Self::Pairs => {
                let shown: BTreeSet<Pair> =
                    rows.iter().flat_map(|r| plan.shows(r).unwrap()).collect();
                let reached: BTreeSet<Pair> =
                    plan.all_pairs().filter(|&p| plan.can_show(p)).collect();
                let line = format!("pairs {} of {}", shown.len(), reached.len());
                (shown == reached, line)
            }
            Self::Registers => registers(plan, rows),
            Self::Cases => {
                let broken = cases_show_their_rows(plan, rows);
                (
                    broken.is_empty(),
                    format!("cases not of their rows {broken:?}"),
                )
            }
        }
    }
}

/// The pairs of register numbers of two register fields the rows of `plan` have, of those a combination's word can
/// have with the two fields' registers rotated together.
fn meetings(plan: &Plan<'_>) -> String {
    let registers: Vec<usize> = (0..plan.slots.len())
        .filter(|&k| plan.slots[k].register)
        .collect();
    let fields = registers.iter().enumerate();
    let two: Vec<(usize, usize)> = fields
        .flat_map(|(i, &a)| registers[i + 1..].iter().map(move |&b| (a, b)))
        .collect();
    if two.is_empty() {
        return "register pairs none".into();
    }
    let numbers = |w: u32, (a, b): (usize, usize)| {
        (
            a,
            b,
            plan.slots[a].bits.extract(w),
            plan.slots[b].bits.extract(w),
        )
    };
    let mut allowed = BTreeSet::new();
    for combo in &plan.combos {
        for &(a, b) in &two {
            for (x, y) in (0..8).flat_map(|x| (0..8).map(move |y| (x, y))) {
                let mut rotations = vec![0; plan.slots.len()];
                (rotations[a], rotations[b]) = (x, y);
                let word = plan
                    .instantiate(&combo.levels, &rotations)
                    .filter(|&w| plan.stands(w));
                allowed.extend(word.map(|w| numbers(w, (a, b))));
            }
        }
    }
    let rows = plan.design().rows;
    let met: BTreeSet<_> = rows
        .iter()
        .flat_map(|r| two.iter().map(|&p| numbers(r.word.word(), p)))
        .collect();
    let met = met.intersection(&allowed).count();
    let suffice = sufficing(plan, &rows, &two);
    format!(
        "register pairs {met} of {} ({}%), the rows suffice for {suffice} ({}%)",
        allowed.len(),
        met * 100 / allowed.len().max(1),
        met * 100 / suffice.max(1)
    )
}

/// The pairs of register numbers the rows suffice for: per two fields `two` and the classes of their values, the fewer
/// of the rows that have the classes and of the pairs a combination of them can have.
fn sufficing(plan: &Plan<'_>, rows: &[crate::plan::Row], two: &[(usize, usize)]) -> usize {
    let class = |a: usize, w: u32| {
        let mut classes = Vec::new();
        plan.rule()
            .classes_of(&plan.slots[a].chooser, w, &mut classes);
        format!("{classes:?}")
    };
    let mut rows_of: BTreeMap<_, usize> = BTreeMap::new();
    for r in rows {
        for &(a, b) in two {
            let key = (a, b, class(a, r.word.word()), class(b, r.word.word()));
            *rows_of.entry(key).or_default() += 1;
        }
    }
    let mut pairs_of: BTreeMap<_, BTreeSet<(u32, u32)>> = BTreeMap::new();
    for combo in &plan.combos {
        for &(a, b) in two {
            let key = (a, b, class(a, combo.word), class(b, combo.word));
            for (x, y) in (0..8).flat_map(|x| (0..8).map(move |y| (x, y))) {
                let mut rotations = vec![0; plan.slots.len()];
                (rotations[a], rotations[b]) = (x, y);
                let word = plan.instantiate(&combo.levels, &rotations);
                let numbers =
                    |w: u32| (plan.slots[a].bits.extract(w), plan.slots[b].bits.extract(w));
                let pairs = pairs_of.entry(key.clone()).or_default();
                pairs.extend(word.filter(|&w| plan.stands(w)).map(numbers));
            }
        }
    }
    let fewer = |(key, pairs): (&_, &BTreeSet<(u32, u32)>)| {
        pairs.len().min(rows_of.get(key).copied().unwrap_or(0))
    };
    pairs_of.iter().map(fewer).sum()
}

/// The rows of `rows` whose case doesn't show the row's levels, each with the first column it doesn't: classified back
/// from the case's word and state (its PRIMASK and FAULTMASK those of its rerun), every column the case's state sets.
fn cases_show_their_rows(plan: &Plan<'_>, rows: &[crate::plan::Row]) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for row in rows {
        let Some(prepared) = plan.case(row) else {
            out.push((row.name.clone(), usize::MAX));
            continue;
        };
        let state = crate::format::State {
            primask: prepared.masks.0,
            faultmask: prepared.masks.1,
            ..prepared.case.state.clone()
        };
        let expected = plan.shown_sets(row).unwrap_or_default();
        let Some(mut sets) = vector_sets(plan, (prepared.case.insn.word(), &state)) else {
            out.push((row.name.clone(), usize::MAX));
            continue;
        };
        addressed_sets(plan, &prepared, &mut sets);
        let wrong = (0..sets.len()).find(|&c| expected[c] & !sets[c] != 0);
        if let Some(c) = wrong {
            out.push((row.name.clone(), c));
        }
    }
    out
}

/// Into `sets`, the levels of the memory, address, and monitor columns that the case of `prepared` gives back: of the
/// memory what it holds, of the base its offset from the data window's middle (or the access's from the page's last
/// word), of the index and the target their registers' values, of the monitor its address and size.
fn addressed_sets(plan: &Plan<'_>, prepared: &crate::plan::Prepared, sets: &mut [u32]) {
    use crate::plan::Column;
    use crate::plan::case::{ELSEWHERE, MIDDLE, PAGE_END};
    use crate::plan::values::{EDGES, INDEXES, Memory, TARGET_BITS, TARGETS};
    use crate::rules::Monitor;
    let (word, s) = (prepared.case.insn.word(), &prepared.case.state);
    let f = plan.rule().fields_of(word);
    let roles = &plan.rule().roles;
    // A role's register of SP or the pc keeps its own value.
    let register = |c: Option<char>| c.map(|c| f.get(c) as usize).filter(|&n| n < 13 || n == 14);
    let reg = |c: Option<char>| register(c).map(|n| s.regs[n]);
    let index = reg(roles.index);
    let levels = |c: usize, at: &dyn Fn(usize) -> bool| {
        (0..plan.counts[c])
            .filter(|&l| at(l))
            .fold(0, |set, l| set | 1 << l)
    };
    let base = reg(roles.base).unwrap_or(0);
    let own_index = register(roles.base).is_some() && register(roles.base) == register(roles.index);
    // The base of an index of its own holds the address divided; of another, the middle plus the offset, or the page's
    // last word plus the offset less what the access adds.
    let crossing = !own_index && base.wrapping_sub(MIDDLE) >= 4;
    let offset = if own_index {
        base & 3
    } else if crossing {
        let added = plan.added(f, index);
        base.wrapping_add(added).wrapping_sub(PAGE_END)
    } else {
        base.wrapping_sub(MIDDLE)
    };
    for (c, set) in sets.iter_mut().enumerate().skip(plan.field_count()) {
        *set = match plan.columns[c] {
            Column::Memory => match prepared.memory {
                Memory::Targets(bits) => {
                    levels(c, &|l| l < TARGET_BITS.len() && TARGET_BITS[l] == bits)
                }
                Memory::Word(v) if plan.loads_pc(f) => levels(c, &|l| {
                    TARGETS
                        .get(l.wrapping_sub(TARGET_BITS.len()))
                        .is_some_and(|&t| t | 1 == v)
                }),
                Memory::Word(v) => levels(c, &|l| EDGES.get(l).is_some_and(|e| e.value == v)),
                Memory::Function(k) => levels(c, &|l| l == EDGES.len() + k),
                Memory::Store => 0,
            },
            Column::Offset => levels(c, &|l| u32::try_from(l) == Ok(offset)),
            Column::Crossing => 1 << u32::from(crossing),
            Column::Index => levels(c, &|l| index == Some(INDEXES[l].value)),
            Column::Target => {
                let target = reg(roles.target);
                levels(c, &|l| target == Some(TARGETS[l / 4] + TARGET_BITS[l % 4]))
            }
            Column::Monitor => match (roles.monitor, s.exclusive) {
                (Monitor::Store { .. }, e) => 1 << u32::from(e.is_some()),
                (_, None) => 1,
                (_, Some(e)) => {
                    let size = [1, 2, 4].iter().position(|&z| z == e.size).unwrap_or(0);
                    1 << (1 + size + if e.addr == ELSEWHERE { 3 } else { 0 })
                }
            },
            _ => continue,
        };
    }
}

/// A part of [`complete`] for `instruction`'s `encoding`: every pair a combination shows is a row's, each register and
/// number field has every value a combination's word can have, or every case shows its row (the release run checks
/// every encoding).
fn the_rows_show_the_combinations((instruction, encoding): (&str, &str), part: Part) {
    let (class, e, rule) = place(instruction, encoding);
    let plan = Plan::new(class, e, rule);
    let (ok, line) = part.check(&plan, &plan.design().rows);
    assert!(ok, "{instruction} {encoding}: {line}");
}

/// A test per encoding and part: `mla::pairs` checks the pairs of MLA T1's rows.
mod combinations {
    use super::the_rows_show_the_combinations;

    sim_test_support::test_each!(the_rows_show_the_combinations; [
        mla = crate::plan::tree::tests::ELEVEN[0],
        smlal = crate::plan::tree::tests::ELEVEN[1],
        ldm = crate::plan::tree::tests::ELEVEN[2],
        stm = crate::plan::tree::tests::ELEVEN[3],
        ldrd = crate::plan::tree::tests::ELEVEN[4],
        mov = crate::plan::tree::tests::ELEVEN[5],
        ubfx = crate::plan::tree::tests::ELEVEN[6],
        bfi = crate::plan::tree::tests::ELEVEN[7],
        msr = crate::plan::tree::tests::ELEVEN[8],
        it = crate::plan::tree::tests::ELEVEN[9],
        strex = crate::plan::tree::tests::ELEVEN[10],
        reserved_hint_t1 = ("Reserved hint", "T1"),
        reserved_hint_t2 = ("Reserved hint", "T2"),
    ]; [
        pairs = crate::plan::tree::tests::Part::Pairs,
        registers = crate::plan::tree::tests::Part::Registers,
        cases = crate::plan::tree::tests::Part::Cases,
    ]);
}

#[test]
#[ignore = "every encoding, a release run by hand"]
fn every_encoding_is_complete() {
    let mut gaps = 0;
    for class in Class::all() {
        for e in 0..class.encodings().len() {
            let Some(rule) = class.rule(e) else {
                continue;
            };
            let plan = Plan::new(class, e, rule);
            let (ok, line) = complete(&plan);
            let line = format!("{line}; {}", meetings(&plan));
            gaps += usize::from(!ok);
            let verdict = if ok { "ok" } else { "GAP" };
            println!(
                "{verdict} {} {}: {line}",
                class.name(),
                class.encodings()[e]
            );
        }
    }
    println!("gaps {gaps}");
}

/// The plan of `encoding` and its design.
fn measured((instruction, encoding): (&str, &str)) {
    let (class, e, rule) = place(instruction, encoding);
    let plan = Plan::new(class, e, rule);
    black_box(plan.design().rows.len());
}

macro_rules! measured {
    ($($name:ident = $at:expr;)+) => {
        $(
            #[test]
            #[ignore = "measured by hand"]
            fn $name() {
                measured(ELEVEN[$at]);
            }
        )+
    };
}

measured! {
    tree_mla = 0;
    tree_smlal = 1;
    tree_ldm = 2;
    tree_stm = 3;
    tree_ldrd = 4;
    tree_mov = 5;
    tree_ubfx = 6;
    tree_bfi = 7;
    tree_msr = 8;
    tree_it = 9;
    tree_strex = 10;
}

#[test]
#[ignore = "measured by hand: the baseline of the others"]
fn nothing() {
    black_box(ELEVEN.len());
}

/// The levels of each column (a bit each) that the word `word` from the state `s` shows in `plan`: of a field its classes, of a value
/// column the level its register holds, of the flags, the special registers, and the pc theirs; the memory's, the
/// address's, and the monitor's columns none (their levels come from the case's memory and addresses). `None` where a
/// field has no class.
fn vector_sets(plan: &Plan<'_>, (word, s): (u32, &crate::format::State)) -> Option<Vec<u32>> {
    use crate::plan::Column;
    use crate::plan::values::{APSRS, PCS, PRIORITIES};
    let classes = plan.classify(word)?;
    let f = plan.rule().fields_of(word);
    let held = plan.masks(&[], f);
    let index = |list: &[u32], x: u32| list.iter().position(|&y| y == x).map_or(0, |l| 1 << l);
    let mut sets = plan.column_sets(&classes);
    for (c, &mask) in held.iter().enumerate().skip(plan.field_count()) {
        let set = match plan.columns[c] {
            Column::Value(letter) => {
                let r = f.get(letter) as usize;
                let levels = (0..plan.counts[c]).filter(|&l| mask >> l & 1 == 1);
                // Every level of the value: an edge and a relative value can be the same.
                let at = levels.filter(|&l| plan.value_at(f, letter, l) == s.regs[r]);
                at.fold(0, |set, l| set | 1 << l)
            }
            Column::Carry => 1 << (s.xpsr >> 29 & 1),
            Column::Flags => 1 << (s.xpsr >> 28),
            Column::Ge => 1 << (s.xpsr >> 16 & 15),
            Column::Basepri => index(&PRIORITIES, s.basepri),
            Column::Pc => index(&PCS, s.regs[15]),
            Column::Masks => 1 << (s.primask | s.faultmask << 1),
            Column::Apsr => index(&APSRS, (s.xpsr >> 27 & 0x1F) << 4 | s.xpsr >> 16 & 15),
            Column::Unprivileged => 1 << (s.control & 1),
            Column::Spsel if s.control & 2 == 0 => 1,
            Column::Spsel => 1 << (1 + u32::from(s.msp == s.psp)),
            _ => 0,
        };
        sets.push(set);
    }
    Some(sets)
}

/// The state's parts of the vector `v`, each with its value: N, Z, C, V, Q, the GE bits, SPSEL, MSP the same as PSP,
/// nPRIV, BASEPRI, PRIMASK, FAULTMASK, and whether in an IT block.
fn state_parts(s: &crate::format::State) -> Vec<(usize, u32)> {
    let it = s.xpsr >> 25 & 3 | (s.xpsr >> 10 & 0x3F) << 2;
    let mut parts: Vec<u32> = (27..32).map(|b| s.xpsr >> b & 1).collect();
    parts.extend((16..20).map(|b| s.xpsr >> b & 1));
    parts.extend([
        s.control >> 1 & 1,
        u32::from(s.msp == s.psp),
        s.control & 1,
        s.basepri,
        s.primask,
        s.faultmask,
        u32::from(it != 0),
    ]);
    parts.into_iter().enumerate().collect()
}

/// The pairs and the state's parts of the vectors by encoding, and the vectors whose fields have no class.
type Shown = BTreeMap<String, (BTreeSet<Pair>, BTreeSet<(usize, u32)>, usize)>;

/// What the cases with an outcome of the class file `file` of the vectors root `dir` (its `inputs/` and `expected/`)
/// show, by encoding.
fn shown_by(dir: &std::path::Path, file: &str) -> Shown {
    use crate::format::{Expected, ExpectedFile, InputFile};
    let read = |sub: &str| std::fs::read_to_string(dir.join(sub).join(file)).unwrap();
    let inputs = InputFile::parse(&read("inputs")).unwrap();
    let expected = ExpectedFile::parse(&read("expected"), &inputs).unwrap();
    let mut out = Shown::new();
    let Some(class) = Class::all().into_iter().find(|c| c.name() == inputs.class) else {
        return out;
    };
    let mut plans = BTreeMap::new();
    for (v, line) in inputs.inputs.iter().zip(&expected.lines) {
        let Expected::Outcome(o) = &line.expected else {
            continue;
        };
        let initial = v.state.with_masks(o.masks);
        let Some(e) = class.encodings().iter().position(|n| *n == v.encoding) else {
            continue;
        };
        let Some(rule) = class.rule(e) else {
            continue;
        };
        let plan = plans.entry(e).or_insert_with(|| Plan::new(class, e, rule));
        let entry = out.entry(v.encoding.clone()).or_default();
        entry.1.extend(state_parts(&initial));
        let Some(sets) = vector_sets(plan, (v.insn.word(), &initial)) else {
            entry.2 += 1;
            continue;
        };
        entry.0.extend(crate::plan::pairs_of_sets(&sets));
    }
    out
}

/// The old set (`SIM_OLD`, a vectors root with `inputs/` and `expected/`) against the new one (`tests/vectors`): the
/// old pairs, mapped to the classes, counted on the new set, and the state's parts the old set has and the new one
/// hasn't.
#[test]
#[ignore = "the detection's comparison of two sets, by hand"]
fn the_new_set_shows_the_old_ones_pairs_and_states() {
    let old = std::path::PathBuf::from(std::env::var("SIM_OLD").unwrap());
    let new = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors");
    let (mut pairs, mut kept, mut states, mut lost_states) = (0, 0, 0, 0);
    for entry in std::fs::read_dir(old.join("inputs")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name == "undefined.txt" {
            continue;
        }
        let (before, after) = (shown_by(&old, &name), shown_by(&new, &name));
        for (encoding, (old_pairs, old_states, unclassed)) in before {
            let (new_pairs, new_states, _) = after.get(&encoding).cloned().unwrap_or_default();
            let lost: Vec<&Pair> = old_pairs.difference(&new_pairs).collect();
            let gone: Vec<&(usize, u32)> = old_states.difference(&new_states).collect();
            pairs += old_pairs.len();
            kept += old_pairs.len() - lost.len();
            states += old_states.len();
            lost_states += gone.len();
            if !lost.is_empty() || !gone.is_empty() || unclassed > 0 {
                println!(
                    "{name} {encoding}: old pairs {} lost {} {:?}; states lost {gone:?}; old vectors without classes {unclassed}",
                    old_pairs.len(),
                    lost.len(),
                    lost.iter().take(3).collect::<Vec<_>>()
                );
            }
        }
    }
    println!(
        "old pairs {pairs}, on the new set {kept}; old state parts {states}, lost {lost_states}"
    );
}
