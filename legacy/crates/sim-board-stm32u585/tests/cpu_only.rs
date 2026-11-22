//! The CPU-only U585 machine: firmware loaded from an ELF boots from the vector table in flash, reaches SRAM,
//! talks semihosting and runs at the 4 MHz reset clock.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Board, CpuOnly, RESET_HCLK};
use sim_cortex_m::CortexM;
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};
use sim_loader::{Image, LoadError};
use sim_machine::Exit;
use sim_semihost::{Exit as Requested, MemConsole};
use sim_types::{Addr, SimDuration};

const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;
const SRAM_END: u32 = 0x200C_0000;
const SRAM4: u32 = 0x2800_0000;

/// Vector table (initial SP = top of SRAM1-3, reset at `0x0800_0008`) and the reset handler:
/// `SYS_WRITE0` of the string at `SRAM`, then `SYS_EXIT(ADP_Stopped_ApplicationExit)`.
fn hello() -> Vec<u8> {
    let mut code = Vec::new();
    code.extend_from_slice(&SRAM_END.to_le_bytes());
    code.extend_from_slice(&(FLASH + 8 + 1).to_le_bytes());
    for half in [
        0x2004_u16, // 0x08 movs r0, #4 (SYS_WRITE0)
        0x4903,     // 0x0A ldr r1, [pc, #12] -> 0x18
        0xBEAB,     // 0x0C bkpt 0xab
        0x2018,     // 0x0E movs r0, #0x18 (SYS_EXIT)
        0x4902,     // 0x10 ldr r1, [pc, #8] -> 0x1C
        0xBEAB,     // 0x12 bkpt 0xab
        0xE7FE,     // 0x14 b .
        0xBF00,     // 0x16 nop
    ] {
        code.extend_from_slice(&half.to_le_bytes());
    }
    code.extend_from_slice(&SRAM.to_le_bytes());
    code.extend_from_slice(&0x2_0026_u32.to_le_bytes());
    code
}

fn elf(phs: Vec<Ph>) -> Image {
    let mut b = ElfBuilder::new(EM_ARM);
    b.entry = 0xDEAD_BEEF;
    b.phs = phs;
    Image::from_elf(&b.build()).unwrap()
}

fn board() -> Board<MemConsole> {
    Board::new(CpuOnly::new(), MemConsole::new())
}

fn ms(n: u64) -> SimDuration {
    SimDuration::from_ps(n * 1_000_000_000)
}

#[test]
fn firmware_boots_from_the_vector_table_and_exits_through_semihosting() {
    let mut b = board();
    let image = elf(vec![
        Ph::load(FLASH, FLASH, &hello(), 0x20),
        Ph::load(SRAM, SRAM, b"hello\n\0", 0x100),
    ]);
    b.load(&image).unwrap();
    assert_eq!(
        b.machine().run_for(ms(1)).unwrap(),
        Exit::ProbeExit(0),
        "the ELF entry point is not used"
    );
    let sh = b.semihosting();
    assert_eq!(sh.console().stdout, b"hello\n");
    assert_eq!(sh.exit(), Some(Requested::Application { status: 0 }));
    assert!(sh.error().is_none());
}

#[test]
fn loading_fills_zeros_and_reaches_sram4() {
    let mut b = board();
    let image = elf(vec![
        Ph::load(SRAM + 0x100, SRAM + 0x100, &[1, 2], 8),
        Ph::load(SRAM4 + 0x3FFC, SRAM4 + 0x3FFC, &[7; 4], 4),
    ]);
    assert!(b.machine().write_memory(SRAM + 0x100, &[0xFF; 8]));
    b.load(&image).unwrap();
    let mut buf = [0xAA; 8];
    assert!(b.machine().read_memory(SRAM + 0x100, &mut buf));
    assert_eq!(buf, [1, 2, 0, 0, 0, 0, 0, 0], ".bss part zero-filled");
    let mut last = [0; 4];
    assert!(b.machine().read_memory(SRAM4 + 0x3FFC, &mut last));
    assert_eq!(last, [7; 4]);
}

#[test]
fn segments_outside_flash_and_sram_are_refused() {
    let mut b = board();
    let image = elf(vec![Ph::load(0x4001_3800, 0x4001_3800, &[0; 4], 4)]);
    assert_eq!(
        b.load(&image),
        Err(LoadError::OutOfRange {
            paddr: Addr::new(0x4001_3800),
            size: 4
        })
    );
    let past_sram = elf(vec![Ph::load(SRAM_END - 2, SRAM_END - 2, &[0; 4], 4)]);
    assert!(b.load(&past_sram).is_err(), "SRAM3 ends at 0x200B_FFFF");
}

#[test]
fn the_core_runs_at_the_4_mhz_reset_clock() {
    assert_eq!(RESET_HCLK.num(), 4_000_000);
    let mut b = board();
    let mut idle = Vec::new();
    idle.extend_from_slice(&SRAM_END.to_le_bytes());
    idle.extend_from_slice(&(FLASH + 8 + 1).to_le_bytes());
    idle.extend_from_slice(&0xE7FE_u16.to_le_bytes()); // b .
    b.load(&elf(vec![Ph::load(FLASH, FLASH, &idle, 12)]))
        .unwrap();
    assert_eq!(b.machine().run_for(ms(1)).unwrap(), Exit::TimeReached);
    let cycles = b.machine().cpu_cycles().get();
    assert!(
        (4_000..4_004).contains(&cycles),
        "1 ms at 4 MHz, up to one branch beyond: {cycles}"
    );
}

/// `movs r3,#0x2e; cmp r3,#0x2c; it eq; moveq r3,#0; b .` after the vector table, so `moveq` must not
/// execute. Every split of the run (one cycle per instruction here, the branch 3) gives the same state, also
/// when a run ends between `it` and `moveq`; the flags and ITSTATE translated blocks write are the core's.
#[test]
fn a_run_ending_inside_an_it_block_keeps_its_state() {
    let mut fw = Vec::new();
    fw.extend_from_slice(&SRAM_END.to_le_bytes());
    fw.extend_from_slice(&(FLASH + 8 + 1).to_le_bytes());
    for half in [0x232E_u16, 0x2B2C, 0xBF08, 0x2300, 0xE7FE] {
        fw.extend_from_slice(&half.to_le_bytes());
    }
    let image = elf(vec![Ph::load(FLASH, FLASH, &fw, 0x20)]);
    let cycle = SimDuration::from_ps(250_000);
    for split in 1..8 {
        let mut b = board();
        b.load(&image).unwrap();
        b.machine()
            .run_for(SimDuration::from_ps(split * 250_000))
            .unwrap();
        if split == 3 {
            let r = b.machine().core::<CortexM>().unwrap().registers();
            assert_eq!((r.r[15], r.it), (FLASH + 0xE, 0x08), "between it and moveq");
        }
        b.machine().run_for(cycle).unwrap();
        b.machine().run_for(ms(1)).unwrap();
        let r = b.machine().core::<CortexM>().unwrap().registers();
        assert_eq!(
            (r.r[3], r.z(), r.c, r.n()),
            (0x2E, 0, 1, 0),
            "split after {split} cycles"
        );
        assert_eq!((r.r[15], r.it), (FLASH + 0x10, 0), "at `b .`");
    }
}
