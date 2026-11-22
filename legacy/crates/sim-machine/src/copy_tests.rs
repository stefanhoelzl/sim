//! The bulk copy of a bus master (`Bus::copy`, dma-batch.md "Memory side"), on the rig of the direct memory path
//! tests.

use super::*;

/// Fills the rig's memory with a pattern that tells every byte's place.
fn pattern(r: &mut Rig) {
    for (i, b) in r.mem.mem.iter_mut().enumerate() {
        *b = u8::try_from((i * 7 + 3) % 251).unwrap_or(0);
    }
}

/// A master's bulk copy over guest memory its entries cover makes the bytes the single accesses would, learns
/// the entries on its own, and does not use the CPU's page test.
#[test]
fn a_masters_bulk_copy_moves_the_bytes_through_entries_it_learns() {
    let mut r = Rig::new();
    pattern(&mut r);
    let before = r.mem.mem.clone();
    assert_eq!(r.entry(), MasterPage::Nothing);
    assert!(r.copy(1, (BUS + 16, BUS + 512), 100));
    assert!(matches!(r.entry(), MasterPage::Host(_)));
    assert_eq!(r.mem.mem[512..612], before[16..116]);
    assert_eq!(r.mem.mem[..512], before[..512], "nothing before it");
    assert_eq!(r.mem.mem[612..], before[612..], "nothing after it");
    assert_eq!(r.paths().0, 0, "never the page test");
}

/// A span over several pages, with source and destination at different offsets in their pages, is cut at every
/// page boundary of either and copied whole.
#[test]
fn a_bulk_copy_over_page_boundaries_is_copied_whole() {
    let mut r = Rig::of(RegionKind::Ram, 3 * PAGE);
    pattern(&mut r);
    let before = r.mem.mem.clone();
    // From inside the first page into the second; to the middle of the second page and into the third.
    let (dst, len) = (3 * PAGE / 2 - 144, PAGE + PAGE / 4 - 120);
    assert!(r.copy(1, (BUS + 1, BUS + dst), len));
    let (dst, len, end) = (dst as usize, len as usize, (dst + len) as usize);
    assert_eq!(r.mem.mem[dst..end], before[1..=len]);
    assert_eq!(r.mem.mem[..dst], before[..dst]);
    assert_eq!(r.mem.mem[end..], before[end..]);
}

/// Spans that overlap in the guest bytes they reach are refused with nothing done (the single accesses are
/// exact on overlap), whichever comes first; adjacent spans are no overlap.
#[test]
fn a_bulk_copy_over_overlapping_spans_is_refused() {
    let mut r = Rig::of(RegionKind::Ram, 2 * PAGE);
    pattern(&mut r);
    let before = r.mem.mem.clone();
    assert!(!r.copy(1, (BUS, BUS + 10), 100));
    assert!(!r.copy(1, (BUS + 10, BUS), 100));
    assert!(!r.copy(1, (BUS + PAGE - 96, BUS + PAGE - 96), 200));
    assert_eq!(r.mem.mem, before);
    assert!(r.copy(1, (BUS, BUS + 100), 100));
    assert_eq!(r.mem.mem[100..200], before[..100]);
}

/// A span with a byte outside the pages the master reaches as guest memory, a zero length or an address range
/// that wraps is refused with nothing done.
#[test]
fn a_bulk_copy_the_entries_do_not_cover_is_refused() {
    let mut r = Rig::new();
    pattern(&mut r);
    let before = r.mem.mem.clone();
    assert!(
        !r.copy(1, (BUS + PAGE - 16, BUS), 32),
        "source past the end"
    );
    assert!(
        !r.copy(1, (BUS, BUS + PAGE - 16), 32),
        "destination past the end"
    );
    assert!(!r.copy(1, (BUS, BUS + 64), 0));
    assert!(!r.copy(1, (u32::MAX - 8, BUS), 16), "wraps");
    assert!(!r.copy(1, (BUS, 0x7000_0000), 16), "unmapped");
    assert_eq!(r.mem.mem, before);
}

/// Flash is a source, never a destination.
#[test]
fn a_bulk_copy_into_flash_is_refused() {
    let mut r = Rig::of(RegionKind::Rom, 2 * PAGE);
    pattern(&mut r);
    let before = r.mem.mem.clone();
    assert!(!r.copy(1, (BUS, BUS + PAGE), 64));
    assert_eq!(r.mem.mem, before);
}

/// A span ending exactly at the last byte of the memory is copied; one byte more runs past it and is refused.
#[test]
fn a_bulk_copy_ending_at_the_last_byte_of_memory_is_copied_and_one_more_is_refused() {
    let mut r = Rig::of(RegionKind::Ram, 2 * PAGE);
    pattern(&mut r);
    let before = r.mem.mem.clone();
    let end = 2 * PAGE;
    assert!(r.copy(1, (BUS, BUS + end - 100), 100));
    assert_eq!(r.mem.mem[end as usize - 100..], before[..100]);
    let before = r.mem.mem.clone();
    assert!(!r.copy(1, (BUS + 200, BUS + end - 100), 101));
    assert!(!r.copy(1, (BUS + end - 100, BUS), 101));
    assert_eq!(r.mem.mem, before, "nothing done");
}

/// The CPU's slot offers no bulk copy; its accesses have their own path.
#[test]
fn the_cpu_slot_has_no_bulk_copy() {
    let mut r = Rig::new();
    assert!(!r.copy(0, (BUS, BUS + 64), 16));
}

/// A tap on the bytes, or another writer's grant over them, leaves a generic-path entry, so the copy is refused: the
/// single accesses are seen by the Watch, or catch the writer up, one by one. The writer's own copy goes.
#[test]
fn a_tap_or_another_writers_grant_refuses_the_bulk_copy() {
    let mut r = Rig::new();
    pattern(&mut r);
    let before = r.mem.mem.clone();
    let id = r.tap();
    assert!(!r.copy(1, (BUS + 64, BUS + 128), 16));
    assert!(!r.copy(1, (BUS + 128, BUS + 64), 16));
    r.untap(id);
    r.grant(2);
    assert!(!r.copy(1, (BUS + 64, BUS + 128), 16));
    assert_eq!(r.mem.mem, before);
    assert!(
        r.copy(2, (BUS + 64, BUS + 128), 16),
        "its own grants are not pending for itself"
    );
    assert_eq!(r.mem.mem[128..144], before[64..80]);
}

/// The destination bytes go through `GuestMem::write`, which invalidates translated code over them, never
/// around it.
#[test]
fn the_bulk_copy_writes_through_guest_memory() {
    let mut r = Rig::new();
    r.paths();
    assert!(r.copy(1, (BUS, BUS + 64), 16));
    assert_eq!(r.paths(), (0, 2), "one read, one write");
}

/// The word-by-word copy of `len` bytes (a multiple of 4) from `src` to `dst` as the single accesses of master 1.
fn copy_by_words(r: &mut Rig, (src, dst): (u32, u32), len: u32) {
    for at in (0..len).step_by(4) {
        let word = r.access(1, src + at, None).expect("readable");
        assert_eq!(r.access(1, dst + at, Some(word)), Ok(0));
    }
}

/// Two bulk copies in turn reuse the machine's buffers: a copy of three chunks, then a shorter one of one chunk,
/// leave the bytes the single accesses leave (nothing of the first copy's chunks reaches the second's destination).
#[test]
fn bulk_copies_in_turn_reuse_the_buffers_and_leave_what_the_single_accesses_leave() {
    let first = ((BUS + 4, BUS + 3 * PAGE / 2 - 144), PAGE + PAGE / 4);
    let copies = [first, ((BUS + 2 * PAGE + 208, BUS + 40), 64)];
    let mut bulk = Rig::of(RegionKind::Ram, 3 * PAGE);
    let mut single = Rig::of(RegionKind::Ram, 3 * PAGE);
    pattern(&mut bulk);
    pattern(&mut single);
    for (spans, len) in copies {
        assert!(bulk.copy(1, spans, len));
        copy_by_words(&mut single, spans, len);
    }
    assert_eq!(
        bulk.sys().sh.state.scratch.chunks.len(),
        1,
        "the last copy's one chunk"
    );
    assert!(
        bulk.mem.mem == single.mem.mem,
        "the bytes of the single accesses"
    );
}

/// A copy whose read of host bytes fails writes nothing (`false`; one chunk, so nothing came before it).
#[test]
fn a_bulk_copy_whose_read_fails_writes_nothing() {
    let mut r = Rig::new();
    pattern(&mut r);
    let before = r.mem.mem.clone();
    r.mem.unreadable = true;
    assert!(!r.copy(1, (BUS + 64, BUS + 512), 128));
    assert!(
        matches!(r.entry(), MasterPage::Host(_)),
        "the entries hold: the read refused"
    );
    assert_eq!(r.mem.mem, before, "nothing written");
}
