//! Seeded, platform-independent random numbers with an edge-value bias for operand generation.

/// `SplitMix64`: tiny, fast and stable across platforms and crate versions (vectors must be reproducible from
/// their seed forever, so no external RNG crate whose stream could change).
#[derive(Clone, Debug)]
pub(crate) struct Rng(u64);

/// Operand values that hit flag, carry, overflow, saturation and sign boundaries.
pub(crate) const EDGE_VALUES: [u32; 24] = [
    0,
    1,
    2,
    0x7F,
    0x80,
    0xFF,
    0x100,
    0x7FFF,
    0x8000,
    0xFFFF,
    0x1_0000,
    0x7FFF_FFFF,
    0x8000_0000,
    0x8000_0001,
    0xFFFF_FFFF,
    0xFFFF_FFFE,
    0x7FFF_8000,
    0x8000_7FFF,
    0x7F7F_7F7F,
    0x8080_8080,
    0xFFFF_0000,
    0x0000_FFFF_u32.rotate_left(8),
    0x00FF_00FF,
    0xFF00_FF00,
];

/// Single-precision operand values at the boundaries of the arithmetic: signed zeros, the smallest and largest
/// subnormals and normals, infinities, quiet and signaling NaNs with payloads, small integers and the
/// powers of two at which integers stop being exact (rounding ties, int conversion limits).
pub(crate) const FP_EDGE_VALUES: [u32; 32] = [
    0x0000_0000, // +0
    0x8000_0000, // -0
    0x0000_0001, // min subnormal
    0x8000_0001,
    0x007F_FFFF, // max subnormal
    0x807F_FFFF,
    0x0080_0000, // min normal
    0x8080_0000,
    0x7F7F_FFFF, // max normal
    0xFF7F_FFFF,
    0x7F80_0000, // +inf
    0xFF80_0000, // -inf
    0x7FC0_0000, // default NaN
    0xFFC0_0000,
    0x7FC0_0001, // quiet NaN with payload
    0x7FA5_A5A5, // quiet NaN with payload
    0x7F80_0001, // signaling NaN, smallest payload
    0xFF80_0001,
    0x7FBF_FFFF, // signaling NaN, largest payload
    0x7FA0_0000, // signaling NaN
    0x3F80_0000, // 1.0
    0xBF80_0000, // -1.0
    0x3F00_0000, // 0.5
    0x4000_0000, // 2.0
    0x3FC0_0000, // 1.5
    0x4B00_0000, // 2^23
    0x4B80_0000, // 2^24
    0x4F00_0000, // 2^31
    0xCF00_0000, // -2^31
    0x4F80_0000, // 2^32
    0x4EFF_FFFF, // just below 2^31
    0x3F7F_FFFF, // just below 1.0
];

/// The FPSCR bits a Cortex-M33 implements: N Z C V, AHP, DN, FZ, `RMode`, IDC and the five cumulative flags
/// (`sim_isa_thumb::fp::FPSCR_BITS`; the harness does not depend on the front-end).
const FPSCR_BITS: u32 = 0xF7C0_009F;

impl Rng {
    /// Creates a generator from a seed.
    #[must_use]
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Next 64 random bits.
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Next 32 random bits.
    pub(crate) fn next_u32(&mut self) -> u32 {
        u32::try_from(self.next_u64() >> 32).unwrap_or(0)
    }

    /// Uniform value in `0..n` (`n > 0`; returns 0 for `n == 0`).
    pub(crate) fn below(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        u32::try_from((u64::from(self.next_u32()) * u64::from(n)) >> 32).unwrap_or(0)
    }

    /// True with probability `percent` / 100.
    pub(crate) fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    /// Picks one element of a non-empty slice.
    pub(crate) fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        let n = u32::try_from(items.len()).unwrap_or(u32::MAX);
        items[usize::try_from(self.below(n)).unwrap_or(0)]
    }

    /// An operand value: edge values, edges plus/minus a small delta, small values or uniform bits.
    pub(crate) fn operand(&mut self) -> u32 {
        match self.below(10) {
            0..=3 => self.pick(&EDGE_VALUES),
            4 | 5 => {
                let delta = self.below(5) + 1;
                let edge = self.pick(&EDGE_VALUES);
                if self.chance(50) {
                    edge.wrapping_add(delta)
                } else {
                    edge.wrapping_sub(delta)
                }
            }
            6 => self.below(33),
            _ => self.next_u32(),
        }
    }

    /// A single-precision operand: an edge value, an edge value a few ulps away, a value with a random
    /// exponent near 1.0 (so that sums and products cancel and round), or uniform bits.
    pub(crate) fn fp_operand(&mut self) -> u32 {
        match self.below(10) {
            0..=3 => self.pick(&FP_EDGE_VALUES),
            4 | 5 => {
                let delta = self.below(4) + 1;
                let edge = self.pick(&FP_EDGE_VALUES);
                if self.chance(50) {
                    edge.wrapping_add(delta)
                } else {
                    edge.wrapping_sub(delta)
                }
            }
            6 | 7 => {
                // sign, exponent 0x70..=0x8F (2^-15 .. 2^16), random mantissa
                let exponent = 0x70 + self.below(0x20);
                (self.next_u32() & 0x807F_FFFF) | exponent << 23
            }
            _ => self.next_u32(),
        }
    }

    /// An FPSCR value: `RMode`, FZ, DN, AHP, NZCV and the cumulative flags, random; one time in four only the
    /// control bits (`RMode`, FZ, DN, AHP) so that flag-setting is visible.
    pub(crate) fn fpscr(&mut self) -> u32 {
        let bits = self.next_u32() & FPSCR_BITS;
        if self.chance(25) {
            bits & 0x07C0_0000
        } else {
            bits
        }
    }

    /// An FPDSCR value: AHP, DN, FZ and `RMode`.
    pub(crate) fn fpdscr(&mut self) -> u32 {
        self.next_u32() & 0x07C0_0000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_is_stable() {
        let mut r = Rng::new(0);
        assert_eq!(r.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(Rng::new(7).next_u32(), Rng::new(7).next_u32());
    }

    #[test]
    fn below_and_chance_stay_in_range() {
        let mut r = Rng::new(1);
        assert_eq!(r.below(0), 0);
        for _ in 0..1000 {
            assert!(r.below(7) < 7);
        }
        assert!(!r.chance(0));
        assert!(r.chance(100));
    }

    #[test]
    fn operand_covers_all_kinds() {
        let mut r = Rng::new(3);
        let values: Vec<u32> = (0..2000).map(|_| r.operand()).collect();
        assert!(values.iter().any(|v| EDGE_VALUES.contains(v)));
        assert!(values.iter().any(|v| *v <= 32));
        assert!(
            values
                .iter()
                .any(|v| !EDGE_VALUES.contains(v) && *v > 0x100_0000)
        );
        assert_eq!(r.pick(&[5]), 5);
    }

    #[test]
    fn fp_operand_covers_all_kinds() {
        let mut r = Rng::new(4);
        let values: Vec<u32> = (0..4000).map(|_| r.fp_operand()).collect();
        assert!(values.iter().any(|v| FP_EDGE_VALUES.contains(v)));
        let near = |v: &u32| {
            !FP_EDGE_VALUES.contains(v)
                && FP_EDGE_VALUES
                    .iter()
                    .any(|e| v.wrapping_sub(*e).wrapping_add(4) <= 8)
        };
        assert!(values.iter().any(near));
        // a random mantissa below an exponent in the canceling range
        let in_range = |v: &u32| (0x70..0x90).contains(&(v >> 23 & 0xFF)) && v & 0x7F_FFFF > 0xFFF;
        assert!(values.iter().any(in_range));
        assert!(
            values
                .iter()
                .any(|v| v >> 23 & 0xFF == 0xFF && v & 0x7F_FFFF > 0x1000)
        );
    }

    #[test]
    fn fpscr_and_fpdscr_use_implemented_bits_only() {
        let mut r = Rng::new(5);
        let values: Vec<u32> = (0..400).map(|_| r.fpscr()).collect();
        assert!(values.iter().all(|v| v & !FPSCR_BITS == 0));
        assert!(values.iter().any(|v| v & 0x9F != 0), "cumulative flags");
        assert!(
            values.iter().any(|v| v & 0x9F == 0 && v >> 22 & 0x1F != 0),
            "control bits only"
        );
        assert!((0..100).all(|_| r.fpdscr() & !0x07C0_0000 == 0));
    }
}
