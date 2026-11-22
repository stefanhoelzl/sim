//! The guest memory's direct paths against its byte-wise ones, over size, alignment, page crossing and the machine
//! bits of the pages: the direct memory path's `fast_load` / `fast_store` (machine-description.md "Access path") must read and
//! write the bytes `read` / `write` do, and miss exactly where an access of generated code takes the slow path.

use proptest::prelude::*;
use sim_engine::{Engine, EngineConfig, PageBits, RegionKind};
use sim_types::{Size, StateLayout, StateSlot};

const RAM: u32 = 0x2000_0000;
/// Four pages: whole 4 KiB units at either page size the engine measures (a region is whole units).
const RAM_PAGES: u32 = 4;
const ROM: u32 = 0x0800_0000;
/// Two 4 KiB units of flash.
const ROM_PAGES: u32 = 0x2000 >> sim_engine::PAGE_BITS;
/// One JIT page.
const PAGE: u32 = 1 << sim_engine::PAGE_BITS;

/// An engine with RAM and flash holding a byte pattern, the RAM pages with `bits`.
fn engine(bits: &[PageBits]) -> Engine<u32, u8, u8, u32> {
    let slot = StateSlot {
        name: "r",
        offset: 0,
        width: 4,
    };
    let layout = StateLayout::from_vec(vec![slot]).unwrap();
    let mut e = Engine::new(
        sim_types::LayoutOf::fit(layout).unwrap(),
        EngineConfig::default(),
        sim_engine::testing::no_hooks(),
    );
    e.add_region(RAM, RAM_PAGES * PAGE, RegionKind::Ram)
        .unwrap();
    e.add_region(ROM, ROM_PAGES * PAGE, RegionKind::Rom)
        .unwrap();
    for (base, pages) in [(RAM, RAM_PAGES), (ROM, ROM_PAGES)] {
        let pattern: Vec<u8> = (0..pages * PAGE)
            .map(|i| u8::try_from((i.wrapping_mul(7) >> 2) & 0xFF).unwrap() ^ 0x5A)
            .collect();
        assert!(e.write_memory(base, &pattern));
    }
    for (page, &b) in (0..).zip(bits) {
        e.set_page_bits(RAM + page * PAGE, b);
    }
    e
}

fn bytes(e: &Engine<u32, u8, u8, u32>, addr: u32, n: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; n];
    e.memory().read(addr, &mut b).then_some(b)
}

fn page_bits() -> impl Strategy<Value = PageBits> {
    prop_oneof![
        Just(PageBits::Fast),
        Just(PageBits::SlowStore),
        Just(PageBits::SlowAccess)
    ]
}

fn size() -> impl Strategy<Value = Size> {
    prop_oneof![Just(Size::Byte), Just(Size::Half), Just(Size::Word)]
}

/// One beat: store or load, in RAM or flash, at an offset that may run past the region or into the next page.
#[derive(Clone, Debug)]
struct Beat {
    store: bool,
    flash: bool,
    offset: u32,
    size: Size,
    value: u32,
}

/// An offset into the RAM: anywhere (also past the region), or within a few bytes of a page boundary.
fn offset() -> impl Strategy<Value = u32> {
    prop_oneof![
        0..(RAM_PAGES * PAGE + 8),
        (1..=RAM_PAGES, 0..16u32).prop_map(|(k, d)| k * PAGE - 8 + d),
    ]
}

fn beat() -> impl Strategy<Value = Beat> {
    (any::<bool>(), any::<bool>(), offset(), size(), any::<u32>()).prop_map(
        |(store, flash, offset, size, value)| Beat {
            store,
            flash,
            offset,
            size,
            value,
        },
    )
}

proptest! {
    /// A hit reads or writes exactly the bytes of `read` / `write`; a miss touches nothing. A load misses iff its
    /// page has no memory or `SLOW_ACCESS`, or it runs into a page without memory or with `SLOW_ACCESS`; a store
    /// also iff its page is flash or not plain, or it runs into a page that is not plain.
    #[test]
    fn fast_load_and_store_follow_read_and_write_where_the_page_test_passes(
        bits in prop::collection::vec(page_bits(), RAM_PAGES as usize),
        beats in prop::collection::vec(beat(), 1..40),
    ) {
        let mut e = engine(&bits);
        for b in beats {
            let len = b.size.bytes();
            let n = len as usize;
            let base = if b.flash { ROM } else { RAM };
            let pages = if b.flash { ROM_PAGES } else { RAM_PAGES };
            let addr = base + b.offset;
            let (page, last) = (b.offset / PAGE, (b.offset + len - 1) / PAGE);
            let bit_of = |p: u32| if b.flash { PageBits::Fast } else { bits.get(p as usize).copied().unwrap_or(PageBits::Fast) };
            let in_region = |p: u32| p < pages;
            let crossing = page != last;
            let before = bytes(&e, addr, n);
            let hit = if b.store {
                let plain = |p: u32| !b.flash && in_region(p) && bit_of(p) == PageBits::Fast;
                plain(page) && (!crossing || plain(last))
            } else {
                in_region(page)
                    && bit_of(page) != PageBits::SlowAccess
                    && (!crossing || (in_region(last) && bit_of(last) != PageBits::SlowAccess))
            };
            if b.store {
                let written = e.fast_store(addr, b.size, b.value);
                prop_assert_eq!(written, hit, "{:?} bits {:?}", b, bits);
                let after = bytes(&e, addr, n);
                if hit {
                    prop_assert_eq!(after.unwrap(), b.value.to_le_bytes()[..n].to_vec());
                } else {
                    prop_assert_eq!(after, before, "a miss writes nothing");
                }
            } else {
                let loaded = e.memory().fast_load(addr, b.size);
                prop_assert_eq!(loaded.is_some(), hit, "{:?} bits {:?}", b, bits);
                if let Some(v) = loaded {
                    let mut le = [0; 4];
                    le[..n].copy_from_slice(&before.unwrap());
                    prop_assert_eq!(v, u32::from_le_bytes(le));
                }
            }
        }
    }
}

/// An access of `data.len()` bytes (0 to 8) at `offset` into the RAM, a write of `data` or a read.
#[derive(Clone, Debug)]
struct Access {
    write: bool,
    offset: u32,
    data: [u8; 8],
    len: usize,
}

fn access() -> impl Strategy<Value = Access> {
    (any::<bool>(), offset(), any::<[u8; 8]>(), 0..=8usize).prop_map(
        |(write, offset, data, len)| Access {
            write,
            offset,
            data,
            len,
        },
    )
}

proptest! {
    /// `read` and `write` of up to four bytes inside a page (one lookup, a sized access) agree with the page-by-page
    /// path on every length, alignment and page crossing, and past the region (nothing read or written): the
    /// RAM, read in one piece (page by page), always equals a byte model of it.
    #[test]
    fn small_reads_and_writes_agree_with_the_chunked_path(accesses in prop::collection::vec(access(), 1..60)) {
        let mut e = engine(&[]);
        let size = (RAM_PAGES * PAGE) as usize;
        let mut model = bytes(&e, RAM, size).unwrap();
        for a in accesses {
            let off = a.offset as usize;
            let ok = a.len == 0 || off + a.len <= size;
            if a.write {
                prop_assert_eq!(e.write_memory(RAM + a.offset, &a.data[..a.len]), ok, "{:?}", a);
                if ok && a.len > 0 {
                    model[off..off + a.len].copy_from_slice(&a.data[..a.len]);
                }
            } else {
                let mut out = [0xEE; 8];
                prop_assert_eq!(e.memory().read(RAM + a.offset, &mut out[..a.len]), ok, "{:?}", a);
                let expected = if ok && a.len > 0 { model[off..off + a.len].to_vec() } else { vec![0xEE; a.len] };
                prop_assert_eq!(&out[..a.len], &expected[..], "{:?}", a);
            }
            prop_assert!(bytes(&e, RAM, size).unwrap() == model, "{:?}", a);
        }
    }
}
