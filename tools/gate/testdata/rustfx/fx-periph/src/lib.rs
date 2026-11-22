//! RUSTFX peripheral crate: one function per mutation rule (tools/gate/test_mutants.py). The test's start commit has
//! only `untouched`; the item commit adds the rest, so only their mutants are in the diff.

/// Three times `x`; the unit test below kills its mutants and, when it fails, writes a proptest regression file
/// (rule G126: the run never changes the source tree).
pub fn triple(x: u32) -> u32 {
    x * 3
}

/// `x`, at most 100; only `fx-board`'s L3-style test checks it (rule G119).
pub fn clamp(x: u32) -> u32 {
    if x > 100 { 100 } else { x }
}

/// Counts up to `n`; the mutant `*=` of the step loops forever (rule G120).
pub fn count_to(n: u32) -> u32 {
    let mut i = 0;
    while i < n {
        i += 1;
    }
    i
}

/// Whether `x` is even; only a property test checks it, so its mutants survive the unit tests (rules G118c,
/// G123-G125).
pub fn is_even(x: u32) -> bool {
    x % 2 == 0
}

/// Unchanged since the start commit: never mutated (rule G118).
pub fn untouched(x: u32) -> u32 {
    x + 7
}

#[cfg(test)]
mod tests {
    #[test]
    fn triple_triples() {
        let got = super::triple(2);
        if got != 6 {
            // What proptest does on a failure: record the case under the crate's proptest-regressions/.
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/proptest-regressions/lib.txt");
            std::fs::write(path, format!("cc triple(2) = {got}\n")).unwrap();
        }
        assert_eq!(got, 6);
    }

    #[test]
    fn count_to_counts() {
        assert_eq!(super::count_to(3), 3);
    }

    /// A property test by the fixture's test classes (.config/nextest.toml): the mutation run leaves it out.
    #[test]
    fn props_is_even() {
        assert!(super::is_even(4) && !super::is_even(3));
    }

    #[test]
    fn untouched_adds_seven() {
        assert_eq!(super::untouched(1), 8);
    }
}
