//! Seeded random numbers, the same on every platform and forever, and the hash that seeds them from a name.

/// `SplitMix64`: small, and no crate whose stream could change.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// The generator of `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next 32 bits: the high half of [`Rng::next_u64`].
    pub fn next_u32(&mut self) -> u32 {
        u32::try_from(self.next_u64() >> 32).unwrap_or(u32::MAX)
    }

    /// A value in `0..n`, 0 for `n` 0.
    pub fn below(&mut self, n: u32) -> u32 {
        u32::try_from((u64::from(self.next_u32()) * u64::from(n)) >> 32).unwrap_or(0)
    }

    /// True with probability `percent` / 100.
    pub fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    /// One of `items`, which isn't empty.
    pub fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        let n = u32::try_from(items.len()).unwrap_or(u32::MAX);
        items[usize::try_from(self.below(n)).unwrap_or(0)]
    }
}

/// The FNV-1a hash of `text`, which mixes a class's name into the seed.
#[must_use]
pub fn hash(text: &str) -> u64 {
    Fnv::new().add(text).finish()
}

/// [`hash`] in parts: the hash of a text continued by the next part, without building the whole text.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fnv(u64);

impl Fnv {
    /// The hash of no text.
    pub(crate) const fn new() -> Self {
        Self(0xCBF2_9CE4_8422_2325)
    }

    /// The hash continued by the bytes of `text`.
    pub(crate) fn add(self, text: &str) -> Self {
        Self(text.bytes().fold(self.0, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
        }))
    }

    /// The hash.
    pub(crate) const fn finish(self) -> u64 {
        self.0
    }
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
    fn names_hash_apart() {
        assert_eq!(hash(""), 0xCBF2_9CE4_8422_2325);
        assert_ne!(hash("a"), hash("b"));
    }
    /// The published FNV-1a values of 64 bits (Noll's test vectors).
    #[test]
    fn a_hash_is_fnv_1a() {
        assert_eq!(hash("a"), 0xAF63_DC4C_8601_EC8C);
        assert_eq!(hash("foobar"), 0x8594_4171_F739_67E8);
    }
}
