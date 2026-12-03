//! The address space: overlaps and empty regions rejected, each fault kind, region edges, an access across two
//! regions, widths, endianness, fetches, the builder's writes of initial bytes, and an address space taken back into a
//! builder.

use sim::memory::{
    Access, AccessKind, AddressSpace, AddressSpaceBuilder, Align, Code, Fault, FaultKind,
    NotInOneRegion, RegionError, Width,
};

fn fault(kind: FaultKind, addr: u32, access: AccessKind) -> Fault {
    Fault { kind, addr, access }
}

/// Code at 0x100..0x108, RAM right after it at 0x108..0x110, and RAM at 0x200..0x204.
fn space() -> AddressSpace {
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(0x108, Access::ReadWrite, vec![0; 8])
        .unwrap()
        .region(
            0x100,
            Access::ReadOnly,
            vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88],
        )
        .unwrap()
        .region(0x200, Access::ReadWrite, vec![0xFF; 4])
        .unwrap();
    builder.build()
}

#[test]
fn overlapping_regions_are_rejected() {
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(0x100, Access::ReadOnly, vec![0; 0x10])
        .unwrap();
    let overlaps = [
        (0xF8, 9),
        (0x10F, 1),
        (0x100, 0x10),
        (0x104, 1),
        (0xF0, 0x40),
    ];
    for (base, len) in overlaps {
        let err = builder
            .clone()
            .region(base, Access::ReadWrite, vec![0; len])
            .unwrap_err();
        assert_eq!(err, RegionError::Overlap { base }, "{base:#x} + {len}");
    }
    assert!(
        builder
            .clone()
            .region(0xF8, Access::ReadWrite, vec![0; 8])
            .is_ok()
    );
    assert!(builder.region(0x110, Access::ReadWrite, vec![0; 8]).is_ok());
}

#[test]
fn a_region_ends_at_4_gib_at_most() {
    let mut top = AddressSpaceBuilder::new();
    top.region(0xFFFF_FFFC, Access::ReadWrite, vec![0; 4])
        .unwrap();
    let top = top.build();
    assert_eq!(top.read(0xFFFF_FFFC, Width::W32, Align::Natural), Ok(0));
    assert_eq!(
        top.read(0xFFFF_FFFE, Width::W32, Align::Any),
        Err(fault(FaultKind::Unmapped, 0xFFFF_FFFE, AccessKind::Read))
    );
    let err = AddressSpaceBuilder::new()
        .region(0xFFFF_FFFC, Access::ReadWrite, vec![0; 5])
        .unwrap_err();
    assert_eq!(err, RegionError::PastEnd { base: 0xFFFF_FFFC });
}

#[test]
fn an_empty_region_is_rejected_in_either_order() {
    let mut empty_first = AddressSpaceBuilder::new();
    let err = empty_first
        .region(0x100, Access::ReadWrite, Vec::new())
        .unwrap_err();
    assert_eq!(err, RegionError::Empty { base: 0x100 });
    assert!(
        empty_first
            .region(0x100, Access::ReadWrite, vec![0; 4])
            .is_ok()
    );
    let mut empty_last = AddressSpaceBuilder::new();
    empty_last
        .region(0x100, Access::ReadWrite, vec![0; 4])
        .unwrap();
    let err = empty_last
        .region(0x100, Access::ReadWrite, Vec::new())
        .unwrap_err();
    assert_eq!(err, RegionError::Empty { base: 0x100 });
    assert_eq!(empty_first.build(), empty_last.build());
}

#[test]
fn region_errors_say_where() {
    assert_eq!(
        RegionError::Overlap { base: 0x10 }.to_string(),
        "the region at 0x00000010 overlaps another region"
    );
    assert_eq!(
        RegionError::PastEnd { base: 0x10 }.to_string(),
        "the region at 0x00000010 ends past the address space"
    );
    assert_eq!(
        RegionError::Empty { base: 0x10 }.to_string(),
        "the region at 0x00000010 is empty"
    );
}

#[test]
fn reads_are_little_endian_by_width() {
    let space = space();
    assert_eq!(space.read(0x100, Width::W8, Align::Natural), Ok(0x11));
    assert_eq!(space.read(0x102, Width::W16, Align::Natural), Ok(0x4433));
    assert_eq!(
        space.read(0x104, Width::W32, Align::Natural),
        Ok(0x8877_6655)
    );
    assert_eq!(space.read(0x101, Width::W32, Align::Any), Ok(0x5544_3322));
}

#[test]
fn writes_are_little_endian_by_width() {
    let mut space = space();
    space
        .write(0x108, Width::W32, 0x1234_5678, Align::Natural)
        .unwrap();
    space
        .write(0x10C, Width::W16, 0xABCD_EF01, Align::Natural)
        .unwrap();
    space.write(0x10F, Width::W8, 0x99, Align::Natural).unwrap();
    assert_eq!(space.read(0x108, Width::W8, Align::Any), Ok(0x78));
    assert_eq!(space.read(0x108, Width::W32, Align::Any), Ok(0x1234_5678));
    assert_eq!(space.read(0x10C, Width::W32, Align::Any), Ok(0x9900_EF01));
    space.write(0x109, Width::W16, 0xBEEF, Align::Any).unwrap();
    assert_eq!(space.read(0x108, Width::W32, Align::Any), Ok(0x12BE_EF78));
}

#[test]
fn natural_alignment_faults_unaligned_accesses() {
    let mut space = space();
    for (addr, width) in [
        (0x109, Width::W16),
        (0x10A, Width::W32),
        (0x109, Width::W32),
    ] {
        assert_eq!(
            space.read(addr, width, Align::Natural),
            Err(fault(FaultKind::Unaligned, addr, AccessKind::Read))
        );
        assert_eq!(
            space.write(addr, width, 0, Align::Natural),
            Err(fault(FaultKind::Unaligned, addr, AccessKind::Write))
        );
    }
    assert_eq!(space.read(0x109, Width::W8, Align::Natural), Ok(0));
}

#[test]
fn accesses_outside_every_region_fault() {
    let mut space = space();
    for (addr, width) in [
        (0x0, Width::W8),
        (0xFF, Width::W8),
        (0xFE, Width::W32),
        (0x110, Width::W8),
        (0x202, Width::W32),
    ] {
        assert_eq!(
            space.read(addr, width, Align::Any),
            Err(fault(FaultKind::Unmapped, addr, AccessKind::Read)),
            "{addr:#x}"
        );
        assert_eq!(
            space.write(addr, width, 0, Align::Any),
            Err(fault(FaultKind::Unmapped, addr, AccessKind::Write)),
            "{addr:#x}"
        );
    }
    assert_eq!(space.read(0x10F, Width::W8, Align::Any), Ok(0));
    assert_eq!(space.read(0x203, Width::W8, Align::Any), Ok(0xFF));
}

#[test]
fn an_access_across_two_adjacent_regions_faults() {
    let mut space = space();
    assert_eq!(
        space.read(0x106, Width::W32, Align::Any),
        Err(fault(FaultKind::Unmapped, 0x106, AccessKind::Read))
    );
    assert_eq!(
        space.read(0x107, Width::W16, Align::Any),
        Err(fault(FaultKind::Unmapped, 0x107, AccessKind::Read))
    );
    assert_eq!(
        space.write(0x107, Width::W16, 0, Align::Any),
        Err(fault(FaultKind::Unmapped, 0x107, AccessKind::Write))
    );
}

#[test]
fn writes_to_read_only_regions_fault_and_change_nothing() {
    let mut space = space();
    let before = space.clone();
    assert_eq!(
        space.write(0x104, Width::W32, 0, Align::Natural),
        Err(fault(FaultKind::ReadOnly, 0x104, AccessKind::Write))
    );
    assert_eq!(
        space.write(0x107, Width::W8, 0, Align::Any),
        Err(fault(FaultKind::ReadOnly, 0x107, AccessKind::Write))
    );
    assert_eq!(space, before);
}

#[test]
fn fetches_read_only_read_only_regions() {
    let space = space();
    assert_eq!(space.fetch(0x104, Width::W32), Ok(0x8877_6655));
    assert_eq!(space.fetch(0x103, Width::W16), Ok(0x5544));
    assert_eq!(
        space.fetch(0x108, Width::W16),
        Err(fault(FaultKind::NotExecutable, 0x108, AccessKind::Fetch))
    );
    assert_eq!(
        space.fetch(0x200, Width::W8),
        Err(fault(FaultKind::NotExecutable, 0x200, AccessKind::Fetch))
    );
    assert_eq!(
        space.fetch(0x50, Width::W32),
        Err(fault(FaultKind::Unmapped, 0x50, AccessKind::Fetch))
    );
    assert_eq!(
        space.fetch(0x106, Width::W32),
        Err(fault(FaultKind::Unmapped, 0x106, AccessKind::Fetch))
    );
}

#[test]
fn widths_count_bytes() {
    assert_eq!(
        [Width::W8, Width::W16, Width::W32].map(Width::bytes),
        [1, 2, 4]
    );
}

/// The builder of `space()`: code at 0x100..0x108, RAM at 0x108..0x110 and 0x200..0x204.
fn builder() -> AddressSpaceBuilder {
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(0x100, Access::ReadOnly, vec![0; 8])
        .and_then(|b| b.region(0x108, Access::ReadWrite, vec![0; 8]))
        .and_then(|b| b.region(0x200, Access::ReadWrite, vec![0xFF; 4]))
        .unwrap();
    builder
}

#[test]
fn the_builder_writes_initial_bytes_into_read_only_and_read_write_regions() {
    let mut builder = builder();
    builder.write(0x102, &[0xAA, 0xBB, 0xCC]).unwrap();
    builder.write(0x10E, &[0x11, 0x22]).unwrap();
    builder.write(0x200, &[1, 2, 3, 4]).unwrap();
    let mut space = builder.build();
    assert_eq!(space.read(0x100, Width::W32, Align::Any), Ok(0xBBAA_0000));
    assert_eq!(space.read(0x104, Width::W32, Align::Any), Ok(0xCC));
    assert_eq!(space.read(0x10C, Width::W32, Align::Any), Ok(0x2211_0000));
    assert_eq!(space.read(0x200, Width::W32, Align::Any), Ok(0x0403_0201));
    assert_eq!(
        space.write(0x102, Width::W8, 0, Align::Any),
        Err(fault(FaultKind::ReadOnly, 0x102, AccessKind::Write))
    );
}

#[test]
fn the_builder_writes_only_into_one_region() {
    let mut builder = builder();
    for (addr, len) in [
        (0x106, 4),       // across the code and the RAM after it
        (0x10F, 2),       // past the end of the RAM
        (0xFE, 4),        // before the code
        (0x204, 1),       // past the last region
        (0x1000, 1),      // outside every region
        (0xFFFF_FFFE, 4), // past 4 GiB
    ] {
        assert_eq!(
            builder.write(addr, &vec![0x5A; len]),
            Err(NotInOneRegion { addr }),
            "{addr:#x} + {len}"
        );
    }
    let space = builder.build();
    assert_eq!(space, self::builder().build());
}

#[test]
fn a_write_that_fills_a_region_to_its_end_is_taken() {
    let mut builder = builder();
    builder.write(0x108, &[7; 8]).unwrap();
    assert_eq!(
        builder.build().read(0x10C, Width::W32, Align::Any),
        Ok(0x0707_0707)
    );
}

#[test]
fn not_in_one_region_says_where() {
    assert_eq!(
        NotInOneRegion { addr: 0x10 }.to_string(),
        "the bytes at 0x00000010 lie outside every region or across two"
    );
}

#[test]
fn an_address_space_taken_back_into_a_builder_keeps_its_bytes_and_takes_writes() {
    let mut space = space();
    space.write(0x10A, Width::W16, 0xBEEF, Align::Any).unwrap();
    let written = space.clone();
    assert_eq!(AddressSpaceBuilder::from(space.clone()).build(), written);
    let mut builder = AddressSpaceBuilder::from(space);
    builder.write(0x104, &[0xAB]).unwrap();
    let space = builder.build();
    assert_eq!(space.read(0x104, Width::W32, Align::Any), Ok(0x8877_66AB));
    assert_eq!(space.read(0x108, Width::W32, Align::Any), Ok(0xBEEF_0000));
    assert_eq!(space.read(0x200, Width::W32, Align::Any), Ok(0xFFFF_FFFF));
    assert_ne!(space, written);
}
