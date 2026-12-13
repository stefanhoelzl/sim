//! The CPU-only machine's constructor (specs/planned/memory-access/code-tracking.md, "RAM, flash, and the loader"):
//! each segment of the parsed ELF file copied into the memory that holds it whole, a segment no memory holds its
//! error, checked before the first byte is written. The tests moved here from sim's loader with the placement.

use object::Endianness;
use object::elf::{EM_ARM, ET_EXEC, PF_R, PT_LOAD};
use object::write::elf::{FileHeader, ProgramHeader, Writer};
use sim::elf::parse;
use sim::memory::{Bus, Shape};
use sim_model_bench::cpu_only::{
    CPU_ONLY, CpuOnly, FLASH, FLASH_SIZE, MachineError, SRAM, SRAM_SIZE, TestMachine, load,
    machine, machine_on,
};
use sim_model_bench::memory::{Flash, Ram};

/// An ELF32 little-endian Arm executable of `segments`, each its bytes loaded at its address.
fn elf(segments: &[(u32, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut w = Writer::new(Endianness::Little, false, &mut out);
    w.reserve_file_header();
    w.reserve_program_headers(u32::try_from(segments.len()).expect("the segment count fits a u32"));
    let offsets: Vec<usize> = segments
        .iter()
        .map(|(_, bytes)| w.reserve(bytes.len(), 4))
        .collect();
    w.write_file_header(&FileHeader {
        os_abi: 0,
        abi_version: 0,
        e_type: ET_EXEC,
        e_machine: EM_ARM,
        e_entry: 0,
        e_flags: 0,
    })
    .expect("the ELF file header writes");
    w.write_align_program_headers();
    for (&(addr, bytes), &offset) in segments.iter().zip(&offsets) {
        w.write_program_header(&ProgramHeader {
            p_type: PT_LOAD,
            p_flags: PF_R,
            p_offset: offset as u64,
            p_vaddr: addr.into(),
            p_paddr: addr.into(),
            p_filesz: bytes.len() as u64,
            p_memsz: bytes.len() as u64,
            p_align: 4,
        });
    }
    for (_, bytes) in segments {
        w.write_align(4);
        w.write(bytes);
    }
    out
}

/// The memories at reset with the segments of `file` loaded, the bus that holds their bytes, or the constructor's
/// placement error.
fn loaded(file: &[u8]) -> Result<Bus<CpuOnly>, MachineError> {
    let firmware = parse(file, EM_ARM).expect("the ELF parses");
    let mut memories = Bus::new(CpuOnly::reset(crate::CLOCK));
    load(&mut memories, &firmware).map(|()| memories)
}

/// The segment no memory holds of `file`: its program header's index and its address.
fn outside(file: &[u8]) -> Option<(usize, u32)> {
    match loaded(file) {
        Err(MachineError::OutsideMemories { index, addr }) => Some((index, addr)),
        _ => None,
    }
}

/// A segment goes into the flash or the SRAM at its physical address, the flash's too.
#[test]
fn each_segment_goes_into_the_memory_that_holds_it() {
    let file = elf(&[(FLASH + 4, &[1, 2, 3]), (SRAM + SRAM_SIZE - 2, &[9, 9])]);
    let memories = loaded(&file).expect("the ELF loads into the memories");
    assert_eq!(
        memories.view(FLASH).expect("the flash has a view")[..8],
        [0, 0, 0, 0, 1, 2, 3, 0]
    );
    assert_eq!(
        memories.view(SRAM).expect("SRAM has a view")[SRAM_SIZE as usize - 3..],
        [0, 9, 9]
    );
}

/// Below, between, and past the memories, and across a memory's end, each its index and address: one in no memory,
/// one that starts in the SRAM and runs past its end, one below the flash; and a segment from the flash's last word past
/// its end, the memories 384 MB apart, so that no other memory holds its rest.
#[test]
fn a_segment_outside_every_memory_is_an_error() {
    for addr in [0x1000_0000, SRAM + SRAM_SIZE - 2, FLASH - 1] {
        let file = elf(&[(addr, &[0; 4])]);
        assert_eq!(outside(&file), Some((0, addr)), "{addr:#x}");
    }
    let last = FLASH + FLASH_SIZE - 4;
    let file = elf(&[(FLASH, &[1]), (last, &[0; 8])]);
    assert_eq!(outside(&file), Some((1, last)));
}

/// The constructor checks every segment's place before it writes one: a segment outside every memory after two that
/// fit leaves the memories as they were.
#[test]
fn an_error_leaves_the_memories_as_they_were() {
    let file = elf(&[
        (FLASH, &[1, 2, 3, 4]),
        (SRAM, &[5, 6, 7, 8]),
        (0x1000_0000, &[9]),
    ]);
    let firmware = parse(&file, EM_ARM).expect("the ELF parses");
    let mut memories = Bus::<CpuOnly>::new(CpuOnly::reset(crate::CLOCK));
    assert!(matches!(
        load(&mut memories, &firmware),
        Err(MachineError::OutsideMemories {
            index: 2,
            addr: 0x1000_0000
        })
    ));
    assert_eq!(memories, Bus::new(CpuOnly::reset(crate::CLOCK)));
}

/// The machine's errors: the file's, the placement's, each with what is wrong.
#[test]
fn the_machine_s_errors_say_what_is_wrong() {
    let outside = MachineError::OutsideMemories {
        index: 2,
        addr: 0x10,
    };
    assert_eq!(
        outside.to_string(),
        "the segment of program header 2 at 0x00000010 isn't inside one memory"
    );
    let error = machine::<CpuOnly>(&elf(&[(0x1000_0000, &[1])]))
        .expect_err("a segment outside every memory is refused");
    assert_eq!(
        error.to_string(),
        "the segment of program header 0 at 0x10000000 isn't inside one memory"
    );
    let error = machine::<CpuOnly>(b"no").expect_err("a file that isn't an ELF is refused");
    assert!(error.to_string().starts_with("the ELF file: "), "{error}");
    // The same instance builds a machine of a file that loads, so that it takes every path of the constructor.
    let (core, _) =
        machine::<CpuOnly>(&elf(&[(SRAM, &[7])])).expect("the SRAM ELF builds a machine");
    assert_eq!(core.bus().view(SRAM).expect("SRAM has a view")[0], 7);
    let host = machine_on::<CpuOnly>(&[], Err(std::io::Error::other("no BMI2")));
    let error = host.expect_err("a host without BMI2 is refused");
    assert_eq!(error.to_string(), "the translator: no BMI2");
}

/// `shape-is-the-model-s` of the CPU-only machine: each target's shape is its model's, the flash's and the SRAM's.
#[test]
fn each_cpu_only_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = CPU_ONLY.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<Flash<FLASH_SIZE>>(),
            Shape::of::<Ram<SRAM_SIZE>>()
        ]
    );
}
