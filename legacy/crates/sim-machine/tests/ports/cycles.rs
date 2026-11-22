//! Cycles of derivations through polled inputs (ports.md "Cycles").
//!
//! A cycle that the static wiring and the reset values close is a `BuildError::DerivationCycle`, also when the
//! reset-time delivery closes it; one that a later change of a mux's selection closes is a framework warning, and the
//! receiver on the cycle keeps the value it had before; a chain, or a pair whose selection leaves the loop open,
//! builds and runs.
//!
//! A guest's register write changes the selection of a [`Switch`]; the [`Mux`] changes its own on a trigger of its
//! timeline. Both are handlers after which the outputs evaluate, so the guest-closed cycle's rules hold for both.
//!
//! A [`Gate`]'s clock reaches a [`Meter`]'s polled clock input, and the meter's output the gate's polled input: the
//! same rules hold for a cycle through a clock net, whichever side's selection closes it.

/// A mux: its output by its selection, which its plan's trigger steps from `sel` to `then` at 5 ns and to `last` at
/// 15 ns. Selection 0 gives 10, 1 the input plus one, 2 the input, 3 gives 20, 4 the input plus one while `gate` is
/// not 0 (and 10 while it is). With `beat` 1 a trigger counts a beat every 100 ps, which the output reads, so its memo
/// is red at every beat and would turn direct for its red streak.
#[sim_regs_macro::model]
pub mod mux {
    use sim_periph::{Instant, Polled, State, Step, Timeline};

    /// The mux's description.
    pub struct Mux {
        #[default(0)]
        sel: u8,
        #[default(0)]
        then: u8,
        #[default(0)]
        last: u8,
        #[default(0)]
        beat: u8,
    }

    struct Model {
        pub inp: Polled<u8>,
        pub gate: Polled<u8>,
        step: State<u8>,
        #[default(100)]
        next: State<u64>,
        beats: State<u32>,
    }

    impl Model {
        /// The selection's steps: 0, then 1 from 5 ns, then 2 from 15 ns.
        fn plan() -> impl Timeline<Value = u8> {
            Step::now(0)
                .then_at(Instant::from_ps(5_000), 1)
                .then_at(Instant::from_ps(15_000), 2)
        }

        /// The beats so far, for the test.
        pub(crate) fn beats(&self) -> u32 {
            *self.beats
        }

        /// The next beat: at `next` with `beat` 1, never without.
        fn beating(&self) -> impl Timeline<Value = bool> {
            let at = if *self.beat == 0 {
                Instant::MAX
            } else {
                Instant::from_ps(*self.next)
            };
            Step::now(false).then_at(at, true)
        }

        /// The output.
        #[must_use]
        pub fn out(&self) -> u8 {
            let _ = *self.beats;
            let selection = match *self.step {
                0 => *self.sel,
                1 => *self.then,
                _ => *self.last,
            };
            match selection {
                0 => 10,
                1 => self.inp.wrapping_add(1),
                2 => *self.inp,
                3 => 20,
                _ if *self.gate != 0 => self.inp.wrapping_add(1),
                _ => 10,
            }
        }

        #[on(Self::plan())]
        fn stepped(&mut self) {
            *self.step += 1;
        }

        #[on(self.beating())]
        fn beaten(&mut self) {
            *self.beats += 1;
            *self.next += 100;
        }
    }
}

/// The register list of `Switch`: `SEL`, its selection.
macro_rules! switch_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SEL @ 0x0 reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

/// A mux whose selection is its register `SEL`, which the guest writes: 0 gives 10, 1 the input plus one, any other
/// selection 20.
#[sim_regs_macro::model(regs = switch_regs)]
pub mod switch {
    use sim_periph::Polled;

    /// The switch's description.
    pub struct Switch {}

    struct Model {
        pub inp: Polled<u8>,
    }

    impl Model {
        /// The output.
        #[must_use]
        pub fn out(&self) -> u8 {
            match *self.sel.v {
                0 => 10,
                1 => self.inp.wrapping_add(1),
                _ => 20,
            }
        }
    }
}

/// A clock source of 1 MHz that runs while its polled input is not 0. With `open` not 0 it runs whatever its input
/// until its plan's trigger at 5 ns, from which on it reads the input.
#[sim_regs_macro::model]
pub mod gate {
    use sim_periph::{Clock, ClockEnable, Instant, Polled, State, Step, Timeline};

    /// The gate's description.
    pub struct Gate {
        #[default(0)]
        open: u8,
    }

    struct Model {
        pub inp: Polled<u8>,
        step: State<u8>,
    }

    impl Model {
        /// The clock: 1 MHz, gated by the input once it reads it.
        #[continuous]
        pub fn clk(&self) -> Clock {
            let reads = *self.open == 0 || *self.step != 0;
            Clock::root()
                .divide(1_000_000)
                .gate(ClockEnable::from(!reads || *self.inp != 0))
        }

        /// The input it holds, for the test.
        pub(crate) fn held(&self) -> u8 {
            *self.inp
        }

        /// The step at 5 ns.
        fn plan() -> impl Timeline<Value = u8> {
            Step::now(0).then_at(Instant::from_ps(5_000), 1)
        }

        #[on(Self::plan())]
        fn stepped(&mut self) {
            *self.step = 1;
        }
    }
}

/// A meter of a polled clock input: its output is 1 while the clock runs, else 0, or the other way round with
/// `invert` not 0. With `late` not 0 it gives 0 without reading the clock until its plan's trigger at 5 ns.
#[sim_regs_macro::model]
pub mod meter {
    use sim_periph::{Clock, Instant, Polled, State, Step, Timeline};

    /// The meter's description.
    pub struct Meter {
        #[default(0)]
        invert: u8,
        #[default(0)]
        late: u8,
    }

    struct Model {
        pub clk: Polled<Clock>,
        step: State<u8>,
    }

    impl Model {
        /// Whether the clock runs (or, inverted, stands).
        #[must_use]
        pub fn out(&self) -> u8 {
            if *self.late != 0 && *self.step == 0 {
                return 0;
            }
            u8::from(self.clk.freq().is_some() != (*self.invert != 0))
        }

        /// The step at 5 ns.
        fn plan() -> impl Timeline<Value = u8> {
            Step::now(0).then_at(Instant::from_ps(5_000), 1)
        }

        #[on(Self::plan())]
        fn stepped(&mut self) {
            *self.step = 1;
        }
    }
}

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{BuildError, BusMatrix, Composite, Machine, Memory, MemoryBlock};
use sim_periph::{Freq, SimDuration, Warning};
use sim_periph_generic::FixedClock;

use gate::Gate;
use meter::Meter;
use mux::Mux;
use switch::Switch;

/// A clocked core and four muxes.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    a: Mux,
    b: Mux,
    c: Mux,
    d: Mux,
}

/// The board with muxes `a` and `b`, and `c` and `d` giving 10, its core clocked.
fn board(a: Mux, b: Mux) -> Board {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let (c, d) = (Mux::default(), Mux::default());
    Board {
        cpu,
        hclk,
        a,
        b,
        c,
        d,
    }
}

/// A mux selecting `sel`, then `then` at 5 ns, then `last` at 15 ns.
fn mux(sel: u8, then: u8, last: u8) -> Mux {
    Mux::builder().sel(sel).then(then).last(last).build()
}

/// A mux that keeps selection `sel`.
fn fixed(sel: u8) -> Mux {
    mux(sel, sel, sel)
}

/// The outputs of `a` and `b`.
fn outs(m: &Machine) -> [u8; 2] {
    ["a", "b"].map(|name| m.model(m.find::<Mux>(name).expect("a mux")).out())
}

/// The warnings the machine took, without their times.
fn warnings(m: &mut Machine) -> Vec<Warning> {
    m.take_warnings()
        .kept
        .into_iter()
        .map(|w| w.warning)
        .collect()
}

/// Runs `m` for `ps`.
fn run(m: &mut Machine, ps: u64) {
    m.run_for(SimDuration::from_ps(ps)).expect("the run");
}

#[test]
fn two_muxes_that_read_each_other_at_reset_are_a_build_error_whatever_they_derive() {
    for sel in [1, 2] {
        let b = board(fixed(sel), fixed(sel));
        b.a.out().to(b.b.inp());
        b.b.out().to(b.a.inp());
        match Machine::build(&b) {
            Err(error @ BuildError::DerivationCycle { .. }) => assert_eq!(
                error.to_string(),
                "the derivations form a cycle through a -> b",
                "selection {sel}"
            ),
            other => panic!("selection {sel}: {:?}", other.err()),
        }
    }
}

#[test]
fn a_mux_that_reads_its_own_output_is_a_build_error() {
    let b = board(fixed(1), Mux::default());
    b.a.out().to(b.a.inp());
    let Err(error) = Machine::build(&b) else {
        panic!("a build error")
    };
    assert_eq!(error.to_string(), "the derivations form a cycle through a");
}

#[test]
fn a_cycle_the_reset_time_delivery_closes_is_a_build_error() {
    // d gives 10 and c passes it on, but c's output is 0 until the reset-time delivery commits c's join; a reads its
    // input only once its gate (c's output) is not 0, so a and b close a -> b -> a only in that delivery.
    let mut b = board(fixed(4), fixed(1));
    b.c = fixed(2);
    b.d.out().to(b.c.inp());
    b.c.out().to(b.a.gate());
    b.a.out().to(b.b.inp());
    b.b.out().to(b.a.inp());
    let Err(error) = Machine::build(&b) else {
        panic!("a build error")
    };
    assert_eq!(
        error.to_string(),
        "the derivations form a cycle through a -> b"
    );
}

#[test]
fn a_chain_and_a_loop_left_open_by_the_selection_build_and_derive() {
    // c -> a -> b is a chain; b -> a closes no cycle while a gives 10 without reading its input.
    let b = board(fixed(0), fixed(1));
    b.a.out().to(b.b.inp());
    b.b.out().to(b.a.inp());
    let mut m = Machine::build(&b).expect("the open loop builds");
    assert_eq!(outs(&m), [10, 11]);
    run(&mut m, 20_000);
    assert_eq!(outs(&m), [10, 11]);
    assert_eq!(warnings(&mut m), []);

    let b = board(fixed(1), fixed(1));
    b.c.out().to(b.a.inp());
    b.a.out().to(b.b.inp());
    let m = Machine::build(&b).expect("the chain builds");
    assert_eq!(outs(&m), [11, 12], "c's 10 plus one, plus one");
}

#[test]
fn a_selection_that_closes_a_cycle_warns_and_the_receiver_keeps_its_value_until_it_opens() {
    // a gives 10 until 5 ns, then b's output plus one (closing a -> b -> a), then 20 from 15 ns.
    let b = board(mux(0, 1, 3), fixed(1));
    b.a.out().to(b.b.inp());
    b.b.out().to(b.a.inp());
    let mut m = Machine::build(&b).expect("the loop is open at reset");
    assert_eq!(outs(&m), [10, 11]);
    run(&mut m, 10_000);
    assert_eq!(
        warnings(&mut m),
        [Warning::DerivationCycle {
            model: std::any::type_name::<<mux::Mux as sim_periph::model::Description>::Model>()
        }]
    );
    assert_eq!(outs(&m), [12, 11], "b keeps a's 10; a reads b's 11");
    run(&mut m, 10_000);
    assert_eq!(outs(&m), [20, 21], "the loop opened: b follows a again");
    assert_eq!(warnings(&mut m), [], "one warning per closing");
}

#[test]
fn a_watched_output_red_at_every_beat_closes_a_cycle_seen_at_its_first_closing_evaluation() {
    // a's memo is red at each of its beats before 5 ns, with no green answer between: a red streak, but
    // a watched output keeps recording, so the closing evaluation at 5 ns shows the new read set at once.
    let a = Mux::builder().sel(0).then(1).last(1).beat(1).build();
    let b = board(a, fixed(1));
    b.a.out().to(b.b.inp());
    b.b.out().to(b.a.inp());
    let mut m = Machine::build(&b).expect("the loop is open at reset");
    run(&mut m, 10_000);
    let beats = m.model(m.find::<Mux>("a").expect("a mux")).beats();
    assert_eq!(
        beats, 100,
        "a beat every 100 ps up to 10 ns, the one at 10 ns included"
    );
    assert_eq!(warnings(&mut m).len(), 1, "one closing");
    assert_eq!(
        outs(&m),
        [12, 11],
        "b keeps a's 10 from before the closing write"
    );
}

/// The guest-closed board of [`a_selection_that_closes_a_cycle_warns_and_the_receiver_keeps_its_value_until_it_opens`].
fn closing() -> Machine {
    let b = board(mux(0, 1, 3), fixed(1));
    b.a.out().to(b.b.inp());
    b.b.out().to(b.a.inp());
    Machine::build(&b).expect("the loop is open at reset")
}

#[test]
fn a_restore_of_a_snapshot_taken_while_a_net_is_cut_cuts_it_again() {
    let mut cut = closing();
    run(&mut cut, 10_000);
    assert_eq!(warnings(&mut cut).len(), 1);
    let snapshot = cut.snapshot().expect("a quiet point");
    // Into a machine that never closed the cycle: the restore finds it closed, cuts the net, and warns once.
    let mut fresh = closing();
    fresh.restore(&snapshot).expect("the restore");
    assert_eq!(
        warnings(&mut fresh).len(),
        1,
        "the restore closed the cycle"
    );
    assert_eq!(outs(&fresh), [12, 11], "b keeps a's 10");
    run(&mut fresh, 4_000);
    assert_eq!(outs(&fresh), [12, 11]);
    assert_eq!(warnings(&mut fresh), [], "the cut stays, no second warning");
    // Into the machine that holds the cut already: nothing new.
    cut.restore(&snapshot).expect("the restore");
    assert_eq!(warnings(&mut cut), []);
    // Both open the cycle at 15 ns and b follows a again.
    run(&mut fresh, 6_000);
    run(&mut cut, 10_000);
    assert_eq!((outs(&fresh), outs(&cut)), ([20, 21], [20, 21]));
}

#[test]
fn a_later_read_set_change_on_a_cut_cycle_keeps_the_cut_where_it_is() {
    // a closes a -> b -> a at 5 ns and its net to b is cut; at 15 ns b stops reading its gate (c's 10) and reads only
    // its input, a change of its read set on the same cycle: the search keeps a's cut, so b keeps a's 10.
    let b = board(mux(0, 1, 1), mux(4, 4, 1));
    b.c.out().to(b.b.gate());
    b.a.out().to(b.b.inp());
    b.b.out().to(b.a.inp());
    let mut m = Machine::build(&b).expect("the loop is open at reset");
    assert_eq!(outs(&m), [10, 11]);
    run(&mut m, 10_000);
    assert_eq!(warnings(&mut m).len(), 1);
    run(&mut m, 10_000);
    assert_eq!(outs(&m), [12, 11], "b still holds a's 10");
    assert_eq!(warnings(&mut m), [], "the same cut, no new warning");
}

/// b closes a -> b -> a at 5 ns (b's output turns to its input plus one) and opens it at 15 ns (20); a, the first
/// output in slot order, is the source of the canonical edge, so the machine cuts a's net to b, not b's own.
fn closed_by_b() -> Machine {
    let b = board(fixed(1), mux(0, 1, 3));
    b.a.out().to(b.b.inp());
    b.b.out().to(b.a.inp());
    Machine::build(&b).expect("the loop is open at reset")
}

#[test]
fn a_cycle_is_cut_at_its_canonical_edge_whichever_output_closed_it() {
    let mut m = closed_by_b();
    assert_eq!(outs(&m), [11, 10]);
    run(&mut m, 10_000);
    assert_eq!(
        warnings(&mut m),
        [Warning::DerivationCycle {
            model: std::any::type_name::<<mux::Mux as sim_periph::model::Description>::Model>()
        }]
    );
    assert_eq!(
        outs(&m),
        [13, 12],
        "b's 12 reached a; a's 13 stopped at its cut net, b holds a's 11"
    );
}

#[test]
fn a_run_split_by_a_restore_after_the_cut_ends_as_the_uninterrupted_run() {
    let mut whole = closed_by_b();
    run(&mut whole, 12_000);
    let cut_at = |m: &mut Machine| {
        m.take_warnings()
            .kept
            .iter()
            .map(|w| w.slot)
            .collect::<Vec<_>>()
    };
    let whole_cut = cut_at(&mut whole);
    let at_12 = outs(&whole);
    run(&mut whole, 8_000);
    let mut first = closed_by_b();
    run(&mut first, 10_000);
    let snapshot = first.snapshot().expect("a quiet point");
    let mut second = closed_by_b();
    second.restore(&snapshot).expect("the restore");
    assert_eq!(
        cut_at(&mut second),
        whole_cut,
        "the restore cut the same net, a's, again"
    );
    run(&mut second, 2_000);
    assert_eq!(
        outs(&second),
        at_12,
        "the same values while the cycle is cut"
    );
    run(&mut second, 8_000);
    assert_eq!(outs(&second), outs(&whole), "the same end values");
    assert_eq!(outs(&whole), [21, 20]);
}

/// The window of the switch `a`.
const SWITCH: u32 = 0x4000_0000;
/// The flash with the image, at the Cortex-M33's vector table.
const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;

/// The vector table (stack pointer, entry 0x100 into the flash) and at 0x100 a program that writes 1 to the switch's
/// `SEL`, counts 200 loops down, writes 3, and loops.
fn image() -> Vec<u8> {
    let mut image = vec![0; 0x118];
    image[0..4].copy_from_slice(&(SRAM + 0x1000).to_le_bytes());
    image[4..8].copy_from_slice(&(FLASH + 0x101).to_le_bytes());
    let code: [u16; 9] = [
        0x4904, // ldr r1, [pc, #16]: SWITCH
        0x2001, // movs r0, #1
        0x6008, // str r0, [r1]
        0x22C8, // movs r2, #200
        0x3A01, // subs r2, #1
        0xD1FD, // bne (the subs)
        0x2003, // movs r0, #3
        0x6008, // str r0, [r1]
        0xE7FE, // b .
    ];
    for (i, half) in code.iter().enumerate() {
        image[0x100 + 2 * i..0x102 + 2 * i].copy_from_slice(&half.to_le_bytes());
    }
    image[0x114..0x118].copy_from_slice(&SWITCH.to_le_bytes());
    image
}

/// A core at 10 MHz running the image, the switch `a` in its address map, and the mux `b`.
#[derive(Composite)]
struct Guest {
    cpu: CortexM,
    hclk: FixedClock,
    sys: BusMatrix,
    flash: MemoryBlock,
    sram: MemoryBlock,
    a: Switch,
    b: Mux,
}

/// The guest board with `b` selecting the input plus one and `a`, `b` reading each other; the image loaded.
fn guest() -> Machine {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(10_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let sys = BusMatrix::new();
    sys.input(cpu.port(CorePort::CAhb));
    sys.input(cpu.port(CorePort::SAhb));
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let sram = MemoryBlock::new(Memory::ram(0x2000));
    sys.output(FLASH..FLASH + 0x1000).to(&flash);
    sys.output(SRAM..SRAM + 0x2000).to(&sram);
    let (a, b) = (Switch::default(), fixed(1));
    sys.output(SWITCH..SWITCH + 4).to(&a);
    a.out().to(b.inp());
    b.out().to(a.inp());
    let board = Guest {
        cpu,
        hclk,
        sys,
        flash,
        sram,
        a,
        b,
    };
    let mut m = Machine::build(&board).expect("the loop is open at reset");
    assert!(m.write_memory(FLASH, &image()), "the image");
    m
}

/// The outputs of the switch `a` and the mux `b`.
fn guest_outs(m: &Machine) -> [u8; 2] {
    let a = m.model(m.find::<Switch>("a").expect("the switch")).out();
    let b = m.model(m.find::<Mux>("b").expect("a mux")).out();
    [a, b]
}

#[test]
fn a_cycle_a_guests_register_write_closes_warns_and_the_receiver_keeps_its_value_until_the_next_write()
 {
    let mut m = guest();
    assert_eq!(guest_outs(&m), [10, 11]);
    run(&mut m, 10_000_000);
    assert_eq!(
        warnings(&mut m),
        [Warning::DerivationCycle {
            model: std::any::type_name::<<switch::Switch as sim_periph::model::Description>::Model>(
            )
        }],
        "the write of 1 closed a -> b -> a"
    );
    assert_eq!(guest_outs(&m), [12, 11], "b keeps a's 10; a reads b's 11");
    run(&mut m, 200_000_000);
    assert_eq!(
        guest_outs(&m),
        [20, 21],
        "the write of 3 opened the loop: b follows a again"
    );
    assert_eq!(warnings(&mut m), [], "one warning per closing");
}

/// A clocked core, a gate and a meter.
#[derive(Composite)]
struct Loop {
    cpu: CortexM,
    hclk: FixedClock,
    gate: Gate,
    meter: Meter,
}

/// The board with `gate` and `meter`, the gate's clock wired to the meter's clock input and the meter's output to
/// the gate's input: the gate's clock reads the meter's output while it reads its input, and the meter's output
/// reads the gate's clock while it reads its clock.
fn gate_loop(gate: Gate, meter: Meter) -> Loop {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    gate.clk().to(meter.clk());
    meter.out().to(gate.inp());
    Loop {
        cpu,
        hclk,
        gate,
        meter,
    }
}

#[test]
fn a_cycle_through_a_polled_clock_input_is_a_build_error() {
    for invert in [0, 1] {
        let board = gate_loop(Gate::default(), Meter::builder().invert(invert).build());
        let Err(error) = Machine::build(&board) else {
            panic!("invert {invert}: a build error")
        };
        assert_eq!(
            error.to_string(),
            "the derivations form a cycle through gate -> meter",
            "invert {invert}"
        );
    }
}

/// The meter's output and the input the gate holds.
fn loop_outs(m: &Machine) -> [u8; 2] {
    let meter = m.model(m.find::<Meter>("meter").expect("the meter")).out();
    let gate = m.model(m.find::<Gate>("gate").expect("the gate")).held();
    [meter, gate]
}

/// The warning of a cycle the machine cut at the meter's net.
fn meter_cut() -> Warning {
    Warning::DerivationCycle {
        model: std::any::type_name::<<meter::Meter as sim_periph::model::Description>::Model>(),
    }
}

#[test]
fn a_meter_that_starts_reading_its_clock_closes_a_cycle_that_warns_and_its_receiver_keeps_its_value()
 {
    // Until 5 ns the meter gives 0 without reading the clock, and the gate stands at its input 0; from 5 ns the
    // inverted meter reads the standing clock and gives 1, which the cut keeps from the gate.
    let board = gate_loop(Gate::default(), Meter::builder().invert(1).late(1).build());
    let mut m = Machine::build(&board).expect("the loop is open at reset");
    assert_eq!(loop_outs(&m), [0, 0]);
    run(&mut m, 10_000);
    assert_eq!(warnings(&mut m), [meter_cut()]);
    assert_eq!(loop_outs(&m), [1, 0], "the gate keeps the meter's 0");
    run(&mut m, 10_000);
    assert_eq!((loop_outs(&m), warnings(&mut m)), ([1, 0], vec![]));
}

#[test]
fn a_clock_that_starts_reading_its_input_closes_a_cycle_cut_before_its_clock_travels() {
    // Until 5 ns the gate runs whatever its input, and the inverted meter gives 0; from 5 ns the gate reads its
    // input 0 and stands, which turns the meter to 1. The search runs at the commit of clocks that evaluates the
    // gate's clock, before the standing clock reaches the meter, so the cut keeps the meter's 1 from the gate.
    let board = gate_loop(
        Gate::builder().open(1).build(),
        Meter::builder().invert(1).build(),
    );
    let mut m = Machine::build(&board).expect("the loop is open at reset");
    assert_eq!(loop_outs(&m), [0, 0]);
    run(&mut m, 10_000);
    assert_eq!(warnings(&mut m), [meter_cut()]);
    assert_eq!(
        loop_outs(&m),
        [1, 0],
        "the gate keeps the 0 it had before its clock read it"
    );
    run(&mut m, 10_000);
    assert_eq!((loop_outs(&m), warnings(&mut m)), ([1, 0], vec![]));
}
