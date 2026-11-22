use super::*;

fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

/// The spacing of `g` as plain numbers.
fn spacing(g: Ratio) -> (u64, u64) {
    let (period, den) = g.spacing();
    (period.get(), den.get())
}

#[test]
fn the_root_has_an_edge_every_picosecond() {
    let g = Ratio::ROOT;
    assert_eq!(g.edges_through(ps(0)), 0);
    assert_eq!(g.edges_through(ps(15)), 15);
    assert_eq!(g.edge_instant(0), Some(ps(1)));
    assert_eq!(g.edge_instant(9), Some(ps(10)));
}

#[test]
fn a_rational_grid_rounds_each_edge_up_once() {
    let g = Ratio::new(62_500, 62_500, 15).unwrap();
    assert_eq!(g.edge_instant(0), Some(ps(4_167)));
    assert_eq!(g.edge_instant(2), Some(ps(12_500)));
    assert_eq!(g.edges_through(ps(4_166)), 0);
    assert_eq!(g.edges_through(ps(4_167)), 1);
    assert_eq!(g.edges_through(ps(12_500)), 3);
    // no drift after 15 million edges: every 15th edge is a whole 62 500 ps
    assert_eq!(g.edge_instant(14_999_999), Some(ps(62_500_000_000)));
}

#[test]
fn new_reduces_and_refuses_zero_sub_picosecond_and_wide_grids() {
    assert_eq!(Ratio::new(4, 6, 2), Ratio::new(2, 3, 1));
    assert_eq!(Ratio::new(1, 0, 1), None);
    assert_eq!(Ratio::new(1, 1, 0), None);
    assert_eq!(Ratio::new(1, 1, 2), None, "half a picosecond");
    assert_eq!(Ratio::new(1, 1 << 64, 1), None, "a period past 64 bits");
    assert_eq!(
        Ratio::new(1, 5, 1 << 70),
        None,
        "a denominator past 64 bits"
    );
    assert!(Ratio::new(2, 1 << 64, 2).is_some(), "fits once reduced");
}

#[test]
fn an_edge_at_or_past_the_end_never_comes() {
    let g = Ratio::new(u128::from(u64::MAX), 1, 1).unwrap();
    assert_eq!(g.edge_instant(0), None, "Instant::MAX never comes");
    assert_eq!(Ratio::ROOT.edge_instant(u64::MAX), None, "past 64 bits");
    let wide = Ratio::new(u128::from(u64::MAX) * 2 - 1, 2, 2).unwrap();
    assert_eq!(wide.edge_instant(0), None);
    assert_eq!(
        Ratio::new(1 << 70, 1, 1).unwrap().edge_instant(0),
        None,
        "beyond 64 bits"
    );
    let huge = Ratio::new(u128::MAX - 1, 3, 1).unwrap();
    assert_eq!(huge.edge_instant(1), None, "past 128 bits");
}

/// An edge at 0 every picosecond counts `u64::MAX + 1` edges through `Instant::MAX`: the count saturates. A grid
/// with half-picosecond offsets (edges at 1, 2, .. rounded up from 0.5, 1.5, ..) counts `u64::MAX` there.
#[test]
fn a_count_through_the_end_of_time_saturates() {
    let g = Ratio::new(0, 1, 1).unwrap();
    assert_eq!(g.edges_through(Instant::MAX), u64::MAX);
    let wide = Ratio::new(1, 2, 2).unwrap();
    assert_eq!(spacing(wide), (2, 2), "the wide path");
    assert_eq!(wide.edges_through(Instant::MAX), u64::MAX);
}

#[test]
fn first_at_or_after_finds_an_edge_on_the_instant() {
    let g = Ratio::new(62_500, 62_500, 1).unwrap();
    assert_eq!(g.first_at_or_after(ps(0)), 62_500);
    assert_eq!(g.first_at_or_after(ps(62_500)), 62_500);
    assert_eq!(g.first_at_or_after(ps(62_501)), 125_000);
}

#[test]
fn after_moves_the_first_edge_past_the_instant() {
    let g = Ratio::new(10, 10, 1).unwrap();
    assert_eq!(Some(g.after(ps(25))), Ratio::new(30, 10, 1));
    assert_eq!(Some(g.after(ps(30))), Ratio::new(40, 10, 1));
    assert_eq!(g.after(ps(5)), g);
}

#[test]
fn divided_takes_every_nth_edge_from_its_phase() {
    let g = Ratio::new(10, 10, 1).unwrap();
    assert_eq!(g.divided(3, 0), Ratio::new(30, 30, 1));
    assert_eq!(g.divided(3, 2), Ratio::new(10, 30, 1));
    assert_eq!(
        g.divided(3, 7),
        Ratio::new(10, 30, 1),
        "a phase past the group counts as complete"
    );
    assert_eq!(g.divided(0, 0), None);
    let huge = Ratio::new(u128::MAX - 1, 3, 1).unwrap();
    assert_eq!(huge.divided(2, 0), None);
    assert_eq!(
        Ratio::new(1, u64::MAX.into(), 1)
            .unwrap()
            .divided(u64::MAX, 0),
        None,
        "a period past 64 bits"
    );
}

#[test]
fn ratio_from_starts_one_new_period_after_the_origin() {
    // HSI16 (62 500 ps) x 10: 6 250 ps from the origin at 125 000 ps
    let hsi16 = Ratio::new(62_500, 62_500, 1).unwrap();
    let pll = Ratio::ratio_from(125_000, hsi16, 10, 1).unwrap();
    assert_eq!(pll.edge_instant(0), Some(ps(131_250)));
    assert_eq!(pll.edge_instant(1), Some(ps(137_500)));
    assert_eq!(Ratio::ratio_from(0, hsi16, 0, 1), None);
    assert_eq!(Ratio::ratio_from(0, hsi16, 1, 0), None);
    assert_eq!(Ratio::ratio_from(u128::MAX, hsi16, 2, 1), None);
    assert_eq!(Ratio::ratio_from(u128::MAX - 1, Ratio::ROOT, 1, 2), None);
    assert_eq!(
        Ratio::ratio_from(0, Ratio::ROOT, 2, 1),
        None,
        "half a picosecond never ticks"
    );
}

#[test]
fn the_exact_edges_are_numerators_over_the_denominator() {
    // 62 500 / 15 ps per edge, edge 0 at 62 500 / 15 ps: reduced, 12 500 / 3.
    let g = Ratio::new(62_500, 62_500, 15).unwrap();
    assert_eq!(
        (g.edge_exact(0), g.edge_exact(2)),
        (Some(12_500), Some(37_500))
    );
    assert_eq!(
        g.edge_exact(u64::MAX),
        Some(12_500 + u128::from(u64::MAX) * 12_500)
    );
    let wide = Ratio::new(u128::MAX - 10, 20, 1).unwrap();
    assert_eq!(wide.edge_exact(1), None, "past 128 bits");
    assert_eq!(spacing(g), (12_500, 3));
    // One period before edge 0 is 0 ps.
    assert_eq!(g.exact_before_first(Instant::ZERO), Some(0));
    assert_eq!(g.exact_before_first(ps(1)), None, "not that instant");
    let early = Ratio::new(10, 20, 1).unwrap();
    assert_eq!(
        early.exact_before_first(Instant::ZERO),
        None,
        "edge 0 within the first period"
    );
}

/// Every integer grid with small numbers: the 64-bit path and the 128-bit path agree.
#[test]
fn the_integer_path_agrees_with_the_exact_path() {
    for first in 0..12u64 {
        for period in 1..7u64 {
            let g = Ratio::new(first.into(), period.into(), 1).unwrap();
            for t in (0..60).map(ps).chain([Instant::MAX]) {
                assert_eq!(
                    edges_through_narrow(first, period, t),
                    g.edges_through_wide(t)
                );
            }
            for j in 0..20 {
                assert_eq!(
                    edge_instant_narrow(first, period, j),
                    g.edge_instant_wide(j)
                );
            }
        }
    }
    assert_eq!(edge_instant_narrow(1, 2, u64::MAX), None);
    assert_eq!(edge_instant_narrow(u64::MAX, 1, 0), None);
    assert_eq!(edge_instant_narrow(u64::MAX, 1, 1), None);
}

#[test]
fn a_grid_packs_into_four_words_and_its_option_too() {
    assert_eq!(size_of::<Ratio>(), 32);
    assert_eq!(align_of::<Ratio>(), 8);
    assert_eq!(size_of::<Option<Ratio>>(), 32);
    let wide = (1u128 << 64) * 3 + 5;
    assert_eq!(Num::new(wide).get(), wide);
}

#[test]
fn a_snapshot_reads_back_only_a_reduced_grid() {
    let g = Ratio::new(62_500, 62_500, 15).unwrap();
    let json = serde_json::to_string(&g).unwrap();
    assert_eq!(serde_json::from_str::<Ratio>(&json).unwrap(), g);
    for bad in [
        r#"{"first":1,"period":0,"den":1}"#,
        r#"{"first":2,"period":2,"den":2}"#,
        r#"{"first":1,"period":1,"den":2}"#,
    ] {
        assert!(serde_json::from_str::<Ratio>(bad).is_err(), "{bad}");
    }
    assert!(serde_json::from_str::<Ratio>("[]").is_err());
}
