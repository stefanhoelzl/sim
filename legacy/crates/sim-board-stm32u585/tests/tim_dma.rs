//! TIM2..TIM4 and GPDMA1 in the U585 bench machine (`Bench`): the `[machine]` tests of crates/sim-periph-stm32/spec/tim/tests.md
//! and crates/sim-periph-stm32/spec/gpdma/tests.md (A-u585-tim-dma, board part; deferred lists `tests/tim/DEFERRED.md` and
//! `tests/gpdma/DEFERRED.md` of sim-periph-stm32). Names are the plan names (`tim_NNN_*`, `gpdma_NNN_*`).
//!
//! The board's public API gives no access to the models (no handles, no bus port for the host), so every test runs
//! firmware: `tests/firmware/tim_dma.c` per case (built by `gen.py`) prints what the wiring decides, or leaves the
//! DMA's writes in SRAM4 for the test to sample at exact instants. The host runs the machine in steps of one hclk
//! cycle `c` = 250 ns (4 MHz, `RESET_HCLK`) whose ends lie half a cycle after a slot instant, so no sampled event
//! sits on a step end (the core sleeps in WFI, the GPDMA slots and the timer edges are multiples of `c`); the first
//! write into a buffer fixes the slot instant `T1` from which the expected instants follow (relative to the first
//! write, the CPU's cycle count never enters). Expected values come from crates/sim-periph-stm32/spec/tim/spec.md, crates/sim-periph-stm32/spec/gpdma/spec.md and
//! RM0456 r7, never from running the model. The `tim_dma.c` cases run at the 4 MHz reset clock; the S3 images call
//! the bench's `plat_init` and run at 160 MHz (cycle 6250 ps), where `gpdma_122_s3_dma` pins exact picoseconds.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::{Exit, Warned};
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const GATED: &[u8] = include_bytes!("firmware/tim-dma-gated.elf");
const BASES: &[u8] = include_bytes!("firmware/tim-dma-bases.elf");
const IRQS: &[u8] = include_bytes!("firmware/tim-dma-irqs.elf");
const RESET: &[u8] = include_bytes!("firmware/tim-dma-reset.elf");
const TIMDMA: [&[u8]; 3] = [
    include_bytes!("firmware/tim-dma-t0.elf"),
    include_bytes!("firmware/tim-dma-t1.elf"),
    include_bytes!("firmware/tim-dma-t2.elf"),
];
const REARM: &[u8] = include_bytes!("firmware/tim-dma-rearm.elf");
const USART: &[u8] = include_bytes!("firmware/tim-dma-usart.elf");
const BUS: &[u8] = include_bytes!("firmware/tim-dma-bus.elf");
const S3_DMA: &[u8] = include_bytes!("firmware/s3-dma.elf");
const S3_TIMDMA: &[u8] = include_bytes!("firmware/s3-timdma.elf");

/// One hclk cycle `c` (4 MHz) in picoseconds, and half of it.
const C_PS: u64 = 250_000;
const HALF: u64 = C_PS / 2;

/// The S3 images call the bench's `plat_init`, which runs SYSCLK at 160 MHz through PLL1 (M = 1, N = 80, R = 2:
/// 4 MHz / 1 x 80 / 2; all bus prescalers 1): one hclk cycle is 1e12 / 160e6 = 6250 ps, a whole number of
/// picoseconds, so cycle `m` of the epoch starts at `t0 + 6250 m` ps exactly.
const C160_PS: u64 = 6_250;

/// The exact picosecond at which the word at `addr` leaves `old`, searched in steps of 1 ps in `(from, to_ps]`;
/// the word is `old` at `from`.
#[track_caller]
fn change_ps(
    board: &mut Board<MemConsole>,
    id: &str,
    addr: u32,
    old: u32,
    (from, to_ps): (u64, u64),
) -> u64 {
    for t in from + 1..=to_ps {
        to(board, t, (id, "the exact write instant"));
        if word(board, addr) != old {
            return t;
        }
    }
    panic!("{id}: the word at {addr:#x} did not change in ({from}, {to_ps}] ps");
}

/// The end of the first step (a multiple of 6250 ps, one 160 MHz cycle) of a fresh run of `elf` after
/// which the word at `addr` is not 0.
#[track_caller]
fn first_step_with_change(elf: &[u8], id: &str, addr: u32) -> u64 {
    let mut board = boot(elf);
    let mut end = C160_PS;
    loop {
        assert!(
            end < 20_000_000_000,
            "{id}: the word at {addr:#x} never left 0"
        );
        to(&mut board, end, (id, "the first changed word"));
        if word(&mut board, addr) != 0 {
            return end;
        }
        end += C160_PS;
    }
}

/// The SRAM4 buffers of `tim_dma.c` (case TIMDMA: buffer `t` at `+ 0x1000 t`, 600 items; case REARM: one buffer of
/// 3000 items) and their sentinel.
const SRAM4: u32 = 0x2800_0000;
const SENTINEL: u32 = 0xFFFF_FFFF;
const TIMDMA_ITEMS: u32 = 600;

/// The update period of the bench timers: ARR + 1 = 40 kernel cycles at 4 MHz (100 kHz updates).
const UPDATE_C: u64 = 40;

/// The TIM2..TIM4 update requests of GPDMA1 (RM0456 r7 Table 137 p.689) per timer index.
const REQSEL: [u32; 3] = [60, 65, 71];

fn boot(elf: &[u8]) -> Board<MemConsole> {
    let mut board = Board::new(Bench::new(), MemConsole::new());
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    board
}

/// `boot`, with the SRAM4 buffers of `tim_dma.c` (3 x 0x1000 bytes from `SRAM4`) preset to the sentinel.
fn boot_buffers(elf: &[u8]) -> Board<MemConsole> {
    let mut board = boot(elf);
    assert!(board.machine().write_memory(SRAM4, &[0xFF; 0x3000]));
    board
}

fn stdout(board: &Board<MemConsole>) -> String {
    String::from_utf8(board.semihosting().console().stdout.clone()).unwrap()
}

/// Runs to the absolute time `ps`; the guest must not have ended before.
#[track_caller]
fn to(board: &mut Board<MemConsole>, ps: u64, (id, awaiting): (&str, &str)) {
    let now = board.machine().now().as_ps();
    if ps <= now {
        return;
    }
    match board
        .machine()
        .run_for(SimDuration::from_ps(ps - now))
        .unwrap()
    {
        Exit::TimeReached => {}
        other => panic!(
            "{id}: stopped with {other:?} before {ps} ps, awaiting {awaiting}: {}",
            stdout(board)
        ),
    }
}

/// Runs the guest to its exit; the exit code and the board.
fn run_exit(elf: &[u8]) -> (i32, Board<MemConsole>) {
    let mut board = boot(elf);
    let slice = SimDuration::from_ps(1_000_000_000_000);
    for _ in 0..10 {
        match board.machine().run_for(slice).unwrap() {
            Exit::ProbeExit(code) => return (code, board),
            Exit::TimeReached => {}
            other => panic!("stopped: {other:?}"),
        }
    }
    panic!("no exit within 10 s of simulated time");
}

/// What a case printed: `tag key=value key=value ...` per line.
struct Out {
    lines: Vec<(String, Vec<(String, String)>)>,
    all: String,
    code: i32,
    warnings: Vec<Warned>,
}

impl Out {
    fn of(code: i32, board: &mut Board<MemConsole>) -> Self {
        let warnings = board.machine().take_warnings().kept;
        let all = stdout(board);
        let lines = all
            .lines()
            .filter_map(|l| {
                let mut it = l.split(' ');
                let tag = it.next()?.to_owned();
                let kv = it
                    .filter_map(|p| p.split_once('='))
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect();
                Some((tag, kv))
            })
            .collect();
        Self {
            lines,
            all,
            code,
            warnings,
        }
    }

    fn get(&self, id: &str, tag: &str, key: &str, want: &str) -> String {
        self.lines
            .iter()
            .filter(|(t, _)| t == tag)
            .find_map(|(_, kv)| kv.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()))
            .unwrap_or_else(|| panic!(
                "{id}: no `{tag} ... {key}=` in the output (expected {want}); the firmware ended with exit {}:\n{}",
                self.code, self.all
            ))
    }

    /// `tag key=` must read `want`.
    #[track_caller]
    fn is(&self, id: &str, tag: &str, key: &str, want: &str) {
        let got = self.get(id, tag, key, want);
        assert_eq!(
            got, want,
            "{id}: `{tag} {key}`: expected {want}, got {got}\n{}",
            self.all
        );
    }

    /// The hexadecimal value of `tag key=` has `mask` bits equal to `want` (the other bits are not asserted).
    #[track_caller]
    fn bits(&self, id: &str, (tag, key): (&str, &str), mask: u32, want: u32) {
        let got = u32::from_str_radix(
            &self.get(id, tag, key, &format!("{want:#x} under mask {mask:#x}")),
            16,
        )
        .unwrap();
        assert_eq!(
            got & mask,
            want,
            "{id}: `{tag} {key}` = {got:#010x} under mask {mask:#x}: expected {want:#x}\n{}",
            self.all
        );
    }
}

/// A case that ran to its exit: its output. The test checks the expected keys first and ends with
/// [`Out::finish`], so the first missing or wrong key is the first failure.
fn case(elf: &[u8]) -> Out {
    let (code, mut board) = run_exit(elf);
    Out::of(code, &mut board)
}

impl Out {
    /// The firmware ended normally and raised no warning: the bridge widens a sub-word access to an APB register
    /// without one (USART-118-sub-word-access, TIM's P8), and no model warns for what these images do.
    #[track_caller]
    fn finish(&self, id: &str) {
        assert!(
            self.all.ends_with("BENCH-END ok\n") && self.code == 0,
            "{id}: the firmware did not finish (exit {}):\n{}",
            self.code,
            self.all
        );
        assert!(
            self.warnings.is_empty(),
            "{id}: expected no warning, got {:?}",
            self.warnings
        );
    }
}

// ---- sampling at exact instants ----------------------------------------------------------------------------------

fn word(board: &mut Board<MemConsole>, addr: u32) -> u32 {
    let mut b = [0u8; 4];
    assert!(
        board.machine().read_memory(addr, &mut b),
        "no memory at {addr:#x}"
    );
    u32::from_le_bytes(b)
}

fn words(board: &mut Board<MemConsole>, addr: u32, n: u32) -> Vec<u32> {
    (0..n).map(|i| word(board, addr + 4 * i)).collect()
}

/// The slot instant of the first change of the word at `addr` from `sentinel` (steps of `c` ending half a cycle
/// after a slot instant); gives up after `limit_ps`.
#[track_caller]
fn first_change(
    board: &mut Board<MemConsole>,
    id: &str,
    addr: u32,
    sentinel: u32,
    limit_ps: u64,
) -> u64 {
    let mut end = HALF;
    while end < limit_ps {
        to(board, end, (id, "the first item written to the buffer"));
        if word(board, addr) != sentinel {
            return end - HALF;
        }
        end += C_PS;
    }
    panic!(
        "{id}: the word at {addr:#x} never left {sentinel:#x} within {limit_ps} ps:\n{}",
        stdout(board)
    );
}

/// The number of words from `addr` on that left the sentinel, counted up to `limit` (the buffer fills from the
/// front, so these are the first words).
fn written(board: &mut Board<MemConsole>, addr: u32, limit: u32) -> u32 {
    (0..limit)
        .take_while(|&i| word(board, addr + 4 * i) != SENTINEL)
        .count()
        .try_into()
        .unwrap()
}

/// At `t - c/2` the buffer holds `before` words and at `t + c/2` `after`.
#[track_caller]
fn write_at(
    board: &mut Board<MemConsole>,
    id: &str,
    addr: u32,
    t: u64,
    (before, after): (u32, u32),
) {
    to(board, t - HALF, (id, "the item write being sampled"));
    let n = written(board, addr, after + 1);
    assert_eq!(
        n, before,
        "{id}: words written half a cycle before the write at {t} ps: expected {before}, got {n}",
    );
    to(board, t + HALF, (id, "the item write being sampled"));
    let n = written(board, addr, after + 1);
    assert_eq!(
        n, after,
        "{id}: words written half a cycle after the write at {t} ps: expected {after}, got {n}",
    );
}

/// Timer `t` (0..3 = TIM2..TIM4) with its update DMA request and a channel on `REQSEL[t]`, checked for `items`
/// updates: the first item lands at `T1`, item `m` (m >= 1) at `T1 + (40 m - 1) c` (one item per update, the
/// request raised at the update instant and acknowledged by the write: GPDMA-072-request-presence..GPDMA-075-ack-pulse, TIM-060-dma-request-raise, TIM-061-dma-ack-lower, TIM-070-board-mapping; the
/// first item needs its read first, so it is one slot later than `next(t_UEV)`, GPDMA-122-s3-configurations). Returns the board.
#[track_caller]
fn timdma_exact(id: &str, t: usize, items: u32) -> Board<MemConsole> {
    let mut board = boot_buffers(TIMDMA[t]);
    let own = SRAM4 + 0x1000 * u32::try_from(t).unwrap();
    let t1 = first_change(&mut board, id, own, SENTINEL, 20_000_000_000);
    for m in 1..items {
        let at = t1 + (UPDATE_C * u64::from(m) - 1) * C_PS;
        write_at(&mut board, id, own, at, (m, m + 1));
    }
    let got = words(&mut board, own, items);
    let want: Vec<u32> = (0..items).map(|k| 0x1000 + k).collect();
    assert_eq!(got, want, "{id}: items of timer {t}");
    board
}

// ---- tim_001, gpdma_001: windows --------------------------------------------------------------------------------

#[test]
fn tim_001_bases() {
    let id = "TIM-001-register-windows";
    let out = case(BASES);
    let reset = "ffffffff";
    for tag in ["ns", "sec"] {
        for key in ["arr2", "arr3", "arr4"] {
            out.is(id, tag, key, reset);
        }
    }
    // A write to TIM3 leaves TIM2 and TIM4 alone and shows through TIM3's secure alias.
    out.is(id, "after_tim3_write", "arr2", reset);
    out.is(id, "after_tim3_write", "arr3", "00001234");
    out.is(id, "after_tim3_write", "arr4", reset);
    out.is(id, "after_tim3_write", "sec_arr3", "00001234");
    out.finish(id);
}

#[test]
fn gpdma_001_window() {
    let id = "GPDMA-001-register-window";
    let out = case(BASES);
    out.is(id, "gpdma", "c0sr_ns", "00000001");
    out.is(id, "gpdma", "c0sr_sec", "00000001");
    // C0SAR written through the secure alias reads back through the nonsecure one at 0x4002_009C.
    out.is(id, "gpdma", "c0sar_ns", "20001234");
    out.is(id, "gpdma", "c0sar_sec", "20001234");
    out.finish(id);
}

// ---- interrupt lines ------------------------------------------------------------------------------------------

#[test]
fn tim_002_irq_numbers() {
    let id = "TIM-002-interrupt-lines";
    let out = case(IRQS);
    // UIE = 1 and UG: NVIC pending 45, 46, 47 (ISPR1 bits 13, 14, 15), only the timer's own, none after the clear.
    out.is(id, "tim2", "ispr", "00000000,00002000,00000000");
    out.is(id, "tim3", "ispr", "00000000,00004000,00000000");
    out.is(id, "tim4", "ispr", "00000000,00008000,00000000");
    for tag in ["tim2", "tim3", "tim4"] {
        out.is(id, tag, "after", "00000000,00000000,00000000");
    }
    out.finish(id);
}

#[test]
fn gpdma_002_irq_numbers() {
    let id = "GPDMA-002-channel-interrupts";
    let out = case(IRQS);
    // A completed transfer with TCIE: channels 0, 7, 8, 15 set NVIC pending 29 (ISPR0 bit 29), 36 (ISPR1 bit 4),
    // 80 (ISPR2 bit 16), 87 (ISPR2 bit 23).
    for (tag, ispr) in [
        ("ch0", "20000000,00000000,00000000"),
        ("ch7", "00000000,00000010,00000000"),
        ("ch8", "00000000,00000000,00010000"),
        ("ch15", "00000000,00000000,00800000"),
    ] {
        out.is(id, tag, "sr", "00000301");
        out.is(id, tag, "ispr", ispr);
        out.is(id, tag, "after", "00000000,00000000,00000000");
    }
    out.finish(id);
}

// ---- bus clock gating -----------------------------------------------------------------------------------------

#[test]
fn tim_071_bus_off() {
    let id = "TIM-071-bus-clock-off";
    // The firmware's bus clocks are off at boot: reads 0, the writes of 5 are ignored (no trace warning: `case`
    // fails on any), and after the enable and the dummy read the registers answer with their reset values.
    let out = case(GATED);
    for key in ["tim2_arr", "tim3_arr", "tim4_arr"] {
        out.is(id, "gated", key, "00000000");
        out.is(id, "enabled", key, "ffffffff");
    }
    out.finish(id);
}

#[test]
fn gpdma_012_bus_clock_off() {
    let id = "GPDMA-012-hclk-gating";
    // GPDMA1EN = 0: reads of the window 0, the write of C0SAR ignored without a warning; after the enable and the
    // dummy read C0SR = 1 and C0SAR still 0. (A DMA access into a gated window by a master is gpdma_121.)
    let out = case(GATED);
    out.is(id, "gated", "gpdma_c0sr", "00000000");
    out.is(id, "enabled", "gpdma_c0sr", "00000001");
    out.is(id, "enabled", "gpdma_c0sar", "00000000");
    out.finish(id);
}

// ---- board wiring ----------------------------------------------------------------------------------------------

#[test]
fn tim_003_dma_mapping() {
    // Only timer t is started; three channels wait on REQSEL 60, 65, 71 with a buffer each. The channel of
    // REQSEL[t] moves its items, one per update, the other two buffers stay untouched.
    for t in 0..3 {
        let id = format!(
            "TIM-003-update-dma-requests (TIM{}, request {})",
            t + 2,
            REQSEL[t]
        );
        let mut board = boot_buffers(TIMDMA[t]);
        let own = SRAM4 + 0x1000 * u32::try_from(t).unwrap();
        let t1 = first_change(&mut board, &id, own, SENTINEL, 20_000_000_000);
        // 20 updates later: 21 items in the own buffer (T1 + 799 c is the 21st write).
        to(
            &mut board,
            t1 + (UPDATE_C * 20 - 1) * C_PS + HALF,
            (&id, "the 21st item of the own buffer"),
        );
        assert_eq!(
            written(&mut board, own, 40),
            21,
            "{id}: items of the own buffer"
        );
        for other in (0..3).filter(|&o| o != t) {
            let buf = SRAM4 + 0x1000 * u32::try_from(other).unwrap();
            assert_eq!(
                written(&mut board, buf, TIMDMA_ITEMS),
                0,
                "{id}: the channel on request {} moved items",
                REQSEL[other]
            );
        }
    }
}

#[test]
fn tim_070_board() {
    // Kernel clock 4 MHz (update period 40 c), upd_dma -> request, ack -> upd_dma_ack: one item per update, each
    // exactly where TIM-060-dma-request-raise, TIM-061-dma-ack-lower and GPDMA-122-s3-configurations put it, for 100 updates of each timer.
    for (t, req) in REQSEL.iter().enumerate() {
        let id = format!("TIM-070-board-mapping (TIM{}, request {})", t + 2, req);
        let mut board = timdma_exact(&id, t, 100);
        for other in (0..3).filter(|&o| o != t) {
            let buf = SRAM4 + 0x1000 * u32::try_from(other).unwrap();
            assert_eq!(
                written(&mut board, buf, TIMDMA_ITEMS),
                0,
                "{id}: the channel on request {} moved items",
                REQSEL[other]
            );
        }
    }
    // Reset: a system reset request resets the timers' registers (and the counter of a running timer).
    let id = "TIM-070-board-mapping (reset)";
    let out = case(RESET);
    out.is(id, "reset", "tim2_cr1", "00000000");
    out.is(id, "reset", "tim2_dier", "00000000");
    out.is(id, "reset", "tim2_psc", "00000000");
    out.is(id, "reset", "tim2_arr", "ffffffff");
    out.is(id, "reset", "tim3_arr", "ffffffff");
    out.is(id, "reset", "cnt", "00000000");
    out.finish(id);
}

#[test]
fn tim_070_s3_timdma() {
    // The bench scenario S3-timdma on the machine: TIM2 updates at 100 kHz, GPDMA1 writes the table to GPIOA BSRR,
    // 100 blocks of 1000 transfers, the ISR re-arms. It cannot end before 100000 updates (1 s) have passed; no model
    // warns (the bench configurations are valid). The instants of the writes are gpdma_122_s3_timdma (the board
    // has no pin observation).
    let id = "TIM-070-board-mapping (S3-timdma)";
    let (code, mut board) = run_exit(S3_TIMDMA);
    assert_eq!(
        stdout(&board),
        "BENCH scenario=S3-timdma target=u585 transfers=100000 irqs=100 sim_us=1000000\nBENCH-END ok\n",
        "{id}"
    );
    assert_eq!(code, 0, "{id}");
    assert!(
        board.machine().now().as_ps() >= 1_000_000_000_000,
        "{id}: 100000 updates of 10 us take at least 1 s, ended at {} ps",
        board.machine().now().as_ps()
    );
    let warnings = board.machine().take_warnings().kept;
    assert!(warnings.is_empty(), "{id}: warnings: {warnings:?}");
}

#[test]
fn gpdma_120_board() {
    let id = "GPDMA-120-board-mapping";
    // USART1 tx_dma on request 25: the 3 bytes are moved as the transmitter asks (TCF, BNDT 0, SAR advanced by 3);
    // rx_dma on request 24 is a different line: the channel waiting on it moved nothing.
    // (The bridge widens each of the 3 bytes written to TDR, without a warning, P8.)
    let out = case(USART);
    out.bits(id, ("usart_tx", "ch2_sr"), 0x501, 0x101); // TCF set, DTEF clear (IDLEF 1)
    out.is(id, "usart_tx", "ch2_br1", "0");
    out.is(id, "usart_tx", "ch2_sar_advance", "3");
    out.is(id, "usart_rx", "ch3_br1", "3");
    out.is(id, "usart_rx", "ch3_en", "1");
    out.finish(id);
    // TIM2 upd_dma -> request[60], ack[60] -> upd_dma_ack: one item per update.
    timdma_exact("GPDMA-120-board-mapping (TIM2, request 60)", 0, 20);
    // clock: the transfer's slots are hclk cycles (gpdma_122_s3_dma pins them); reset: the system reset resets the
    // channel (registers and the running transfer).
    let id = "GPDMA-120-board-mapping (reset)";
    let out = case(RESET);
    out.is(id, "reset", "gpdma_c0sr", "00000001");
    out.is(id, "reset", "gpdma_c0cr", "00000000");
    out.is(id, "reset", "gpdma_c0br1", "00000000");
    out.is(id, "reset", "gpdma_c0sar", "00000000");
    out.is(id, "reset", "started", "1"); // the transfer had visibly started (at least one word copied)
    out.is(id, "reset", "partial", "1");
    out.is(id, "reset", "unchanged", "1");
    out.finish(id);
    // irq(x) -> NVIC 29..36 / 80..87: gpdma_002_irq_numbers.
}

#[test]
fn gpdma_121_machine_bus() {
    let id = "GPDMA-121-machine-decoding";
    // The three sub-word writes (byte and half-word to TIM2 ARR, byte to USART1 TDR), the gated word write, and the
    // refused accesses raise no warning (USART-118-sub-word-access).
    let out = case(BUS);
    // A write into a gated window is ignored without DTEF (TCF, HTF, IDLEF); the register keeps its reset value.
    out.is(id, "gated_write", "sr", "00000301");
    out.is(id, "gated_write", "tim2_arr", "ffffffff");
    // An 8-bit (16-bit) write to an APB register arrives as a 32-bit write with the data duplicated.
    out.bits(id, ("byte_write", "sr"), 0x500, 0x100);
    out.is(id, "byte_write", "tim2_arr", "5a5a5a5a");
    out.bits(id, ("half_write", "sr"), 0x500, 0x100);
    out.is(id, "half_write", "tim2_arr", "12341234");
    // The byte write into USART1 TDR reaches the USART: the transmit-complete flag, set before, is cleared.
    out.bits(id, ("tdr_write", "sr"), 0x500, 0x100);
    out.is(id, "tdr_write", "tc_before", "1");
    out.is(id, "tdr_write", "tc_after", "0");
    // An access to an address with no memory or model is a bus error (DTEF, IDLEF), no EN.
    out.is(id, "unmapped_dst", "sr", "00000401");
    out.is(id, "unmapped_dst", "en", "0");
    out.is(id, "unmapped_src", "sr", "00000401");
    out.is(id, "unmapped_src", "en", "0");
    // A write into translated code invalidates the block: the second call runs the patched instruction.
    out.bits(id, ("code", "sr"), 0x500, 0x100);
    out.is(id, "code", "before", "1");
    out.is(id, "code", "after", "2");
    out.finish(id);
}

// ---- the S3 configurations on the machine ----------------------------------------------------------------------

/// The address of the ELF symbol `name`.
fn symbol(elf: &[u8], name: &str) -> u32 {
    Image::from_elf(elf)
        .unwrap()
        .symbols()
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no symbol {name}"))
        .addr
        .get()
}

#[test]
fn gpdma_122_s3_dma() {
    // S3-dma (channel 0, SWREQ, 1024 words, destination dst[0] for block 0) on the 160 MHz clock its plat_init
    // selects (c = 6250 ps): with EN written at cycle w the word i is written at the start of cycle w + 2 + 2 i
    // (GPDMA-052-software-request), so the last write, which sets TCF, is at w + 2050 (t_w + 2048 c). w is not
    // visible; word 1 is the first word that differs from the zero destination (src[0] = block number 0), at
    // cycle K = w + 4, word i at cycle K + 2 i - 2, i.e. at T1 + 6250 (2 i - 2) ps. Words 2 and 3 are the anchors
    // (observed to the picosecond) and must sit 2 c = 12500 ps after their predecessor; every other word must
    // then sit exactly at its cycle start: still 0 one picosecond before, written at the instant itself.
    let id = "GPDMA-122-s3-configurations (S3-dma)";
    let dst = symbol(S3_DMA, "dst");
    // The first change of word 1: steps of 6250 ps (one cycle), then the exact picosecond within the last step.
    let end = first_step_with_change(S3_DMA, id, dst + 4);
    // Time only moves forward: a second run, in one slice to the start of that step (the instants do not depend on
    // how a run is sliced), then 1 ps steps.
    let mut board = boot(S3_DMA);
    to(
        &mut board,
        end - C160_PS,
        (id, "the step of the first change"),
    );
    let t1 = change_ps(&mut board, id, dst + 4, 0, (end - C160_PS, end));
    let src = |i: u32| i.wrapping_mul(0x9E37_79B9);
    // Words 2 and 3, 2 cycles after their predecessor: searched in 2 c = 12500 ps +- 500 ps, then pinned exactly.
    let t2 = change_ps(&mut board, id, dst + 8, 0, (t1 + 12_000, t1 + 13_000));
    let t3 = change_ps(&mut board, id, dst + 12, 0, (t2 + 12_000, t2 + 13_000));
    assert_eq!(word(&mut board, dst + 8), src(2), "{id}: word 2");
    assert_eq!(word(&mut board, dst + 12), src(3), "{id}: word 3");
    assert_eq!(
        [t2 - t1, t3 - t2],
        [2 * C160_PS, 2 * C160_PS],
        "{id}: the writes of words 1, 2, 3 at {:?} ps are not 2 cycles of 160 MHz apart",
        [t1, t2, t3]
    );
    for i in [4_u32, 5, 100, 512, 1022, 1023] {
        let d = 2 * u64::from(i) - 2;
        let at = t1 + C160_PS * d;
        to(&mut board, at - 1, (id, "the word write being sampled"));
        assert_eq!(
            word(&mut board, dst + 4 * i),
            0,
            "{id}: word {i} one picosecond before its write at word 1 + {d} cycles = {at} ps"
        );
        to(&mut board, at, (id, "the word write being sampled"));
        assert_eq!(
            word(&mut board, dst + 4 * i),
            src(i),
            "{id}: word {i} at its write at word 1 + {d} cycles = {at} ps (the last one is t_w + 2048 c)"
        );
    }
    // The destination is verified by the scenario itself, 8 blocks, 8 completion interrupts.
    let (code, mut board) = run_exit(S3_DMA);
    assert_eq!(
        stdout(&board),
        "BENCH scenario=S3-dma target=u585 blocks=8 words=1024 irqs=8 data=ok\nBENCH-END ok\n",
        "{id}"
    );
    assert_eq!(code, 0, "{id}");
    let warnings = board.machine().take_warnings().kept;
    assert!(warnings.is_empty(), "{id}: warnings: {warnings:?}");
}

#[test]
fn gpdma_122_s3_timdma() {
    // The S3-timdma configuration (TIM2, channel 1 on request 60, request per item, ISR re-arm every 1000 items)
    // into a buffer: item k (1-based) lands at A + 40 (k - 1) c - c, where A = T(1) (the first item of the run needs
    // its read first, one slot later: GPDMA-122-s3-configurations): one item per update, none lost across the two re-arms (a lost
    // update moves every later item by 40 c). The first item of blocks 2 and 3 (k = 1001, 2001) is only bounded
    // from below, at A + 40 (k - 1) c (GPDMA-122-s3-configurations: `next(t_UEV) + c`): it waits for the ISR's re-arm, which ends
    // after the next update in this machine (SUSPECTED SPEC DEFECT: the formula assumes the re-arm before the
    // update; the request is held, nothing is lost), and the items after it are exact again.
    let id = "GPDMA-122-s3-configurations (S3-timdma)";
    let blocks_addr = symbol(REARM, "blocks");
    let mut board = boot_buffers(REARM);
    let a = first_change(&mut board, id, SRAM4, SENTINEL, 20_000_000_000);
    for k in 2_u32..=2500 {
        let first = (k - 1) % 1000 == 0;
        let at = a + UPDATE_C * u64::from(k - 1) * C_PS - if first { 0 } else { C_PS };
        if first {
            to(
                &mut board,
                at - HALF,
                (id, "the first item of the next block"),
            );
            let n = written(&mut board, SRAM4, k);
            assert_eq!(
                n,
                k - 1,
                "{id}: item {k} (first of a block) before its earliest instant"
            );
        } else {
            write_at(&mut board, id, SRAM4, at, (k - 1, k));
        }
    }
    to(
        &mut board,
        a + (UPDATE_C * 3000 + 1000) * C_PS,
        (id, "the end of the third block"),
    );
    let got = words(&mut board, SRAM4, 3000);
    let want: Vec<u32> = (0..3000).map(|i| 0x1000 + i % 1000).collect();
    assert_eq!(got, want, "{id}: the three blocks");
    assert_eq!(
        word(&mut board, blocks_addr),
        3,
        "{id}: transfer-complete interrupts"
    );
}
