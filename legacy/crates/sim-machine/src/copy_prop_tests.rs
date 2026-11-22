//! `Bus::copy` against a byte-wise reference (dma-batch.md "Concepts"): over random offsets and lengths
//! (one byte, page multiples, around page boundaries) the copy is made exactly when both spans lie in the memory
//! and do not overlap, makes the bytes of a byte-by-byte copy, and a refused copy leaves memory unchanged.

use proptest::prelude::*;

use super::*;

/// Pages of memory in the rig.
const PAGES: u32 = 4;
const SIZE: u32 = PAGES * PAGE;

/// An offset: anywhere, a page boundary, or just around one.
fn offset() -> impl Strategy<Value = u32> {
    prop_oneof![
        0..SIZE + 8,
        (0..=PAGES).prop_map(|p| p * PAGE),
        (1..=PAGES, 0..5u32).prop_map(|(p, d)| p * PAGE - d),
    ]
}

/// A length: short, one byte, a page multiple or a bit more or less.
fn length() -> impl Strategy<Value = u32> {
    prop_oneof![
        1..300u32,
        Just(1),
        (1..=PAGES).prop_map(|p| p * PAGE),
        (1..=PAGES, 0..5u32).prop_map(|(p, d)| p * PAGE + d - 2),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn the_bulk_copy_equals_a_bytewise_copy_or_is_refused_untouched(
        src in offset(), dst in offset(), len in length(),
    ) {
        let mut r = Rig::of(RegionKind::Ram, SIZE);
        for (i, b) in r.mem.mem.iter_mut().enumerate() {
            *b = u8::try_from((i * 13 + i / 251) % 256).unwrap_or(0);
        }
        let before = r.mem.mem.clone();
        let inside = src + len <= SIZE && dst + len <= SIZE;
        let apart = src + len <= dst || dst + len <= src;
        let made = r.copy(1, (BUS + src, BUS + dst), len);
        prop_assert_eq!(made, inside && apart);
        let mut expected = before;
        if made {
            for i in 0..len {
                expected[(dst + i) as usize] = expected[(src + i) as usize];
            }
        }
        prop_assert!(r.mem.mem == expected);
    }
}
