//! Exact rational edge grids: the arithmetic under the clock forms of `sim_periph::time`.

use std::num::NonZeroU64;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sim_types::Instant;

/// An edge grid at exact rational instants: edge `j` (from 0) falls at `(first + j * period) / den` ps, rounded
/// up to a whole picosecond once.
///
/// The fraction is reduced, so two grids with the same edges compare equal. The period is at least 1 ps
/// (`period >= den`), so no two edges share an instant; a grid that would break this does not exist
/// ([`Ratio::new`] gives `None`), and neither does one whose period or denominator needs more than 64 bits.
/// A grid is 32 bytes with an 8-byte alignment, and an `Option<Ratio>` is no larger.
///
/// ```
/// use sim_time::Ratio;
/// use sim_types::Instant;
///
/// // 62 500 / 15 ps per edge: 4 166.67 ps, each edge rounded up once.
/// let g = Ratio::new(62_500, 62_500, 15).unwrap();
/// assert_eq!(g.edge_instant(0), Some(Instant::from_ps(4_167)));
/// assert_eq!(g.edge_instant(2), Some(Instant::from_ps(12_500)));
/// assert_eq!(g.edges_through(Instant::from_ps(12_500)), 3);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ratio {
    first: Num,
    period: NonZeroU64,
    den: NonZeroU64,
}

/// A 128-bit numerator held as two 64-bit halves, so that a grid needs no 16-byte alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Num {
    lo: u64,
    hi: u64,
}

impl Num {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the two halves of the value: its low and its high 64 bits"
    )]
    const fn new(v: u128) -> Self {
        Self {
            lo: v as u64,
            hi: (v >> 64) as u64,
        }
    }

    const fn get(self) -> u128 {
        ((self.hi as u128) << 64) | self.lo as u128
    }
}

/// The denominator of a grid after dividing it by a divisor of it, which is not 0.
fn reduced_den(den: u64) -> NonZeroU64 {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: ratio-reduced-den a nonzero denominator divided by one of its divisors \
                  is at least 1"
    )]
    NonZeroU64::new(den).expect("a reduced denominator is not 0")
}

const fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

impl Ratio {
    /// The root clock's grid: an edge every picosecond from 1 ps on, so its count at instant `t` is `t`.
    pub const ROOT: Self = Self {
        first: Num::new(1),
        period: NonZeroU64::MIN,
        den: NonZeroU64::MIN,
    };

    /// The grid with edge `j` at `(first + j * period) / den` ps, reduced; `None` if `period` or `den` is 0,
    /// the period is below 1 ps, or the reduced period or denominator needs more than 64 bits.
    #[must_use]
    pub fn new(first: u128, period: u128, den: u128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        // A `period` of 0 stays 0 and is no `NonZeroU64`.
        let g = gcd(gcd(period, den), first);
        let (period, den) = (
            NonZeroU64::new(u64::try_from(period / g).ok()?)?,
            reduced_den(u64::try_from(den / g).ok()?),
        );
        (period >= den).then_some(Self {
            first: Num::new(first / g),
            period,
            den,
        })
    }

    /// The number of edges at or before `t`.
    #[inline]
    #[must_use]
    pub fn edges_through(self, t: Instant) -> u64 {
        match self.narrow() {
            Some(first) => edges_through_narrow(first, self.period.get(), t),
            None => self.edges_through_wide(t),
        }
    }

    /// The instant of edge `j`, rounded up to a whole picosecond; `None` at or past `Instant::MAX`, an instant
    /// that never comes.
    #[inline]
    #[must_use]
    pub fn edge_instant(self, j: u64) -> Option<Instant> {
        match self.narrow() {
            Some(first) => edge_instant_narrow(first, self.period.get(), j),
            None => self.edge_instant_wide(j),
        }
    }

    /// The exact instant of the first edge at or after `t`, as a numerator over the grid's denominator.
    #[must_use]
    pub fn first_at_or_after(self, t: Instant) -> u128 {
        match t.as_ps().checked_sub(1) {
            Some(before) => self.next_num(Instant::from_ps(before)),
            None => self.first.get(),
        }
    }

    /// The same grid from its first edge after `t` on.
    #[must_use]
    pub fn after(self, t: Instant) -> Self {
        Self {
            first: Num::new(self.next_num(t)),
            ..self
        }
    }

    /// One edge for every `n` edges of this grid, `phase` of them already counted toward the first one; `None`
    /// for `n == 0`.
    #[must_use]
    pub fn divided(self, n: u64, phase: u64) -> Option<Self> {
        let skip = n.checked_sub(1)?.saturating_sub(phase);
        Self::new(
            self.edge_num(skip)?,
            self.period_wide() * u128::from(n),
            u128::from(self.den.get()),
        )
    }

    /// `n` edges for every `m` edges of `parent`, from the exact origin `origin / parent.den` on: the first edge
    /// falls one new period after the origin. `None` for `n == 0` or `m == 0`.
    #[must_use]
    pub fn ratio_from(origin: u128, parent: Self, n: u64, m: u64) -> Option<Self> {
        let (n, m) = (u128::from(n), u128::from(m));
        let period = parent.period_wide() * m;
        let first = origin.checked_mul(n)?.checked_add(period)?;
        Self::new(first, period, u128::from(parent.den.get()) * n)
    }

    /// The spacing of the edges, `period / den` ps, as `(period, den)`: both nonzero.
    #[must_use]
    pub const fn spacing(self) -> (NonZeroU64, NonZeroU64) {
        (self.period, self.den)
    }

    /// The exact instant of edge `j` as a numerator over the grid's denominator (with [`Ratio::spacing`], the
    /// start of the cycle times of a clock whose cycle is edge `j`); `None` past 128 bits.
    ///
    /// ```
    /// use sim_time::Ratio;
    ///
    /// let g = Ratio::new(62_500, 62_500, 15).unwrap();
    /// // Reduced: 12 500 / 3 ps per edge, edge 2 at 37 500 / 3 ps.
    /// assert_eq!(g.edge_exact(2), Some(37_500));
    /// let (period, den) = g.spacing();
    /// assert_eq!((period.get(), den.get()), (12_500, 3));
    /// ```
    #[must_use]
    pub fn edge_exact(self, j: u64) -> Option<u128> {
        self.edge_num(j)
    }

    /// The exact instant one period before edge 0 as a numerator over the grid's denominator, if that instant
    /// is `at` (a clock anchored at `at` whose next edge comes a full period later); else `None`.
    #[must_use]
    pub fn exact_before_first(self, at: Instant) -> Option<u128> {
        let exact = self.first.get().checked_sub(self.period_wide())?;
        let at_num = u128::from(at.as_ps()) * u128::from(self.den.get());
        (exact == at_num).then_some(exact)
    }

    const fn period_wide(self) -> u128 {
        self.period.get() as u128
    }

    /// The exact instant of edge `j` as a numerator over the grid's denominator; `None` past 128 bits.
    fn edge_num(self, j: u64) -> Option<u128> {
        (self.first.get()).checked_add(u128::from(j) * self.period_wide())
    }

    /// The numerator of the first edge after `t`: `first` itself or at most `t * den + period`, below 2^128 for
    /// every grid [`Ratio::new`] accepts, so the saturating sum is exact.
    fn next_num(self, t: Instant) -> u128 {
        (self.first.get()).saturating_add(u128::from(self.edges_through(t)) * self.period_wide())
    }

    /// `first` when the grid has whole-picosecond edges that fit 64 bits: the integer path.
    #[inline]
    const fn narrow(self) -> Option<u64> {
        if self.den.get() == 1 && self.first.hi == 0 {
            Some(self.first.lo)
        } else {
            None
        }
    }

    fn edges_through_wide(self, t: Instant) -> u64 {
        let td = u128::from(t.as_ps()) * u128::from(self.den.get());
        match td.checked_sub(self.first.get()) {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "(t * den - first) / period is at most t, a 64-bit value: the period is at least den"
            )]
            Some(d) => ((d / self.period_wide()) as u64).saturating_add(1),
            None => 0,
        }
    }

    fn edge_instant_wide(self, j: u64) -> Option<Instant> {
        let ps = self.edge_num(j)?.div_ceil(u128::from(self.den.get()));
        u64::try_from(ps)
            .ok()
            .filter(|&p| p != u64::MAX)
            .map(Instant::from_ps)
    }
}

fn edges_through_narrow(first: u64, period: u64, t: Instant) -> u64 {
    match t.as_ps().checked_sub(first) {
        Some(d) => (d / period).saturating_add(1),
        None => 0,
    }
}

fn edge_instant_narrow(first: u64, period: u64, j: u64) -> Option<Instant> {
    let ps = j.checked_mul(period)?.checked_add(first)?;
    (ps != u64::MAX).then_some(Instant::from_ps(ps))
}

/// A grid as a snapshot holds it, with its numerator whole.
#[derive(Serialize, Deserialize)]
#[serde(rename = "Ratio")]
struct Parts {
    first: u128,
    period: u64,
    den: u64,
}

impl Serialize for Ratio {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (period, den) = self.spacing();
        Parts {
            first: self.first.get(),
            period: period.get(),
            den: den.get(),
        }
        .serialize(serializer)
    }
}

/// Reads only a grid [`Ratio::new`] accepts, in reduced form, so a snapshot never holds a grid with a zero or
/// sub-picosecond period.
impl<'de> Deserialize<'de> for Ratio {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let p = Parts::deserialize(deserializer)?;
        Self::new(p.first, u128::from(p.period), u128::from(p.den))
            .filter(|r| r.first.get() == p.first && r.period.get() == p.period)
            .ok_or_else(|| {
                D::Error::custom("not a reduced edge grid with a period of at least 1 ps")
            })
    }
}

#[cfg(test)]
#[path = "ratio_tests.rs"]
mod tests;
