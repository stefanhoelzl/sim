//! The core's system control space on the CPU-only machine: guest accesses reach it through the board's bus path.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Board, CpuOnly};
use sim_loader::Image;
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};
use sim_machine::Exit;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;
const SRAM_END: u32 = 0x200C_0000;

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

/// Guest code writes `value` to the word at `addr` and stores what it reads back at `SRAM + 0x10`: the SCS
/// registers are reached through the core's bus path, which the host memory access does not use.
fn scs_round_trip(addr: u32, value: u32) -> u32 {
    let mut fw = Vec::new();
    fw.extend_from_slice(&SRAM_END.to_le_bytes());
    fw.extend_from_slice(&(FLASH + 8 + 1).to_le_bytes());
    for half in [
        0x4803_u16, // 0x08 ldr r0, [pc, #12] -> 0x18 (address)
        0x4904,     // 0x0A ldr r1, [pc, #16] -> 0x1C (value)
        0x6001,     // 0x0C str r1, [r0]
        0x6802,     // 0x0E ldr r2, [r0]
        0x4B03,     // 0x10 ldr r3, [pc, #12] -> 0x20 (SRAM + 0x10)
        0x601A,     // 0x12 str r2, [r3]
        0xE7FE,     // 0x14 b .
        0xBF00,     // 0x16 nop
    ] {
        fw.extend_from_slice(&half.to_le_bytes());
    }
    for word in [addr, value, SRAM + 0x10] {
        fw.extend_from_slice(&word.to_le_bytes());
    }
    let mut b = board();
    b.load(&elf(vec![Ph::load(FLASH, FLASH, &fw, 0x24)]))
        .unwrap();
    assert_eq!(b.machine().run_for(ms(1)).unwrap(), Exit::TimeReached);
    let mut back = [0; 4];
    assert!(b.machine().read_memory(SRAM + 0x10, &mut back));
    u32::from_le_bytes(back)
}

#[test]
fn the_scs_reads_back_what_the_guest_writes_through_the_board_path() {
    // NVIC_IPR0 (0xE000E400): four priority bits per byte, the upper nibble of each.
    assert_eq!(scs_round_trip(0xE000_E400, 0xA5A5_A5A5), 0xA0A0_A0A0);
    // SCB_SHPR3 (0xE000ED20): PendSV and SysTick priorities.
    assert_eq!(scs_round_trip(0xE000_ED20, 0x4050_0000), 0x4050_0000);
}
