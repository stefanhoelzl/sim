//! The path: translated code reads `BenchCounter.UP` through feature 4's helper, which returns to the code, so a loop of
//! reads gives each access's bench cycle and enters its block as often as the same loop over an SRAM word.

use object::Endianness;
use object::elf::{EM_ARM, ET_EXEC, PF_R, PT_LOAD};
use object::write::elf::{FileHeader, ProgramHeader, Writer};
use sim::time::Instant;
use sim_arch_armv8m::Stop as Reason;
use sim_engine::__private::stats;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::{FLASH, SRAM, SRAM_SIZE, machine};
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::CortexM;

use crate::UP;

/// An ELF32 little-endian Arm executable of one segment, `bytes` loaded at `addr`.
fn elf(addr: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut w = Writer::new(Endianness::Little, false, &mut out);
    w.reserve_file_header();
    w.reserve_program_headers(1);
    let offset = w.reserve(bytes.len(), 4);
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
    w.write_align(4);
    w.write(bytes);
    out
}

/// The loop's reads.
const N: u32 = 100;
/// Where the loop stores what it read.
const BUFFER: u32 = SRAM + 0x1000;
/// The SRAM word of the loop over memory.
const WORD: u32 = SRAM + 0x100;

/// The image: the vector table (the stack at the SRAM's end, the reset handler at 0x08, Thumb), then
///
/// ```text
/// 0x08 main: ldr   r1, [pc, #12]    ; 4903  the word at 0x18: the address read
/// 0x0A       ldr   r2, [pc, #16]    ; 4a04  the word at 0x1C: BUFFER
/// 0x0C       movs  r3, #N           ; 2364
/// 0x0E loop: ldr   r0, [r1]         ; 6808
/// 0x10       stm   r2!, {r0}        ; c201
/// 0x12       subs  r3, #1           ; 3b01
/// 0x14       bne   loop             ; d1fb
/// 0x16       bkpt  #0               ; be00
/// 0x18       .word <the address read>
/// 0x1C       .word BUFFER
/// ```
fn image(read: u32) -> Vec<u8> {
    let code: [u16; 8] = [
        0x4903,
        0x4A04,
        0x2300 | u16::try_from(N).expect("N fits a halfword"),
        0x6808,
        0xC201,
        0x3B01,
        0xD1FB,
        0xBE00,
    ];
    let mut flash: Vec<u8> = [SRAM + SRAM_SIZE, (FLASH + 8) | 1]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    flash.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    flash.extend([read, BUFFER].iter().flat_map(|w| w.to_le_bytes()));
    elf(FLASH, &flash)
}

/// Runs the loop that reads `read` on the bench machine to its `BKPT`: the core, and the words it stored.
fn run(read: u32) -> (CortexM<BenchMachine>, Vec<u32>) {
    let (mut core, _) =
        machine::<BenchMachine>(&image(read)).expect("the path image builds a machine");
    core.run_until(Instant::from_ps(1_000_000_000));
    assert_eq!(core.stop().map(|s| s.reason), Some(Reason::Halted));
    let sram = core.bus().view(SRAM).expect("SRAM has a view");
    let at = (BUFFER - SRAM) as usize;
    let words = sram[at..at + 4 * N as usize]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&w| u32::from_le_bytes(w))
        .collect();
    (core, words)
}

/// N reads of `UP` give the bench cycle of each: the first at 5, after two literal loads of 2 cycles and a `MOVS`, then
/// one every 8, the loop's `LDR`, `STM`, `SUBS`, and taken `BNE`. The loop enters its block as often as the loop over an
/// SRAM word: no access to a bench peripheral ends a block.
#[test]
fn reads_of_up_give_each_access_s_cycle_and_end_no_block() {
    let (bench, cycles) = run(UP);
    assert_eq!(cycles, (0..N).map(|k| 5 + 8 * k).collect::<Vec<_>>());
    let (memory, words) = run(WORD);
    assert_eq!(words, vec![0; N as usize]);
    let entries = |core: &CortexM<BenchMachine>| stats(translator(core)).entries;
    assert_eq!(entries(&bench), entries(&memory));
    assert!(entries(&bench) < u64::from(N));
    assert_eq!(bench.cycles(), memory.cycles());
}
