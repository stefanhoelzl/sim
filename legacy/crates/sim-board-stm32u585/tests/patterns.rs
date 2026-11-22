//! The pattern images of the speed check (tools/bench/README.md "The gate's speed check", `machine_perf_runner`
//! `machine/p1_uart_tx` to `machine/p4_gpio_bitbang`) run their pattern: each image runs on the bench board with a full
//! recorder past its start-up, then 1 ms more, and the accesses per register and the exception entries of that
//! millisecond come from the difference of the two profiles ([`Window`]). An image that does not run its pattern
//! fails here, for example P1 without its baud-rate set-up sends about 62 characters per ms instead of 11 or 12.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::collections::{BTreeMap, BTreeSet};

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::{EngineConfig, Exit, Recorder};
use sim_profile::{LabelValue, Profile, Stack};
use sim_semihost::MemConsole;
use sim_types::SimDuration;

/// The simulated time before the window: past `plat_init` and its switch to the 160 MHz PLL clock.
const STARTUP: SimDuration = SimDuration::from_ps(5_000_000_000);
/// The window: 1 ms, one iteration of the workloads.
const WINDOW: SimDuration = SimDuration::from_ps(1_000_000_000);

/// The exception number of `SysTick`.
const SYSTICK: i64 = 15;
/// The exception number of the TIM2 interrupt (IRQ 45).
const TIM2_IRQ: i64 = 16 + 45;

/// The `calls` of each sample of the 1 ms window.
struct Window(BTreeMap<Stack, i64>);

/// The `calls` of each sample of `profile`.
fn calls(profile: &Profile) -> BTreeMap<Stack, i64> {
    let column = profile
        .sample_types()
        .iter()
        .position(|t| t.name == "calls")
        .unwrap();
    profile
        .samples()
        .map(|(stack, values)| (stack.clone(), values[column]))
        .collect()
}

impl Window {
    /// Runs `elf` on the bench board for [`STARTUP`], then for [`WINDOW`], and subtracts the profile at the start of
    /// the window from the one at its end, per stack.
    fn of(elf: &[u8]) -> Window {
        let mut board = Board::with_recorder(
            Bench::new(),
            MemConsole::new(),
            EngineConfig::compile_first(),
            Recorder::full(),
        );
        board.load(&Image::from_elf(elf).unwrap()).unwrap();
        assert_eq!(board.machine().run_for(STARTUP).unwrap(), Exit::TimeReached);
        let before = calls(&board.machine().profiler().collect());
        assert_eq!(board.machine().run_for(WINDOW).unwrap(), Exit::TimeReached);
        let mut window = calls(&board.machine().profiler().collect());
        for (stack, n) in before {
            *window.entry(stack).or_insert(0) -= n;
        }
        Window(window)
    }

    /// The accesses to `register` (`<slot>.<register> r` or `w`) by the PC they were made at: the samples
    /// `guest:* ◄ mmio ◄ reg:<register>`, with or without the model frame of the routed path (as the mmio view counts).
    fn pcs(&self, register: &str) -> BTreeMap<u64, i64> {
        let mut pcs = BTreeMap::new();
        for (stack, &n) in &self.0 {
            if let [root, mmio, reg, model @ ..] = stack.frames.as_slice()
                && root.name.starts_with("guest:")
                && mmio.name == "mmio"
                && reg.name.strip_prefix("reg:") == Some(register)
                && model.len() <= 1
                && model.iter().all(|m| m.name.starts_with("model:"))
            {
                *pcs.entry(root.address.unwrap()).or_insert(0) += n;
            }
        }
        pcs.retain(|_, n| *n != 0);
        pcs
    }

    /// The accesses to `register` ([`Window::pcs`]).
    fn accesses(&self, register: &str) -> i64 {
        self.pcs(register).values().sum()
    }

    /// The accesses to every register of `slot` in `direction` (`r` or `w`).
    fn accesses_of(&self, slot: &str, direction: char) -> i64 {
        let (prefix, suffix) = (format!("{slot}."), format!(" {direction}"));
        let registers: BTreeSet<&str> = (self.0.keys())
            .filter_map(|s| s.frames.get(2)?.name.strip_prefix("reg:"))
            .filter(|r| r.starts_with(&prefix) && r.ends_with(&suffix))
            .collect();
        registers.into_iter().map(|r| self.accesses(r)).sum()
    }

    /// The entries of exception `n`, tail-chains included: the `nvic ◄ entry` and `nvic ◄ tailchain` samples labeled
    /// with it (as the irq view counts).
    fn entries(&self, n: i64) -> i64 {
        let labeled = |stack: &Stack| {
            (stack.labels.iter()).any(|l| l.key == "exception" && l.value == LabelValue::Num(n))
        };
        let entry = |stack: &Stack| {
            matches!(stack.frames.as_slice(), [_, nvic, kind]
                if nvic.name == "nvic" && ["entry", "tailchain"].contains(&kind.name.as_str()))
        };
        (self.0.iter())
            .filter(|(stack, _)| labeled(stack) && entry(stack))
            .map(|(_, n)| n)
            .sum()
    }
}

/// P1: about 11.5 characters per ms at 115 200 baud, each sent after at least one `ISR.TXE` poll.
#[test]
fn the_uart_pattern_sends_at_115200_baud_after_polling_txe() {
    let w = Window::of(include_bytes!("firmware/p1-uart-tx-endless.elf"));
    let (tdr, isr) = (w.accesses("usart1.TDR w"), w.accesses("usart1.ISR r"));
    assert!((11..=12).contains(&tdr), "{tdr} TDR writes");
    assert!(isr > tdr, "{isr} ISR reads, {tdr} TDR writes");
}

/// The single PC of `pcs`.
#[track_caller]
fn one(what: &str, pcs: &BTreeMap<u64, i64>) -> u64 {
    let at: Vec<u64> = pcs.keys().copied().collect();
    let [pc] = at[..] else {
        panic!("{what} at {at:x?}");
    };
    pc
}

/// P2: 10 `SysTick` exceptions per ms, and the loop reads `SYST_CVR`, `SYST_CSR`, `SYST_CVR`, then `TIM2_CNT`.
#[test]
fn the_timebase_pattern_reads_cvr_csr_cvr_then_the_timer_counter() {
    // The core's SCS registers have no names in the profile, only their index.
    let (csr, cvr, cnt) = ("core.cpu.#15 r", "core.cpu.#17 r", "tim2.CNT r");
    let w = Window::of(include_bytes!("firmware/p2-timebase-endless.elf"));
    let systicks = w.entries(SYSTICK);
    assert!(
        (9..=11).contains(&systicks),
        "{systicks} SysTick exceptions"
    );
    let (status_reads, value_reads, counter_reads) =
        (w.accesses(csr), w.accesses(cvr), w.accesses(cnt));
    assert!(
        2 * status_reads <= value_reads && value_reads <= 2 * status_reads + 2,
        "{value_reads} CVR reads, {status_reads} CSR reads"
    );
    assert!(
        (status_reads - counter_reads).abs() <= 1,
        "{status_reads} CSR reads, {counter_reads} CNT reads"
    );
    let cvr_pcs: Vec<u64> = w.pcs(cvr).into_keys().collect();
    let [first, second] = cvr_pcs[..] else {
        panic!("CVR read at {cvr_pcs:x?}");
    };
    let (at_csr, at_cnt) = (one("CSR read", &w.pcs(csr)), one("CNT read", &w.pcs(cnt)));
    assert!(
        first < at_csr && at_csr < second && second < at_cnt,
        "CVR {first:#x}, CSR {at_csr:#x}, CVR {second:#x}, CNT {at_cnt:#x}"
    );
}

/// P3: 100 TIM2 interrupts per ms, each reading `TIM2_SR` once per flag of `HAL_TIM_IRQHandler` (8), and `TIM2_DIER`
/// once per set flag, and the clear once per set and enabled flag. Only UIF sets (TIM-055-other-flags-never-set), so
/// one `TIM2_DIER` read per interrupt. With TIM-084-capture-compare, CC1IF to CC4IF also set at each `CCRx` match in
/// output mode (RM0456 r7 §55.5.5 p.2323), and the expected `TIM2_DIER` reads per interrupt become 5. `TIM2_DIER`
/// enables only UIE, so the `TIM2_SR` writes stay one per interrupt either way.
#[test]
fn the_isr_status_pattern_reads_the_status_once_per_flag() {
    const SET_FLAGS: i64 = 1;
    const SET_AND_ENABLED_FLAGS: i64 = 1;
    let w = Window::of(include_bytes!("firmware/p3-isr-status-endless.elf"));
    let n = w.entries(TIM2_IRQ);
    assert!((99..=101).contains(&n), "{n} TIM2 interrupts");
    let sr = w.accesses("tim2.SR r");
    assert!(
        8 * (n - 1) <= sr && sr <= 8 * (n + 1),
        "{sr} SR reads, {n} interrupts"
    );
    let (dier, cleared) = (w.accesses("tim2.DIER r"), w.accesses("tim2.SR w"));
    assert!(
        (SET_FLAGS * (n - 1)..=SET_FLAGS * (n + 1)).contains(&dier),
        "{dier} DIER reads, {n} interrupts"
    );
    assert!(
        (SET_AND_ENABLED_FLAGS * (n - 1)..=SET_AND_ENABLED_FLAGS * (n + 1)).contains(&cleared),
        "{cleared} SR writes, {n} interrupts"
    );
}

/// P4: per byte, one `GPIOA_BSRR` data write and the strobe as `GPIOA_BRR`, `GPIOA_BSRR`; no `GPIOA` reads.
#[test]
fn the_gpio_pattern_writes_three_times_per_byte_and_never_reads() {
    let w = Window::of(include_bytes!("firmware/p4-gpio-bitbang-endless.elf"));
    // A BSRR write sets the data or ends the strobe; a BRR write starts the strobe.
    let (set_reset, strobes) = (
        w.accesses("gpioa.GPIO_BSRR w"),
        w.accesses("gpioa.GPIO_BRR w"),
    );
    assert!(strobes > 0, "no strobe");
    assert!(
        2 * strobes - 2 <= set_reset && set_reset <= 2 * strobes + 2,
        "{set_reset} BSRR writes, {strobes} BRR writes"
    );
    assert_eq!(w.accesses_of("gpioa", 'r'), 0, "GPIOA reads");
    assert_eq!(
        w.accesses_of("gpioa", 'w'),
        set_reset + strobes,
        "other GPIOA writes"
    );
}
