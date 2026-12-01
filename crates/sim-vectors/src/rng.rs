//! Seeded random numbers, the same on every platform and forever (a vector file names its seed), and operand values
//! biased to the edges of the arithmetic.

/// `SplitMix64`: small, and no crate whose stream could change.
#[derive(Clone, Debug)]
pub(crate) struct Rng(u64);

/// Operand values at the edges of flags, carries, overflow, saturation, signs, and shift amounts.
pub(crate) const EDGES: [u32; 28] = [
    0,
    1,
    2,
    31,
    32,
    33,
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
    0x00FF_FF00,
    0x00FF_00FF,
    0xFF00_FF00,
    0xFFFF_FFE0,
];

impl Rng {
    /// The generator of `seed`.
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 bits.
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next 32 bits: the high half of [`Rng::next_u64`].
    pub(crate) fn next_u32(&mut self) -> u32 {
        u32::try_from(self.next_u64() >> 32).unwrap_or(u32::MAX)
    }

    /// A value in `0..n`, 0 for `n` 0.
    pub(crate) fn below(&mut self, n: u32) -> u32 {
        u32::try_from((u64::from(self.next_u32()) * u64::from(n)) >> 32).unwrap_or(0)
    }

    /// True with probability `percent` / 100.
    pub(crate) fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    /// One of `items`, which isn't empty.
    pub(crate) fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        let n = u32::try_from(items.len()).unwrap_or(u32::MAX);
        items[usize::try_from(self.below(n)).unwrap_or(0)]
    }

    /// An operand: an edge value, one a few away from an edge, a small value, or uniform bits.
    pub(crate) fn operand(&mut self) -> u32 {
        match self.below(10) {
            0..=3 => self.pick(&EDGES),
            4 | 5 => {
                let delta = self.below(5) + 1;
                let edge = self.pick(&EDGES);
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
}

/// The FNV-1a hash of `text`, which mixes a class's name into the seed.
pub(crate) fn hash(text: &str) -> u64 {
    text.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stream_of_a_seed_never_changes() {
        // SplitMix64's first outputs for seed 0 (Vigna's reference implementation).
        let mut rng = Rng::new(0);
        assert_eq!(rng.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(rng.next_u64(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(Rng::new(0).next_u32(), 0xE220_A839);
    }

    #[test]
    fn below_chance_and_pick_stay_in_range() {
        let mut rng = Rng::new(3);
        assert_eq!(rng.below(0), 0);
        let draws: Vec<u32> = (0..1000).map(|_| rng.below(5)).collect();
        assert!(draws.iter().all(|&d| d < 5));
        assert!((0..5).all(|v| draws.contains(&v)));
        assert!(!(0..100).any(|_| rng.chance(0)));
        assert!((0..100).all(|_| rng.chance(100)));
        let picks: Vec<char> = (0..100).map(|_| rng.pick(&['a', 'b'])).collect();
        assert!(picks.contains(&'a') && picks.contains(&'b'));
    }

    #[test]
    fn operands_are_biased_to_the_edges() {
        let mut rng = Rng::new(5);
        let draws: Vec<u32> = (0..2000).map(|_| rng.operand()).collect();
        let edges = draws.iter().filter(|d| EDGES.contains(d)).count();
        assert!(edges > 600, "{edges}");
        let near = draws
            .iter()
            .filter(|d| {
                EDGES.iter().any(|e| {
                    (1..=5).contains(&e.wrapping_sub(**d)) || (1..=5).contains(&d.wrapping_sub(*e))
                })
            })
            .count();
        assert!(near > 200, "{near}");
        assert!(
            draws
                .iter()
                .any(|d| d.count_ones() > 8 && !EDGES.contains(d))
        );
    }

    #[test]
    fn names_hash_apart() {
        assert_eq!(hash(""), 0xCBF2_9CE4_8422_2325);
        assert_ne!(hash("a"), hash("b"));
    }

    /// 8 to 25 is farther than 5 from every edge: small values, and uniform bits by a small chance.
    #[test]
    fn a_tenth_of_the_operands_are_small() {
        let mut rng = Rng::new(5);
        let small = (0..2000)
            .filter(|_| (8..26).contains(&rng.operand()))
            .count();
        assert!(small > 50, "{small}");
    }

    /// The published FNV-1a values of 64 bits (Noll's test vectors).
    #[test]
    fn a_hash_is_fnv_1a() {
        assert_eq!(hash("a"), 0xAF63_DC4C_8601_EC8C);
        assert_eq!(hash("foobar"), 0x8594_4171_F739_67E8);
    }
}
