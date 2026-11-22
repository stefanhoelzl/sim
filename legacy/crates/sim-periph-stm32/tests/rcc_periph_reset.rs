//! L3 requirement tests of the RCC peripheral reset outputs (crates/sim-periph-stm32/spec/rcc/spec.md RCC-077-rstr-assert, RCC-087-rstr-release, RCC-088-system-reset-or; item
//! A-rcc-periph-reset, human 2026-10-31 "(a)"): register stimulus on a `Harness`, no firmware, exact timing.
//! A test binary of its own (the existing `tests/rcc/` binary is protected). Time in `hc` (one `hclk` cycle at reset,
//! 4 MHz, 250 ns). Expected instants come from the spec (timing convention item 1b, as RCC-052-clock-disable-latency) and the RM register
//! pages, never from running the model. RCC-089-reset-wiring (board wiring) is tested in crates/sim-board-stm32u585/tests/rcc_089_periph_reset_wiring.rs.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{InputHandle, Instant, OutputHandle, Reset};
use sim_periph_stm32::rcc::Rcc;

/// One cycle of `hclk` at reset, in picoseconds.
const HC_PS: u64 = 250_000;

const AHB1RSTR: u32 = 0x060;
const AHB2RSTR1: u32 = 0x064;
const APB1RSTR1: u32 = 0x074;
const APB2RSTR: u32 = 0x07C;

/// The port handles of the RCC the tests drive and read, taken from the description before the build.
struct Ports {
    reset: InputHandle<Rcc, Reset>,
    gpioa_rst: OutputHandle<Rcc, Reset>,
    gpdma1_rst: OutputHandle<Rcc, Reset>,
    tim2_rst: OutputHandle<Rcc, Reset>,
    tim3_rst: OutputHandle<Rcc, Reset>,
    tim4_rst: OutputHandle<Rcc, Reset>,
    usart1_rst: OutputHandle<Rcc, Reset>,
}

/// A fresh RCC in a harness, with its handles.
struct Rig {
    harness: Harness,
    ports: Ports,
}

type Line = fn(&Ports) -> &OutputHandle<Rcc, Reset>;

/// `(name, register offset, bit, output)` of RCC-077-rstr-assert [RM0456 r7 §11.8.21 p.541, §11.8.22 p.545, §11.8.25 p.548,
/// §11.8.27 p.551].
const ROWS: [(&str, u32, u32, Line); 6] = [
    ("gpioa_rst", AHB2RSTR1, 0, |p| &p.gpioa_rst),
    ("gpdma1_rst", AHB1RSTR, 0, |p| &p.gpdma1_rst),
    ("tim2_rst", APB1RSTR1, 0, |p| &p.tim2_rst),
    ("tim3_rst", APB1RSTR1, 1, |p| &p.tim3_rst),
    ("tim4_rst", APB1RSTR1, 2, |p| &p.tim4_rst),
    ("usart1_rst", APB2RSTR, 14, |p| &p.usart1_rst),
];

const fn hc(n: u64) -> Instant {
    Instant::from_ps(n * HC_PS)
}

/// 1 ps after `t`.
const fn after(t: Instant) -> Instant {
    Instant::from_ps(t.as_ps() + 1)
}

fn fresh() -> Rig {
    let rcc = Rcc::default();
    let ports = Ports {
        reset: rcc.reset(),
        gpioa_rst: rcc.gpioa_rst(),
        gpdma1_rst: rcc.gpdma1_rst(),
        tim2_rst: rcc.tim2_rst(),
        tim3_rst: rcc.tim3_rst(),
        tim4_rst: rcc.tim4_rst(),
        usart1_rst: rcc.usart1_rst(),
    };
    let Ok(harness) = Harness::of(rcc) else {
        panic!("the harness builds")
    };
    Rig { harness, ports }
}

fn adv_to(h: &mut Rig, t: Instant) {
    h.harness.advance_to(t);
}

#[track_caller]
fn w(h: &mut Rig, id: &str, offset: u32, value: u32) {
    h.harness
        .access(Request::write(offset, value))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
}

#[track_caller]
fn r(h: &mut Rig, id: &str, offset: u32) -> u32 {
    h.harness
        .access(Request::read(offset))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: read {offset:#x} failed: {e:?}"))
}

/// The value of `line` at `t`: the last change at or before `t` (released before the first change).
fn at(h: &Rig, line: Line, t: Instant) -> Reset {
    h.harness
        .history(line(&h.ports))
        .iter()
        .rev()
        .find(|(time, _)| *time <= t)
        .map_or(Reset::Released, |(_, v)| *v)
}

#[track_caller]
fn expect(h: &Rig, id: &str, (name, line): (&str, Line), t: Instant, want: Reset) {
    let got = at(h, line, t);
    assert_eq!(
        got,
        want,
        "{id}: {name} at {} ps: expected {want:?}, got {got:?}",
        t.as_ps()
    );
}

/// All six outputs at `t` must equal `want[i]`.
#[track_caller]
fn expect_all(h: &Rig, id: &str, t: Instant, want: [Reset; 6]) {
    for (i, (name, _, _, line)) in ROWS.iter().enumerate() {
        expect(h, id, (name, *line), t, want[i]);
    }
}

#[test]
fn rcc_077_assert_one_cycle_after_set() {
    let id = "RCC-077-rstr-assert";
    for (i, (name, reg, bit, line)) in ROWS.iter().enumerate() {
        let mut h = fresh();
        adv_to(&mut h, hc(4));
        w(&mut h, id, *reg, 1 << bit);
        // Still released in the write instant and until the next cycle starts.
        expect(&h, id, (name, *line), hc(4), Reset::Released);
        adv_to(&mut h, hc(5));
        expect(
            &h,
            id,
            (name, *line),
            Instant::from_ps(hc(5).as_ps() - 1),
            Reset::Released,
        );
        expect(&h, id, (name, *line), hc(5), Reset::Asserted);
        // Held while the bit is 1 (no automatic clear), and the bit reads back 1.
        adv_to(&mut h, hc(404));
        expect(&h, id, (name, *line), hc(404), Reset::Asserted);
        assert_eq!(
            r(&mut h, id, *reg) & (1 << bit),
            1 << bit,
            "{id}: {name}: RSTR bit must read 1"
        );
        // Only this output changed.
        for (j, (other, _, _, oline)) in ROWS.iter().enumerate() {
            if j != i {
                expect(&h, id, (other, *oline), hc(404), Reset::Released);
            }
        }
    }
}

/// The first test runs with every enable bit 0 (reset state); here every enable bit is 1 first (human 2026-10-31).
#[test]
fn rcc_077_acts_with_the_peripheral_clock_enabled() {
    let id = "RCC-077-rstr-assert";
    for (name, reg, bit, line) in ROWS {
        let mut h = fresh();
        w(&mut h, id, 0x088, 1); // AHB1ENR.GPDMA1EN
        w(&mut h, id, 0x08C, 1); // AHB2ENR1.GPIOAEN
        w(&mut h, id, 0x09C, 0b111); // APB1ENR1.TIM2EN..TIM4EN
        w(&mut h, id, 0x0A4, 1 << 14); // APB2ENR.USART1EN
        adv_to(&mut h, hc(10));
        w(&mut h, id, reg, 1 << bit);
        adv_to(&mut h, hc(11));
        expect(
            &h,
            id,
            (name, line),
            Instant::from_ps(hc(11).as_ps() - 1),
            Reset::Released,
        );
        expect(&h, id, (name, line), hc(11), Reset::Asserted);
        w(&mut h, id, reg, 0);
        adv_to(&mut h, hc(12));
        expect(&h, id, (name, line), hc(12), Reset::Released);
    }
}

#[test]
fn rcc_077_write_inside_a_cycle_asserts_at_the_next_cycle() {
    let id = "RCC-077-rstr-assert";
    let mut h = fresh();
    // 100 ns into the cycle that starts at 4 hc.
    adv_to(&mut h, Instant::from_ps(hc(4).as_ps() + 100_000));
    w(&mut h, id, APB2RSTR, 1 << 14);
    adv_to(&mut h, hc(6));
    expect(
        &h,
        id,
        ("usart1_rst", |p| &p.usart1_rst),
        Instant::from_ps(hc(5).as_ps() - 1),
        Reset::Released,
    );
    expect(
        &h,
        id,
        ("usart1_rst", |p| &p.usart1_rst),
        hc(5),
        Reset::Asserted,
    );
}

#[test]
fn rcc_077_other_rstr_bits_have_no_output() {
    let id = "RCC-077-rstr-assert";
    let mut h = fresh();
    // Every RSTR bit except the six of the table: no output reacts. Then one real bit proves the outputs are live.
    let own: [(u32, u32); 4] = [
        (AHB1RSTR, 1),
        (AHB2RSTR1, 1),
        (APB1RSTR1, 0b111),
        (APB2RSTR, 1 << 14),
    ];
    for (reg, mask) in own {
        w(&mut h, id, reg, !mask);
    }
    for reg in [0x068, 0x06C, 0x078, 0x080] {
        w(&mut h, id, reg, 0xFFFF_FFFF);
    }
    adv_to(&mut h, hc(10));
    expect_all(&h, id, hc(10), [Reset::Released; 6]);
    w(&mut h, id, AHB2RSTR1, !1);
    w(&mut h, id, AHB2RSTR1, 1);
    adv_to(&mut h, hc(12));
    expect(
        &h,
        id,
        ("gpioa_rst", |p| &p.gpioa_rst),
        hc(12),
        Reset::Asserted,
    );
}

#[test]
fn rcc_087_release_one_cycle_after_clear() {
    let id = "RCC-087-rstr-release";
    for (name, reg, bit, line) in ROWS {
        let mut h = fresh();
        adv_to(&mut h, hc(4));
        w(&mut h, id, reg, 1 << bit);
        adv_to(&mut h, hc(20));
        expect(&h, id, (name, line), hc(20), Reset::Asserted); // precondition (RCC-077-rstr-assert)
        w(&mut h, id, reg, 0);
        adv_to(&mut h, hc(21));
        expect(
            &h,
            id,
            (name, line),
            Instant::from_ps(hc(21).as_ps() - 1),
            Reset::Asserted,
        );
        expect(&h, id, (name, line), hc(21), Reset::Released);
        adv_to(&mut h, hc(30));
        expect(&h, id, (name, line), hc(30), Reset::Released);
        assert_eq!(
            r(&mut h, id, reg) & (1 << bit),
            0,
            "{id}: {name}: RSTR bit must read 0"
        );
    }
}

#[test]
fn rcc_087_clear_releases_only_its_own_output() {
    let id = "RCC-087-rstr-release";
    let mut h = fresh();
    adv_to(&mut h, hc(4));
    w(&mut h, id, APB1RSTR1, 0b011); // TIM2 and TIM3
    adv_to(&mut h, hc(10));
    expect(
        &h,
        id,
        ("tim3_rst", |p| &p.tim3_rst),
        hc(10),
        Reset::Asserted,
    ); // precondition
    w(&mut h, id, APB1RSTR1, 0b010); // clear TIM2 only
    adv_to(&mut h, hc(12));
    expect(
        &h,
        id,
        ("tim2_rst", |p| &p.tim2_rst),
        hc(11),
        Reset::Released,
    );
    expect(
        &h,
        id,
        ("tim3_rst", |p| &p.tim3_rst),
        hc(12),
        Reset::Asserted,
    );
    expect(
        &h,
        id,
        ("tim4_rst", |p| &p.tim4_rst),
        hc(12),
        Reset::Released,
    );
}

#[test]
fn rcc_088_system_reset_asserts_every_output_in_the_same_instant() {
    let id = "RCC-088-system-reset-or";
    let mut h = fresh();
    adv_to(&mut h, hc(10));
    expect_all(&h, id, hc(10), [Reset::Released; 6]);
    let reset = h.ports.reset.clone();
    h.harness.drive(&reset, Reset::Asserted);
    // The reset input reacts 1 ps after its drive (root-sampled, k = 1).
    adv_to(&mut h, after(hc(10)));
    expect_all(&h, id, after(hc(10)), [Reset::Asserted; 6]);
    adv_to(&mut h, hc(13));
    expect_all(&h, id, hc(13), [Reset::Asserted; 6]);
    h.harness.drive(&reset, Reset::Released);
    adv_to(&mut h, after(hc(13)));
    expect_all(&h, id, after(hc(13)), [Reset::Released; 6]);
    adv_to(&mut h, hc(20));
    expect_all(&h, id, hc(20), [Reset::Released; 6]);
}

#[test]
fn rcc_088_rstr_bits_do_not_survive_the_system_reset() {
    let id = "RCC-088-system-reset-or";
    let mut h = fresh();
    adv_to(&mut h, hc(4));
    w(&mut h, id, APB1RSTR1, 0b100); // TIM4
    adv_to(&mut h, hc(8));
    expect(
        &h,
        id,
        ("tim4_rst", |p| &p.tim4_rst),
        hc(8),
        Reset::Asserted,
    ); // precondition
    let reset = h.ports.reset.clone();
    h.harness.drive(&reset, Reset::Asserted);
    adv_to(&mut h, hc(9));
    h.harness.drive(&reset, Reset::Released);
    // The bit is 0 after the reset (RCC-010-system-reset), so the output releases with the input, which reacts 1 ps
    // after its drive (root-sampled, k = 1).
    adv_to(&mut h, after(hc(9)));
    expect(
        &h,
        id,
        ("tim4_rst", |p| &p.tim4_rst),
        after(hc(9)),
        Reset::Released,
    );
    adv_to(&mut h, hc(12));
    expect(
        &h,
        id,
        ("tim4_rst", |p| &p.tim4_rst),
        hc(12),
        Reset::Released,
    );
    assert_eq!(
        r(&mut h, id, APB1RSTR1),
        0,
        "{id}: APB1RSTR1 must read 0 after the system reset"
    );
}
