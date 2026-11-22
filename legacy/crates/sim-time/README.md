# sim-time

Read first: [Time model](../../specs/architecture/time-model.md)

Exact rational edge grids: the arithmetic under the clock forms of `sim_periph::time`. A clock's edges fall at
exact rational instants, each rounded up to a whole picosecond once, so rounding never accumulates.

```text
 Ratio { first, period, den }
   │ edge_instant(j), edges_through(t), first_at_or_after(t)
   │ divided(n, phase), ratio_from(origin, parent, n, m), after(t)
   ▼ edge_exact(j), exact_before_first(at), spacing()
 the processor clock's cycle times (sim-machine)
```

## Concepts
- [`Ratio`]: an edge grid at exact rational instants (edge `j` at `(first + j * period) / den` ps, rounded up
  once), reduced, with a period of at least 1 ps: the arithmetic of the clock forms of `sim_periph::time`. A grid
  whose period or denominator needs more than 64 bits, or whose period is below 1 ps, doesn't exist, so a clock
  built on it never ticks.

## How it works
Every operation is `u128`-exact: an edge's instant is a numerator over the grid's denominator, rounded up to whole
picoseconds only when an instant is asked for ([`Ratio::edge_instant`]). A divide or a ratio of a grid is again a
grid ([`Ratio::divided`], [`Ratio::ratio_from`]), so a chain of clock forms is one grid.

[`Ratio::edge_exact`], [`Ratio::exact_before_first`], and [`Ratio::spacing`] give the exact start and the spacing
of a run of edges, from which `sim-machine` makes the processor clock's cycle times without 128-bit arithmetic.

## Guarantees
- The integer path of a grid whose numbers fit 64 bits gives the instants and counts of the exact path (unit
  tests in `src/ratio_tests.rs`).

## Invariants not enforced by types
- **`ratio-reduced-den`**: a grid's reduced denominator is not 0: `Ratio::new` refuses a denominator of 0 and
  divides `first`, `period`, and `den` by their common divisor `g`, which divides `den` (`ratio.rs` `reduced_den`).
  Not enforced: the division runs on `u128` terms, and no standard type carries "nonzero" through a division by a
  divisor. Guard: `src/ratio_tests.rs` `new_reduces_and_refuses_zero_sub_picosecond_and_wide_grids` and
  `a_rational_grid_rounds_each_edge_up_once`, which read the reduced terms through `spacing()`. Exit: none planned,
  because the standard library has no nonzero division by a divisor, and the check costs one branch when a grid is
  built.

## Decisions
- Edge instants round up to whole picoseconds once, from the exact fraction. Why: a run split at any instant loses
  no edge, also when the period is not a whole number of picoseconds.
