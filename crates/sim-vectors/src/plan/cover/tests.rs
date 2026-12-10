//! The covering refuses a word that doesn't hold a row's levels: its pinned columns' and the columns its row shows. Its
//! pick is the plain scan's.

use super::*;
use crate::plan::Column;
use crate::plan::typed::at;

/// LDR (immediate) T3 (`f8d0` | Rn, Rt 0, imm12 4) based on R1 and on SP [DDI0553 rB.z §C2.4.78 p.667]: an offset of
/// the base holds where the base is a register of its own, not SP, which the stack window aligns (`Column::Offset`).
fn plan_and_words() -> (Plan, usize, u32, u32) {
    let plan = Plan::new(at("LDR (immediate)", "T3"));
    let offset = plan
        .columns
        .iter()
        .position(|&c| c == Column::Offset)
        .expect("the column is in the plan");
    (plan, offset, 0xF8D1_0004, 0xF8DD_0004)
}

/// A word holds a pinned level of a column only where it shows it.
#[test]
fn a_word_that_drops_a_pinned_level_is_refused() {
    let (plan, offset, r1, sp) = plan_and_words();
    let cover = Cover::new(&plan);
    let mut pins = vec![None; plan.counts.len()];
    pins[offset] = Some(1);
    assert!(cover.holds_pins(r1, &pins));
    assert!(!cover.holds_pins(sp, &pins));
}

/// A word holds a row only where it shows each level the row shows of the other columns.
#[test]
fn a_word_that_drops_a_rows_level_is_refused() {
    let (plan, offset, r1, sp) = plan_and_words();
    let cover = Cover::new(&plan);
    let mut sets = vec![0; plan.counts.len()];
    sets[offset] = 1 << 1;
    let row = TreeRow {
        levels: vec![0; plan.counts.len()],
        sets,
        word: r1,
        held: Vec::new(),
        effect: None,
        classes: Vec::new(),
        own: false,
        rotations: Vec::new(),
    };
    assert!(cover.holds_row(&row, r1));
    assert!(!cover.holds_row(&row, sp));
}

/// The pick of the plain scan before the ranking: from `number` on, over the combinations of the pinned field level
/// that has the fewest, else over all, of those that hold `pins` the first strictly best in missing pairs with the
/// masked pins, counted from the missing pairs; the first that reaches the most a combination can show ends the scan.
fn scanned(cover: &Cover, pins: &[Option<usize>], number: usize) -> Option<usize> {
    let t = cover.plan;
    let fields = t.field_count();
    let pinned: Vec<(usize, usize)> = (0..pins.len())
        .filter_map(|c| pins[c].map(|l| (c, l)))
        .collect();
    let masked: Vec<&(usize, usize)> = pinned.iter().filter(|(c, _)| *c >= fields).collect();
    let with = |a: usize, x: usize| {
        let missing = masked
            .iter()
            .filter(|&&&(c, l)| cover.missing[t.index((a, x, c, l))]);
        missing.count()
    };
    let top = |a: usize| (0..t.counts[a]).map(|x| with(a, x)).max().unwrap_or(0);
    let most = fields * fields.saturating_sub(1) / 2 + (0..fields).map(top).sum::<usize>();
    let shortest = pinned
        .iter()
        .filter(|(c, _)| *c < fields)
        .map(|&(c, l)| &cover.by_level[c][l])
        .min_by_key(|list| list.len());
    let n = shortest.map_or(t.combos.len(), Vec::len);
    let mut best: Option<(usize, usize)> = None;
    for i in 0..n {
        let k = shortest.map_or((number + i) % n, |list| list[(number + i) % n]);
        let combo = &t.combos[k];
        if !pinned
            .iter()
            .all(|&(c, l)| combo.set(c, fields) >> l & 1 == 1)
        {
            continue;
        }
        let levels = (0..fields).flat_map(|a| bits(combo.columns[a]).map(move |x| (a, x)));
        let score = cover.scores[k] + levels.map(|(a, x)| with(a, x)).sum::<usize>();
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, k));
            if score >= most {
                break;
            }
        }
    }
    best.map(|(_, k)| k)
}

/// The row of `pins` of `cover`, its pick checked against the plain scan's.
fn checked_row(cover: &mut Cover, pins: &[Option<usize>]) -> Option<TreeRow> {
    let number = cover.rows.len();
    let plain = scanned(cover, pins, number);
    assert_eq!(
        cover.pick(pins, number),
        plain,
        "row {number}, pins {pins:?}"
    );
    cover.row(pins)
}

/// The rows of `plan` as [`Cover::rows`] picks them, each pick checked: a row of every combination of levels or of each
/// array row, then the seeded rows. The number of rows.
fn checked_picks(plan: &Plan) -> usize {
    let mut cover = Cover::new(plan);
    let counts = plan.counts.clone();
    let product: usize = counts.iter().product();
    if (1..=EVERY).contains(&product) {
        let mut levels = vec![0; counts.len()];
        loop {
            let pins: Vec<Option<usize>> = levels.iter().copied().map(Some).collect();
            let row = checked_row(&mut cover, &pins);
            cover.add(row);
            if !next(&mut levels, &counts) {
                break;
            }
        }
    } else {
        let large = cover.large();
        let sizes: Vec<usize> = large.iter().map(|&c| counts[c]).collect();
        let array = design(&sizes).into_iter().filter(|_| !large.is_empty());
        for levels in array {
            let mut pins = vec![None; counts.len()];
            for (&c, &l) in large.iter().zip(&levels) {
                pins[c] = Some(l);
            }
            let row = checked_row(&mut cover, &pins);
            let row = row.filter(|row| cover.new_pairs(row) > 0);
            cover.add(row);
        }
    }
    for seed in plan.all_pairs().collect::<Vec<Pair>>() {
        let at = plan.index(seed);
        if !cover.missing[at] {
            continue;
        }
        let (a, x, b, y) = seed;
        let mut pins = vec![None; counts.len()];
        (pins[a], pins[b]) = (Some(x), Some(y));
        let row = checked_row(&mut cover, &pins);
        cover.add(row.filter(|row| Cover::shows_pair(row, seed)));
        cover.take(at);
    }
    cover.rows.len()
}

/// The pick ranks the holders of its pins by their missing pairs capped at the most, then by their place in the scan:
/// the plain scan's first strictly best, for every row of the cover of UBFX T1, where a holder's count passes the most a
/// combination can show, so that the cap decides the pick. STRD (immediate) T1's cover is too long for a unit test on
/// the CI runners; its picks are the `committed` tests' (the human, 2026-12-10).
#[test]
fn the_ranked_pick_is_the_plain_scans_for_ubfx() {
    let rows = checked_picks(&Plan::new(at("UBFX", "T1")));
    assert!(rows > 0, "{rows}");
}

/// [`the_ranked_pick_is_the_plain_scans_for_ubfx`] for every row of the covers of AND (register)'s encodings.
#[test]
fn the_ranked_pick_is_the_plain_scans_for_and_register() {
    for encoding in ["T1", "T2"] {
        let rows = checked_picks(&Plan::new(at("AND (register)", encoding)));
        assert!(rows > 0, "{encoding}: {rows}");
    }
}
