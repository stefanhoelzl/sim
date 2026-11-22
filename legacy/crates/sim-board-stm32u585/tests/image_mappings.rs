//! The engine's image mappings on the Bench and the Full board (mmio.md "Register image"): each site of a modeled
//! peripheral's window maps its block's registered image, the secure alias a mapping of its own; the core's window
//! maps none, and a stub has no image; TIM2, TIM3, and TIM4, 1 KiB apart, have a mapping each
//! (on one page at 4 KiB pages, through its chain). No host memory reader sees an image page as memory. A model's
//! table lists only the image entries that read its cells, however many mappings the board has.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board, Full};
use sim_loader::Image;
use sim_machine::Machine;
use sim_periph_stm32::u585;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

/// The peripheral windows of the U585, the non-secure ones and their secure aliases.
const PERIPHERALS: std::ops::Range<u32> = 0x4000_0000..0x5800_0000;

/// Register addresses of the core's window: `VTOR`, the `SysTick` `CSR`, and the start of the window.
const CORE: [u32; 3] = [0xE000_ED08, 0xE000_E010, 0xE000_0000];

fn mapped(m: &Machine, addr: u32) -> usize {
    m.image_at(addr)
        .unwrap_or_else(|| panic!("{addr:#x} has a mapping"))
        .0
        .index()
}

/// The checks both boards pass: the core unmapped, USART1 and its secure alias mapped apart, TIM2..TIM4 chained
/// on their shared page, and an image page no host memory.
fn check(m: &Machine) {
    for addr in CORE {
        assert_eq!(m.image_at(addr), None, "the core's window: {addr:#x}");
    }
    let usart1 = mapped(m, u585::USART1.base.get());
    let secure = mapped(m, u585::SEC_USART1.base.get());
    assert_ne!(usart1, secure, "a mapping per window site");
    let timers = [u585::TIM2, u585::TIM3, u585::TIM4].map(|w| mapped(m, w.base.get()));
    assert!(
        timers[0] != timers[1] && timers[1] != timers[2] && timers[0] != timers[2],
        "{timers:?}"
    );
    let mut word = [0; 4];
    assert!(!m.read_memory(u585::USART1.base.get(), &mut word));
    assert_eq!(
        m.image_at(u585::USART1.base.get() + 0x3FC),
        None,
        "no register at the window's end"
    );
}

#[test]
fn the_bench_board_maps_each_window_site_and_not_the_core() {
    let mut board = Board::new(Bench::new(), MemConsole::new());
    check(board.machine());
}

#[test]
fn the_full_board_maps_each_window_site_and_not_the_core() {
    let mut board = Board::new(Full::new(), MemConsole::new());
    check(board.machine());
    let exti = u585::EXTI.base.get();
    assert_eq!(board.machine().image_at(exti), None, "a stub has no image");
}

/// The distinct image mappings over the peripheral windows of the U585 ([`PERIPHERALS`], one probe per 1 KiB, the
/// smallest window).
fn mappings(m: &Machine) -> usize {
    let probes = PERIPHERALS.step_by(0x400);
    let mut ids: Vec<usize> = probes
        .filter_map(|addr| m.image_at(addr))
        .map(|(id, _)| id.index())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids.len()
}

/// TIM2's image entries after 2 ms of P2, which reads TIM2 `CNT` through its formula, on a board made by `make`,
/// and the board's image mappings.
fn tim2_entries(make: fn() -> Board<MemConsole>) -> (usize, usize) {
    const P2: &[u8] = include_bytes!("firmware/p2-timebase-endless.elf");
    let mut board = make();
    board.load(&Image::from_elf(P2).unwrap()).unwrap();
    let m = board.machine();
    m.run_for(SimDuration::from_ps(2_000_000_000)).unwrap();
    assert_eq!(m.image_entries("no such slot"), None);
    (m.image_entries("tim2").unwrap(), mappings(m))
}

/// A model's table lists only the image entries that read its cells (image entries are
/// keyed in a sorted list of each model's `Positions`, never a dense table over every mapping's slots): TIM2's list
/// is as long on the Full board, with its 40 mappings, as on the Bench board, with 16.
#[test]
fn a_model_lists_only_the_image_entries_that_read_its_cells_whatever_the_mappings() {
    let (bench, bench_mappings) = tim2_entries(|| Board::new(Bench::new(), MemConsole::new()));
    let (full, full_mappings) = tim2_entries(|| Board::new(Full::new(), MemConsole::new()));
    assert!(bench > 0, "P2's formula lists TIM2's entry");
    assert_eq!((bench_mappings, full_mappings), (16, 40));
    assert_eq!(bench, full);
}
