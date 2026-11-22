//! The core's `#[continuous]` anchors (`DWT_CYCCNT`, `SYST_CVR`) and its `SysTick` trigger on a processor clock that
//! the machine delivers into the core's `Polled<Clock>` input: they continue at the delivery instant, so they count
//! at the new rate from it, also when the clock stops and no `on_event` follows (timelines.md "One source per
//! clock").

use sim_periph::Freq;
use sim_types::Instant;

use super::exceptions::ExcNum;
use super::tests::{Bench, PROCESSOR, System, setup};

const DEMCR: u32 = 0xE000_EDFC;
const DWT_CTRL: u32 = 0xE000_1000;
const DWT_CYCCNT: u32 = 0xE000_1004;
const SYST_CSR: u32 = 0xE000_E010;
const SYST_RVR: u32 = 0xE000_E014;
const SYST_CVR: u32 = 0xE000_E018;

fn us(n: u64) -> Instant {
    Instant::from_ps(n * 1_000_000)
}

fn mhz(n: u32) -> Option<Freq> {
    Freq::hz(u64::from(n) * 1_000_000).ok()
}

/// A core after reset at 1 MHz from 0 with the cycle counter on and `SysTick` counting the processor clock from
/// `SYST_RVR` = 999 with its interrupt (the step into 0 at 1000 us).
fn counting() -> System {
    let mut sys = setup();
    sys.clock(PROCESSOR, mhz(1));
    sys.store(DEMCR, 1 << 24);
    sys.store(DWT_CTRL, 1);
    sys.store(SYST_RVR, 999);
    sys.store(SYST_CVR, 0);
    sys.store(SYST_CSR, 0b111);
    assert_eq!(sys.next_event(), Some(us(1)), "the step out of 0");
    sys.advance_to(us(1));
    assert_eq!(sys.next_event(), Some(us(1000)), "the step into 0 at 1 MHz");
    sys
}

fn systick_pending(sys: &System) -> bool {
    sys.core().exc.is_pending(ExcNum::SYSTICK)
}

/// A new rate delivered at 100 us: the cycle counter and `SysTick` count 2 MHz from 100 us on, with no access of the
/// core between, and the step into 0 moves to 100 us + 900 cycles of 0.5 us.
#[test]
fn a_new_processor_clock_rate_counts_from_its_delivery() {
    let mut sys = counting();
    sys.advance_to(us(100));
    sys.clock(PROCESSOR, mhz(2));
    assert_eq!(sys.next_event(), Some(us(550)), "the step into 0 at 2 MHz");
    sys.advance_to(us(200));
    assert_eq!(
        sys.load(DWT_CYCCNT),
        100 + 200,
        "100 cycles at 1 MHz, 200 at 2 MHz"
    );
    assert_eq!(sys.load(SYST_CVR), 900 - 200);
    sys.advance_to(Instant::from_ps(550_000_000 - 1));
    assert!(!systick_pending(&sys), "not yet");
    sys.advance_to(us(550));
    assert!(
        systick_pending(&sys),
        "pended at the step into 0 at the new rate"
    );
}

/// A clock stopped at 300 us holds the cycle counter and `SysTick` from 300 us on, with no access of the core and
/// no `on_event` between, and leaves `SysTick` no step into 0.
#[test]
fn a_stopped_processor_clock_holds_the_counters_from_its_delivery() {
    let mut sys = counting();
    sys.advance_to(us(300));
    sys.clock(PROCESSOR, None);
    assert_eq!(sys.next_event(), None, "no step into 0");
    sys.advance_to(us(400));
    assert_eq!(sys.load(DWT_CYCCNT), 300, "held since 300 us");
    assert_eq!(sys.load(SYST_CVR), 1000 - 300);
    assert!(!systick_pending(&sys));
}
