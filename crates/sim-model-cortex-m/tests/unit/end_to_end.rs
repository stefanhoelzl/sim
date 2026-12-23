//! End to end on the CPU-only machine: an ELF file the test writes with `object`'s writer, a loop that sums an array
//! in SRAM and ends in BKPT; its result in r0, its cycles from the cost table, the same for one run and for runs
//! split at every cycle; the loaded image's symbols; the machine's memory map.

use object::Endianness;
use object::elf::{EM_ARM, ET_EXEC, PF_R, PT_LOAD, STB_GLOBAL, STT_FUNC, STT_OBJECT};
use object::write::StringId;
use object::write::elf::{FileHeader, ProgramHeader, Sym, Writer};
use sim::memory::Width;
use sim::time::{CycleAt, Instant};

use sim_arch_armv8m::Stop as Reason;
use sim_model_bench::cpu_only::{
    CpuOnly, FLASH, FLASH_SIZE, MachineError, SRAM, SRAM_SIZE, machine,
};
use sim_model_cortex_m::Stop;

use crate::{BKPT, at, word};

/// An ELF32 little-endian Arm executable: each segment loaded where it runs, its bytes at its address; each symbol
/// global, `(name, value, STT_*)`, with section index 1.
fn elf(segments: &[(u32, Vec<u8>)], symbols: &[(&str, u32, u8)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut w = Writer::new(Endianness::Little, false, &mut out);
    w.reserve_file_header();
    w.reserve_program_headers(u32::try_from(segments.len()).expect("the segment count fits a u32"));
    let offsets: Vec<usize> = segments
        .iter()
        .map(|(_, bytes)| w.reserve(bytes.len(), 4))
        .collect();
    w.reserve_null_section_index();
    let names: Vec<_> = symbols
        .iter()
        .map(|(name, ..)| w.add_string(name.as_bytes()))
        .collect();
    w.reserve_null_symbol_index();
    for _ in symbols {
        w.reserve_symbol_index(None);
    }
    w.reserve_symtab_section_index();
    w.reserve_strtab_section_index();
    w.reserve_shstrtab_section_index();
    w.reserve_symtab();
    w.reserve_strtab();
    w.reserve_shstrtab();
    w.reserve_section_headers();
    w.write_file_header(&FileHeader {
        os_abi: 0,
        abi_version: 0,
        e_type: ET_EXEC,
        e_machine: EM_ARM,
        e_entry: 0,
        e_flags: 0,
    })
    .expect("the ELF file header writes");
    write_segments(&mut w, segments, &offsets);
    write_symbols(&mut w, symbols, &names);
    w.write_strtab();
    w.write_shstrtab();
    w.write_null_section_header();
    w.write_symtab_section_header(1);
    w.write_strtab_section_header();
    w.write_shstrtab_section_header();
    out
}

/// The program headers, then the segments' bytes at `offsets`.
fn write_segments(w: &mut Writer<'_>, segments: &[(u32, Vec<u8>)], offsets: &[usize]) {
    w.write_align_program_headers();
    for ((addr, bytes), &offset) in segments.iter().zip(offsets) {
        w.write_program_header(&ProgramHeader {
            p_type: PT_LOAD,
            p_flags: PF_R,
            p_offset: offset as u64,
            p_vaddr: (*addr).into(),
            p_paddr: (*addr).into(),
            p_filesz: bytes.len() as u64,
            p_memsz: bytes.len() as u64,
            p_align: 4,
        });
    }
    for (_, bytes) in segments {
        w.write_align(4);
        w.write(bytes);
    }
}

/// The symbol table, the symbols' names at `names`.
fn write_symbols(w: &mut Writer<'_>, symbols: &[(&str, u32, u8)], names: &[StringId]) {
    w.write_null_symbol();
    for (&(_, value, kind), &name) in symbols.iter().zip(names) {
        w.write_symbol(&Sym {
            name: Some(name),
            section: None,
            st_info: (STB_GLOBAL << 4) | kind,
            st_other: 0,
            st_shndx: 1,
            st_value: value.into(),
            st_size: 0,
        });
    }
}

/// The reset handler, after the two words of the vector table.
const MAIN: u32 = FLASH + 8;
/// The array in SRAM: 3, 5, 7, 11, 13, whose sum is 39.
const ARRAY: [u32; 5] = [3, 5, 7, 11, 13];

/// The image: the vector table (the stack at the SRAM's end, the reset handler `main`, Thumb), then
///
/// ```text
/// 0x08 main: ldr   r1, =ARRAY       ; 4903  LDR literal  Load   2 (p.3-32)
/// 0x0A       movs  r2, #5           ; 2205  MOV          Alu    1 (p.3-30)
/// 0x0C       movs  r0, #0           ; 2000  MOV          Alu    1
/// 0x0E loop: ldm   r1!, {r3}        ; c908  LDM, N = 1   1+N =  2 (p.3-32)
/// 0x10       adds  r0, r0, r3       ; 18c0  ADD          Alu    1 (p.3-31)
/// 0x12       subs  r2, #1           ; 3a01  SUB          Alu    1 (p.3-31)
/// 0x14       bne   loop             ; d1fb  B<cc>        1, taken 1+P = 3 (p.3-33)
/// 0x16       bkpt  #0               ; be00  BKPT         the stated 1
/// 0x18       .word ARRAY
/// ```
///
/// and the array in SRAM, loaded where it runs. Cycles: 2 + 1 + 1 = 4 before the loop; four passes of
/// 2 + 1 + 1 + 3 = 7 with the branch taken, one of 2 + 1 + 1 + 1 = 5 without; BKPT 1: 4 + 28 + 5 + 1 = 38.
fn image() -> Vec<u8> {
    let code: [u16; 8] = [0x4903, 0x2205, 0x2000, 0xC908, 0x18C0, 0x3A01, 0xD1FB, BKPT];
    let mut flash: Vec<u8> = [SRAM + SRAM_SIZE, MAIN | 1]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    flash.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    flash.extend(SRAM.to_le_bytes());
    let array = ARRAY.iter().flat_map(|w| w.to_le_bytes()).collect();
    elf(
        &[(FLASH, flash), (SRAM, array)],
        &[("main", MAIN | 1, STT_FUNC), ("array", SRAM, STT_OBJECT)],
    )
}

/// The address of the BKPT that ends the program.
const END: u32 = MAIN + 0x0E;
/// The program's cycles (`image`).
const CYCLES: u64 = 38;

#[test]
fn the_sum_of_an_array_in_sram_runs_to_its_bkpt_in_the_cycles_of_the_cost_table() {
    let (mut core, _) = machine::<CpuOnly>(&image()).expect("the image builds a machine");
    assert_eq!(core.run_until(at(1_000)), at(1_000));
    assert_eq!(
        core.stop(),
        Some(Stop {
            reason: Reason::Halted,
            pc: END,
            at: at(CYCLES),
        })
    );
    assert_eq!(core.cycles(), CycleAt::new(CYCLES));
    let state = core.state();
    assert_eq!(state.r[0], 39);
    assert_eq!((state.r[1], state.r[2], state.r[3]), (SRAM + 20, 0, 13));
    assert_eq!(state.pc, END);
    assert_eq!(state.sp, SRAM + SRAM_SIZE);
}

/// A run split at every cycle's edge reaches the same stop, cycles, state, and memory as one run; each call returns
/// the edge it reached, at or after its `t`.
#[test]
fn runs_split_at_every_cycle_end_as_one_run() {
    let (mut whole, _) = machine::<CpuOnly>(&image()).expect("the image builds a machine");
    whole.run_until(at(1_000));
    let (mut split, _) = machine::<CpuOnly>(&image()).expect("the image builds a machine");
    for n in 0..=CYCLES + 2 {
        let reached = split.run_until(at(n));
        assert!(reached >= at(n), "cycle {n}: {reached:?}");
        if split.stop().is_none() {
            assert_eq!(reached, at(split.cycles().get()), "cycle {n}");
        }
    }
    assert_eq!(split.stop(), whole.stop());
    assert_eq!(split.cycles(), whole.cycles());
    assert_eq!(split.state(), whole.state());
    assert_eq!(split.bus(), whole.bus());
}

/// The image's symbols, a function's with its Thumb bit clear, and the bytes behind one through the chip's models:
/// what feature 4's tests read.
#[test]
fn the_loaded_image_gives_the_symbols_and_the_core_the_bytes() {
    let (core, image) = machine::<CpuOnly>(&image()).expect("the image builds a machine");
    assert_eq!(image.symbol("main"), Some(MAIN));
    let array = image
        .symbol("array")
        .expect("the image has the symbol array");
    assert_eq!(array, SRAM);
    let words: Vec<u32> = (0..5)
        .map(|i| word(&core, array + 4 * i).expect("a word of the array in SRAM"))
        .collect();
    assert_eq!(words, ARRAY);
}

/// The segment no memory holds of the CPU-only machine of `file`, if it fails with one: its index and its address.
fn outside_memories(file: &[u8]) -> Option<(usize, u32)> {
    match machine::<CpuOnly>(file) {
        Err(MachineError::OutsideMemories { index, addr }) => Some((index, addr)),
        _ => None,
    }
}

/// Flash 2 MB read-only at `0x0800_0000`, SRAM 768 KB read-write at `0x2000_0000` (the note's CPU-only machine): a
/// segment in the last word of each loads; one past the end of either doesn't.
#[test]
fn the_machine_has_the_u585_s_flash_and_sram() {
    assert_eq!((FLASH, FLASH_SIZE), (0x0800_0000, 2 * 1024 * 1024));
    assert_eq!((SRAM, SRAM_SIZE), (0x2000_0000, 768 * 1024));
    let last = |base: u32, size: u32| (base + size - 4, vec![0xA5; 4]);
    let file = elf(&[last(FLASH, FLASH_SIZE), last(SRAM, SRAM_SIZE)], &[]);
    let (core, _) =
        machine::<CpuOnly>(&file).expect("segments in the last words of flash and SRAM load");
    let space = core.bus();
    for addr in [FLASH + FLASH_SIZE - 4, SRAM + SRAM_SIZE - 4] {
        assert_eq!(word(&core, addr), Some(0xA5A5_A5A5));
    }
    // Code runs from the flash and from the SRAM: a fetch from either reads.
    assert_eq!(
        space.fetch(FLASH + FLASH_SIZE - 4, Width::W32),
        Ok(0xA5A5_A5A5)
    );
    assert_eq!(
        space.fetch(SRAM + SRAM_SIZE - 4, Width::W32),
        Ok(0xA5A5_A5A5)
    );
    for end in [FLASH + FLASH_SIZE, SRAM + SRAM_SIZE] {
        let file = elf(&[(end, vec![0; 4])], &[]);
        assert_eq!(outside_memories(&file), Some((0, end)));
    }
}

/// The machine runs at 160 MHz with halting debug enabled: a BKPT first halts at the edge of cycle 1, 6 250 ps.
#[test]
fn the_machine_runs_at_160_mhz_with_halting_debug() {
    let mut flash: Vec<u8> = [SRAM + SRAM_SIZE, MAIN | 1]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    flash.extend(BKPT.to_le_bytes());
    let (mut core, _) =
        machine::<CpuOnly>(&elf(&[(FLASH, flash)], &[])).expect("the flash ELF builds a machine");
    assert_eq!(core.run_until(at(10)), at(10));
    assert_eq!(
        core.stop(),
        Some(Stop {
            reason: Reason::Halted,
            pc: MAIN,
            at: Instant::from_ps(6_250),
        })
    );
}
