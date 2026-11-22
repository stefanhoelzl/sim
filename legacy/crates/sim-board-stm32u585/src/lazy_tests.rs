//! Lazy == eager for the RCC clocks (human 2026-10-29 l1b-lazy-equals-eager E1): every clock output of the RCC is
//! committed at the commit of the instant that changed it, whatever consumes it, so a bench whose RCC clock
//! outputs are all consumed (an extra part takes every one) runs exactly as the bench where most of them are not:
//! the same register accesses at the same instants with the same values, the same trigger firings, timer entries,
//! cycle counts and model states. Only the hand-overs to the extra part differ: its inputs are polled, so they cause
//! no reaction and no timer entry of it (ports.md "Polled inputs").

use super::*;
use sim_cortex_m::CortexM;
use sim_loader::Image;
use sim_machine::{EngineConfig, Interest, Machine, Recorder, Tap};
use sim_periph::SimDuration;
use sim_profile::{Counter, RunCounts};
use sim_semihost::MemConsole;
use sink::Sink;
use tim_sink::TimSink;

const S4: &[u8] = include_bytes!("../tests/firmware/s4.elf");
const PLL_SWITCH: &[u8] = include_bytes!("../tests/firmware/pll-switch.elf");
const S3_MULTITIMER: &[u8] = include_bytes!("../tests/firmware/s3-multitimer.elf");
const S3_TIMDMA: &[u8] = include_bytes!("../tests/firmware/s3-timdma.elf");

/// The peripheral address range (APB and AHB peripherals, secure aliases included).
const PERIPHERALS: Range<u32> = 0x4000_0000..0x6000_0000;

/// Takes the RCC clock outputs the bench leaves unconsumed and does nothing with them: it only makes them
/// consumed (its inputs don't react).
#[sim_regs_macro::model]
mod sink {
    use sim_periph::{Anchored, Clock, Polled};

    /// The sink's description.
    pub struct Sink {}

    struct Model {
        pub sysclk: Polled<Clock>,
        pub pclk1: Polled<Clock>,
        pub pclk2: Polled<Clock>,
        pub pclk3: Polled<Clock>,
        pub hsi16: Polled<Clock>,
        pub pll1_r_ck: Polled<Clock>,
        pub pll1_p_ck: Polled<Clock>,
        pub pll1_q_ck: Polled<Clock>,
        pub mco: Polled<Clock>,
        pub gpiob_hclk: Polled<Clock>,
        pub gpioc_hclk: Polled<Clock>,
        pub gpiod_hclk: Polled<Clock>,
        pub gpioe_hclk: Polled<Clock>,
        pub gpiof_hclk: Polled<Clock>,
        pub gpiog_hclk: Polled<Clock>,
        pub gpioh_hclk: Polled<Clock>,
        pub gpioi_hclk: Polled<Clock>,
        pub aes_hclk: Polled<Clock>,
        pub usart3_pclk: Polled<Clock>,
        pub usart3_ker_ck: Polled<Clock>,
        pub uart4_pclk: Polled<Clock>,
        pub uart4_ker_ck: Polled<Clock>,
    }

    impl Model {
        /// The `sysclk` it took.
        pub(crate) fn sysclk(&self) -> Anchored<Clock> {
            *self.sysclk
        }

        /// The `pclk2` it took.
        pub(crate) fn pclk2(&self) -> Anchored<Clock> {
            *self.pclk2
        }
    }
}

/// The bench with every RCC clock output consumed (the bench consumes the others) by a [`Sink`] (last slot: the
/// bench's slots keep their order).
#[derive(Composite)]
struct Consumed {
    bench: Bench,
    sink: Sink,
}

impl Consumed {
    fn new() -> Self {
        let bench = Bench::new();
        let sink = Sink::default();
        let rcc = &bench.rcc;
        rcc.sysclk().to(sink.sysclk());
        rcc.pclk1().to(sink.pclk1());
        rcc.pclk2().to(sink.pclk2());
        rcc.pclk3().to(sink.pclk3());
        rcc.hsi16().to(sink.hsi16());
        rcc.pll1_r_ck().to(sink.pll1_r_ck());
        rcc.pll1_p_ck().to(sink.pll1_p_ck());
        rcc.pll1_q_ck().to(sink.pll1_q_ck());
        rcc.mco().to(sink.mco());
        rcc.gpiob_hclk().to(sink.gpiob_hclk());
        rcc.gpioc_hclk().to(sink.gpioc_hclk());
        rcc.gpiod_hclk().to(sink.gpiod_hclk());
        rcc.gpioe_hclk().to(sink.gpioe_hclk());
        rcc.gpiof_hclk().to(sink.gpiof_hclk());
        rcc.gpiog_hclk().to(sink.gpiog_hclk());
        rcc.gpioh_hclk().to(sink.gpioh_hclk());
        rcc.gpioi_hclk().to(sink.gpioi_hclk());
        rcc.aes_hclk().to(sink.aes_hclk());
        rcc.usart3_pclk().to(sink.usart3_pclk());
        rcc.usart3_ker_ck().to(sink.usart3_ker_ck());
        rcc.uart4_pclk().to(sink.uart4_pclk());
        rcc.uart4_ker_ck().to(sink.uart4_ker_ck());
        Self { bench, sink }
    }
}

impl Default for Consumed {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembly for Consumed {
    const PROGRAM: &'static str = Bench::PROGRAM;
    const ABOUT: &'static str = Bench::ABOUT;

    fn describe(clocks: Option<(Freq, Freq)>) -> Option<Self> {
        clocks.is_none().then(Self::new)
    }
}

/// A board of `assembly` with firmware `elf` loaded, a counting recorder and a tap on every peripheral access.
fn board(assembly: impl Assembly, elf: &[u8]) -> Board<MemConsole> {
    let jit = EngineConfig::default();
    let mut board = Board::with_recorder(assembly, MemConsole::new(), jit, Recorder::counting());
    board.machine().add_tap(Tap {
        range: PERIPHERALS,
        interest: Interest::Accesses,
        master: None,
    });
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    board
}

/// The state of `board` whose models are named with `prefix`: time, cycles, register accesses since the last call
/// (instant, address, data, response), the core and every bench model; the timer entries are compared apart
/// ([`Extra`]).
fn state(board: &mut Board<MemConsole>, prefix: &str) -> String {
    let m = board.machine();
    let accesses: Vec<String> = m
        .take_tap_hits()
        .iter()
        .map(|h| format!("{:?} {:?}", h.request, h.response))
        .collect();
    let models = models(m, prefix);
    let c = m.profiler().counts();
    format!(
        "now {:?} cycles {:?} mmio {} core {} models {models:?} accesses {accesses:?}",
        m.now(),
        m.cpu_cycles(),
        c[Counter::Mmio],
        serde_json::to_string(m.core::<CortexM>().unwrap()).unwrap(),
    )
}

/// The snapshot state of every model of `m` whose part path starts with `prefix`, by its path without the prefix
/// (read from the machine's snapshot): the two boards have different slots, so their snapshots compare only part by
/// part, the extra part left out.
fn models(m: &Machine, prefix: &str) -> Vec<(String, serde_json::Value)> {
    let snapshot = serde_json::to_value(m.snapshot().unwrap()).unwrap();
    // The fingerprint starts with the core's slot, the slots' states with slot 1.
    let names = snapshot["fingerprint"].as_array().unwrap().iter().skip(1);
    let slots = snapshot["slots"].as_array().unwrap();
    names
        .zip(slots)
        .filter_map(|(name, state)| {
            let path = name.as_str().unwrap().strip_prefix(prefix)?;
            Some((path.to_owned(), state.clone()))
        })
        .collect()
}

#[test]
fn consuming_every_rcc_clock_changes_no_instant_of_s4() {
    let mut lazy = board(Bench::new(), S4);
    let mut eager = board(Consumed::new(), S4);
    let sink = eager.machine().find::<Sink>("sink").unwrap();
    let mut both = [&mut lazy, &mut eager];
    // Fine slices through the startup (the clock tree changes, USART1 turns on), then coarse ones to the end.
    assert!(
        compare(&mut both, 100, SimDuration::from_ps(500_000)),
        "s4 still runs at 50 us"
    );
    let m = both[0].machine();
    // The RCC's gated `usart1_pclk`, the line its gate in front of USART1 follows (USART1EN), read as an RCC output.
    let usart1_pclk = m.model(m.find::<Rcc>("rcc").unwrap()).usart1_pclk();
    let state = serde_json::to_value(usart1_pclk).unwrap();
    let anchor = &state["anchor"];
    assert_eq!(
        (&anchor["at"], &anchor["count"]),
        (&serde_json::json!(26_950_000), &serde_json::json!(0)),
        "the RCC's gated `usart1_pclk` turns on at 26,950,000 ps, on the grid of pclk2's last change: {state}"
    );
    let pclk2 = both[1].machine().model(sink).pclk2();
    let count = sim_periph::time::Timeline::value_at(&pclk2, sim_periph::Instant::ZERO);
    let pclk2_anchor = pclk2.edge_instant(count).ok().map(|at| (at.as_ps(), count));
    assert_eq!(
        pclk2_anchor,
        Some((26_750_000, 107)),
        "pclk2 committed at the switch to PLL1"
    );
    assert!(
        !compare(&mut both, 400, SimDuration::from_ps(25_000_000)),
        "s4 exits within 10 ms"
    );
}

/// A switch of SW to PLL1 (MSIS 4 MHz -> 80 MHz) runs the same on the bench and on the bench whose RCC clock
/// outputs are all consumed: the PLL start, SWS = 11 and the first microseconds at the PLL frequency.
#[test]
fn consuming_every_rcc_clock_changes_no_instant_of_a_pll1_switch() {
    let mut lazy = board(Bench::new(), PLL_SWITCH);
    let mut eager = board(Consumed::new(), PLL_SWITCH);
    let sink = eager.machine().find::<Sink>("sink").unwrap();
    let mut both = [&mut lazy, &mut eager];
    let freq = |b: &mut Board<MemConsole>| b.machine().model(sink).sysclk().freq();
    assert_eq!(
        freq(both[1]),
        Some(Freq::hz(4_000_000).unwrap()),
        "MSIS at reset"
    );
    // 1 us slices through the PLL start, the switch and a few us at the PLL frequency.
    assert!(
        compare(&mut both, 200, SimDuration::from_ps(1_000_000)),
        "the firmware runs for ever"
    );
    assert_eq!(
        freq(both[1]),
        Some(Freq::hz(80_000_000).unwrap()),
        "sysclk is PLL1 R"
    );
    let sws_seen = Image::from_elf(PLL_SWITCH)
        .unwrap()
        .symbols()
        .iter()
        .find(|s| s.name == "sws_seen")
        .unwrap()
        .addr;
    for b in both {
        let mut word = [0u8; 4];
        assert!(b.machine().read_memory(sws_seen.get(), &mut word));
        assert_eq!(u32::from_le_bytes(word), 0b11, "the firmware saw SWS = 11");
    }
}

/// Takes the interrupt and the update DMA request of every timer in addition to their consumers on the bench, and
/// does nothing with them (its inputs don't react).
#[sim_regs_macro::model]
mod tim_sink {
    use sim_iface::DmaRequest;
    use sim_periph::model::PortNumber;
    use sim_periph::{Each, Level, Polled};

    /// One line per timer: TIM2, TIM3, TIM4.
    pub(super) type Timer = PortNumber<0, 2>;

    /// The sink's description.
    pub struct TimSink {}

    struct Model {
        pub irq: Each<Timer, Polled<Level>>,
        pub upd_dma: Each<Timer, Polled<DmaRequest>>,
    }
}

/// The bench whose timers' `irq` and `upd_dma` outputs have one more consumer, a [`TimSink`]: the update interrupt
/// fans out, and the update DMA request's second half (`halves`) feeds the sink beside GPDMA1's handshake.
#[derive(Composite)]
struct TimConsumed {
    bench: Bench,
    sink: TimSink,
}

impl TimConsumed {
    fn new() -> Self {
        let bench = Bench::new();
        let sink = TimSink::default();
        for (i, tim) in [&bench.tim2, &bench.tim3, &bench.tim4]
            .into_iter()
            .enumerate()
        {
            tim.event(Event::Update).to(sink.irq(i));
            tim.upd_dma().halves().1.to(sink.upd_dma(i));
        }
        Self { bench, sink }
    }
}

impl Default for TimConsumed {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembly for TimConsumed {
    const PROGRAM: &'static str = Bench::PROGRAM;
    const ABOUT: &'static str = Bench::ABOUT;

    fn describe(clocks: Option<(Freq, Freq)>) -> Option<Self> {
        clocks.is_none().then(Self::new)
    }
}

/// Runs `elf` on the bench and on the bench whose timer outputs have a second consumer, for `slices` slices of
/// `ps` picoseconds: the same register accesses at the same instants with the same values and states.
fn timers_consumed_twice_run_alike(elf: &[u8], slices: u32, ps: u64) {
    let mut lazy = board(Bench::new(), elf);
    let mut eager = board(TimConsumed::new(), elf);
    let mut both = [&mut lazy, &mut eager];
    assert!(
        compare(&mut both, slices, SimDuration::from_ps(ps)),
        "the firmware still runs"
    );
}

/// The timer interrupts of the multi-timer benchmark (three timers, update interrupts, a UIF poll) run alike.
#[test]
fn consuming_the_timer_outputs_twice_changes_no_instant_of_s3_multitimer() {
    timers_consumed_twice_run_alike(S3_MULTITIMER, 60, 200_000);
}

/// The update DMA requests and their acknowledges of the timer-paced DMA benchmark run alike.
#[test]
fn consuming_the_timer_outputs_twice_changes_no_instant_of_s3_timdma() {
    timers_consumed_twice_run_alike(S3_TIMDMA, 60, 200_000);
}

/// The startup benchmark (timers untouched: no event, same instants) runs alike.
#[test]
fn consuming_the_timer_outputs_twice_changes_no_instant_of_s4() {
    timers_consumed_twice_run_alike(S4, 40, 500_000);
}

/// The timer entries `board` fired since `from`.
fn fired(board: &mut Board<MemConsole>, from: &RunCounts) -> u64 {
    board.machine().profiler().counts()[Counter::Timers] - from[Counter::Timers]
}

/// Runs both boards for up to `slices` slices of `length` each, comparing their states and the timer entries they
/// fired at every slice end; whether they still run. The extra part of the eager board adds no timer entry: its
/// inputs are polled, so a change handed to it causes no reaction (ports.md "Polled inputs").
fn compare(both: &mut [&mut Board<MemConsole>; 2], slices: u32, length: SimDuration) -> bool {
    let from = both.each_mut().map(|b| b.machine().profiler().counts());
    let ps = length.as_ps();
    for slice in 0..slices {
        let exits = both
            .each_mut()
            .map(|b| b.machine().run_for(length).unwrap());
        assert_eq!(exits[0], exits[1], "slice {slice} of {ps} ps");
        let [lazy, eager] = both;
        let (tl, te) = (fired(lazy, &from[0]), fired(eager, &from[1]));
        assert_eq!(te, tl, "timer entries, slice {slice} of {ps} ps");
        let (l, e) = (state(lazy, ""), state(eager, "bench."));
        assert_eq!(l, e, "slice {slice} of {ps} ps");
        if exits[0] != sim_machine::Exit::TimeReached {
            return false;
        }
    }
    true
}
