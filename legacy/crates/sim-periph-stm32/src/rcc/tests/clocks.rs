//! The clock tree: the bus clocks after reset, the stub lines, the gated lines and their latencies
//! (RCC-050-bus-clock-gating..RCC-052-clock-disable-latency, RCC-111-extra-clock-gating), and the MSIS ranges
//! (RCC-063-msi-range).

use super::super::{
    Bus, BusGate, GATES, GATES_AT_POWER_ON, MSIS_RANGES, MSIS_RESET_RANGE, Model, Rcc, msis_range,
};
use super::{
    AHB1ENR, AHB2ENR1, AHB3ENR, APB1ENR1, APB2ENR, ClockLine, ICSCR1, clock, harness, hc, icscr1,
    ps, with_line, write,
};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::time::Timeline;
use sim_periph::{Freq, Level, SimDuration};

#[test]
fn the_power_on_rcc_runs_its_bus_clocks_at_4_mhz_and_its_stub_lines_off() {
    let rcc = Rcc::default();
    let running = [
        rcc.sysclk(),
        rcc.hclk(),
        rcc.pclk1(),
        rcc.pclk2(),
        rcc.pclk3(),
    ];
    let stubs = [rcc.hsi16(), rcc.pll1_p_ck(), rcc.pll1_q_ck(), rcc.mco()];
    let irq = rcc.irq();
    let h = Harness::of(rcc).expect("the harness builds");
    for line in &running {
        assert_eq!(h.output(line), clock(4_000_000));
    }
    for line in &stubs {
        assert_eq!(h.output(line), None);
    }
    assert_eq!(h.output(&irq), Level::Low);
    assert_eq!(h.inspect(|m: &Model| *m.gate_on), GATES_AT_POWER_ON);
}

#[test]
fn the_systick_reference_is_hclk_over_8() {
    let (h, line) = with_line(Rcc::systick_ref_ck);
    assert_eq!(h.history(&line), [(ps(0), clock(500_000))]);
}

/// The enable bit (register, bit) of each gate, in `BusGate::ALL` order.
const ENABLES: [(BusGate, u32, u32); GATES] = [
    (BusGate::Gpdma1, AHB1ENR, 0),
    (BusGate::Flash, AHB1ENR, 8),
    (BusGate::Gpioa, AHB2ENR1, 0),
    (BusGate::Tim2, APB1ENR1, 0),
    (BusGate::Tim3, APB1ENR1, 1),
    (BusGate::Tim4, APB1ENR1, 2),
    (BusGate::Usart1, APB2ENR, 14),
    (BusGate::Pwr, AHB3ENR, 2),
    (BusGate::Gpiob, AHB2ENR1, 1),
    (BusGate::Gpioc, AHB2ENR1, 2),
    (BusGate::Gpiod, AHB2ENR1, 3),
    (BusGate::Gpioe, AHB2ENR1, 4),
    (BusGate::Gpiof, AHB2ENR1, 5),
    (BusGate::Gpiog, AHB2ENR1, 6),
    (BusGate::Gpioh, AHB2ENR1, 7),
    (BusGate::Gpioi, AHB2ENR1, 8),
    (BusGate::Aes, AHB2ENR1, 16),
    (BusGate::Usart3, APB1ENR1, 18),
    (BusGate::Uart4, APB1ENR1, 19),
];

/// Which pending turn-on entries are set, in `BusGate::ALL` order.
fn pending_turn_ons(h: &Harness) -> Vec<bool> {
    h.inspect(|m: &Model| m.gate_on_at.iter().map(Option::is_some).collect())
}

#[test]
fn every_enable_bit_sets_the_turn_on_entry_of_its_gate() {
    for (index, (gate, register, bit)) in ENABLES.into_iter().enumerate() {
        assert_eq!(gate as usize, index, "ENABLES is in BusGate::ALL order");
        let mut h = harness();
        write(&mut h, register, 0);
        write(&mut h, register, 1 << bit);
        let want: Vec<bool> = BusGate::ALL.iter().map(|&g| g as usize == index).collect();
        assert_eq!(
            pending_turn_ons(&h),
            want,
            "register {register:#x} bit {bit}"
        );
    }
}

#[test]
fn every_gate_sits_on_the_bus_of_its_enable_register() {
    // The AHBxENR registers gate the AHB peripherals, APB1ENR1 the APB1 and APB2ENR the APB2 ones
    // (RCC-050-bus-clock-gating, RCC-111-extra-clock-gating).
    for (gate, register, _) in ENABLES {
        let want = match register {
            AHB1ENR | AHB2ENR1 | AHB3ENR => Bus::Ahb,
            APB1ENR1 => Bus::Apb1,
            APB2ENR => Bus::Apb2,
            other => panic!("{other:#x} is no enable register"),
        };
        assert_eq!(gate.bus(), want, "register {register:#x}");
    }
}

/// The gated lines other than FLASH's, each with its enable bit (RCC-050-bus-clock-gating,
/// RCC-053-usart1-kernel-gate, RCC-111-extra-clock-gating, RCC-114-usart3-uart4-kernel).
const GATED_LINES: [(u32, u32, ClockLine); 24] = [
    (AHB1ENR, 0, Rcc::gpdma1_hclk),
    (AHB2ENR1, 0, Rcc::gpioa_hclk),
    (APB1ENR1, 0, Rcc::tim2_pclk),
    (APB1ENR1, 0, Rcc::tim2_ker_ck),
    (APB1ENR1, 1, Rcc::tim3_pclk),
    (APB1ENR1, 1, Rcc::tim3_ker_ck),
    (APB1ENR1, 2, Rcc::tim4_pclk),
    (APB1ENR1, 2, Rcc::tim4_ker_ck),
    (APB2ENR, 14, Rcc::usart1_pclk),
    (APB2ENR, 14, Rcc::usart1_ker_ck),
    (AHB3ENR, 2, Rcc::pwr_hclk),
    (AHB2ENR1, 1, Rcc::gpiob_hclk),
    (AHB2ENR1, 2, Rcc::gpioc_hclk),
    (AHB2ENR1, 3, Rcc::gpiod_hclk),
    (AHB2ENR1, 4, Rcc::gpioe_hclk),
    (AHB2ENR1, 5, Rcc::gpiof_hclk),
    (AHB2ENR1, 6, Rcc::gpiog_hclk),
    (AHB2ENR1, 7, Rcc::gpioh_hclk),
    (AHB2ENR1, 8, Rcc::gpioi_hclk),
    (AHB2ENR1, 16, Rcc::aes_hclk),
    (APB1ENR1, 18, Rcc::usart3_pclk),
    (APB1ENR1, 18, Rcc::usart3_ker_ck),
    (APB1ENR1, 19, Rcc::uart4_pclk),
    (APB1ENR1, 19, Rcc::uart4_ker_ck),
];

#[test]
fn every_gated_line_turns_on_two_bus_cycles_and_off_one_hclk_cycle_after_its_enable_bit() {
    for (register, bit, line) in GATED_LINES {
        let (mut h, line) = with_line(line);
        h.advance_to(hc(10));
        write(&mut h, register, 1 << bit);
        h.advance_to(hc(20));
        write(&mut h, register, 0);
        h.advance_to(hc(30));
        assert_eq!(
            h.history(&line),
            [(hc(12), clock(4_000_000)), (hc(21), None)],
            "register {register:#x} bit {bit}"
        );
    }
}

#[test]
fn a_write_that_keeps_an_enable_bit_changes_nothing() {
    let (mut h, line) = with_line(Rcc::gpioa_hclk);
    write(&mut h, AHB2ENR1, 1);
    h.advance_to(hc(1));
    write(&mut h, AHB2ENR1, 1); // in the latency: the pending turn-on stays
    h.advance_to(hc(10));
    assert_eq!(h.history(&line), [(hc(2), clock(4_000_000))]);
}

#[test]
fn a_latency_across_an_hclk_change_counts_cycles_of_the_new_frequency() {
    let (mut h, line) = with_line(Rcc::gpioa_hclk);
    // MSIS range 0 (48 MHz) from 1 hclk cycle on (250 ns); GPIOAEN in the same cycle: on 2 cycles later.
    write(&mut h, ICSCR1, icscr1(0));
    write(&mut h, AHB2ENR1, 1);
    h.advance(SimDuration::from_ps(1_000_000));
    // Cycle 1 at 4 MHz (250 ns), cycle 2 one 48 MHz period later (20 833.3.. ps, rounded up), not 500 ns.
    assert_eq!(h.history(&line), [(ps(270_834), clock(48_000_000))]);
}

#[test]
fn an_hclk_change_while_a_gate_is_closed_hands_nothing_over_and_keeps_the_count() {
    // A closed gate holds its count and has no next edge, whatever `hclk` does (specs/architecture/timelines.md
    // "One source per clock").
    let (mut h, line) = with_line(Rcc::gpioa_hclk);
    let count = |h: &Harness| h.inspect(|m: &Model| m.gpioa_hclk().value_at(ps(1_000_000)));
    let held = count(&h);
    write(&mut h, ICSCR1, icscr1(0)); // 48 MHz from 250 ns
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(h.history(&line), []);
    assert_eq!(h.output(&line), None);
    assert_eq!((held, count(&h)), (0, 0), "no edge before or after");
}

#[test]
fn latencies_end_on_the_cycle_grid_of_a_fractional_clock() {
    let (mut h, line) = with_line(Rcc::gpioa_hclk);
    // MSIS range 6 (4/3 MHz, 750 ns per cycle) from 250 ns: cycles start at 250, 1000, 1750, 2500, 3250 ns.
    write(&mut h, ICSCR1, icscr1(6));
    h.advance(SimDuration::from_ps(1_100_000));
    write(&mut h, AHB2ENR1, 1); // in cycle 2: on at the start of cycle 4
    h.advance(SimDuration::from_ps(1_900_000));
    write(&mut h, AHB2ENR1, 0); // at 3000 ns, in cycle 4: off at the start of cycle 5
    h.advance(SimDuration::from_ps(1_000_000));
    let on = Freq::new(4_000_000, 3).ok();
    assert_eq!(
        h.history(&line),
        [(ps(2_500_000), on), (ps(3_250_000), None)]
    );
}

#[test]
fn a_turn_off_inside_the_turn_on_latency_supersedes_it() {
    let (mut h, line) = with_line(Rcc::tim2_pclk);
    write(&mut h, APB1ENR1, 1); // TIM2EN: on at 500 ns
    h.advance(SimDuration::from_ps(250_000));
    write(&mut h, APB1ENR1, 0); // off at 500 ns: no pulse
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(h.history(&line), []);
}

#[test]
fn the_msis_ranges_are_the_oscillators_divided_by_1_to_4() {
    const MSIRC_HZ: [u64; 4] = [48_000_000, 4_000_000, 3_072_000, 400_000];
    for (range, &(n, m)) in (0..).zip(&MSIS_RANGES) {
        let hz = Freq::new(u64::from(n) * 1_000_000_000_000, u64::from(m)).ok();
        let rm = Freq::new(MSIRC_HZ[range / 4], range as u64 % 4 + 1).ok();
        assert_eq!(hz, rm, "range {range}");
    }
    assert_eq!(msis_range(MSIS_RESET_RANGE), 4, "4 MHz");
    assert_eq!(msis_range(0x10 | 2), 2, "only the field's 4 bits count");
}

#[test]
fn a_range_change_reaches_the_system_clock_at_the_frequency_of_the_new_range() {
    let (mut h, line) = with_line(Rcc::sysclk);
    write(&mut h, ICSCR1, icscr1(14));
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(
        h.history(&line),
        [
            (ps(0), clock(4_000_000)),
            (hc(1), Freq::new(400_000, 3).ok())
        ]
    );
}

#[test]
fn a_second_range_change_inside_the_cycle_supersedes_the_first() {
    let (mut h, line) = with_line(Rcc::sysclk);
    write(&mut h, ICSCR1, icscr1(0));
    h.advance(SimDuration::from_ps(100_000));
    write(&mut h, ICSCR1, icscr1(2)); // before range 0 took effect, in the same hclk cycle
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(
        h.history(&line),
        [(ps(0), clock(4_000_000)), (ps(250_000), clock(16_000_000))],
        "range 2 only, at the end of the hclk cycle of both writes"
    );
}

#[test]
fn a_revert_inside_the_cycle_leaves_the_msis_clock_unchanged() {
    let (mut h, line) = with_line(Rcc::sysclk);
    write(&mut h, ICSCR1, icscr1(2));
    h.advance(SimDuration::from_ps(100_000));
    write(&mut h, ICSCR1, icscr1(4)); // back to the running 4 MHz before range 2 took effect
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(
        h.history(&line),
        [(ps(0), clock(4_000_000))],
        "no pending change survives a revert; no edge on sysclk"
    );
}

#[test]
fn msirgsel_is_set_only_and_a_byte_write_off_the_range_lane_keeps_the_range() {
    let (mut h, line) = with_line(Rcc::sysclk);
    write(&mut h, ICSCR1, icscr1(2));
    h.advance_to(hc(2));
    write(&mut h, ICSCR1, 2 << 28); // MSIRGSEL 0 keeps it
    assert_eq!(
        h.access(Request::read(ICSCR1)),
        sim_periph::model::Reply::ok(0x2080_0000)
    );
    let byte = Request::write(ICSCR1 + 2, 0x80).with_size(sim_periph::Size::Byte, 0x00FF_0000);
    let reply = h.access(byte);
    assert_eq!(reply, sim_periph::model::Reply::ok(0));
    h.advance_to(hc(10));
    assert_eq!(
        h.history(&line),
        [(ps(0), clock(4_000_000)), (hc(1), clock(16_000_000))],
        "neither write changes the selected range"
    );
}

#[test]
fn the_msik_range_is_storage_only() {
    let (mut h, line) = with_line(Rcc::sysclk);
    // MSIRGSEL = 1, MSISRANGE = 4 (unchanged), MSIKRANGE = 0 (48 MHz)
    write(&mut h, ICSCR1, 0x4080_0000);
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(
        h.history(&line),
        [(ps(0), clock(4_000_000))],
        "MSIKRANGE feeds no line until a consumer exists (RCC-063-msi-range)"
    );
    assert_eq!(
        h.access(Request::read(ICSCR1)),
        sim_periph::model::Reply::ok(0x4080_0000)
    );
}
