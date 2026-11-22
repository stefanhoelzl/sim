//! `#[continuous]` methods of a model on the harness.
//!
//! Timelines.md "Anchors and continuation" and "Values in handlers and the expiry": the accessor is pure and
//! continues the stored anchor at the instant, actions queue loads and restarts, the commit at the quiet point
//! is the one store, an unchanged form changes nothing, a reset anchors afresh, a snapshot carries the anchors,
//! and a latch keeps a set across re-anchors.
//!
//! The test model is TIM-shaped: a counter `cnt` over the prescaled clock `ck_cnt` of a mux `sel_clock` between
//! two oscillators (`clk_a`, an edge every 10 ps; `clk_b`, every 40 ps), the update flag `uif_flag` (wraps or UG
//! since the clear), a compare flag `cmp_flag` (`reaches(CMP)` since its clear), and a SysTick-shaped down counter
//! `down` with its `countflag`. Its reads of a timeline's value at their instant are read actions (`fx.value`), so
//! their memos expire at the timeline's next change (time.md "Values in actions").

use sim_periph::access::Request;
use std::cell::Cell;

use sim_machine::{Harness, SameInstant, TestPort};
use sim_periph::model::Reply;
use sim_periph::{BusError, Instant};

use tim::Tim;

thread_local! {
    /// The calls of the `CNT`, `SR`, and `CSR` read actions and of the form of `cnt`.
    static CALLS: Cell<Calls> = const { Cell::new(Calls { cnt: 0, sr: 0, csr: 0, cnt_forms: 0 }) };
}

/// The calls the model counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Calls {
    cnt: u32,
    sr: u32,
    csr: u32,
    cnt_forms: u32,
}

/// Counts one call in `CALLS`.
fn count(add: impl FnOnce(&mut Calls)) {
    CALLS.with(|c| {
        let mut calls = c.get();
        add(&mut calls);
        c.set(calls);
    });
}

/// The calls so far.
fn calls() -> Calls {
    CALLS.with(Cell::get)
}

/// The registers of `Tim`.
macro_rules! tim_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR1 @ 0x00 reset 0x1 { CEN @ 0 rw; SPARE @ 1 rw; }
            PSC @ 0x04 reset 0x0 { PSC @ 0:16 rw; }
            ARR @ 0x08 reset 0x9 { ARR @ 0:16 rw; }
            CNT @ 0x0C reset 0x0 { CNT @ 0:16 rw; }
            SR @ 0x10 reset 0x0 { UIF @ 0 rw; CMPF @ 1 rw; }
            EGR @ 0x14 reset 0x0 { UG @ 0 rw; }
            SEL @ 0x18 reset 0x0 { B @ 0 rw; }
            CMP @ 0x1C reset 0xFFFF { CMP @ 0:16 rw; }
            RVR @ 0x20 reset 0x4 { RELOAD @ 0:24 rw; }
            CVR @ 0x24 reset 0x0 { CURRENT @ 0:24 rw; }
            CSR @ 0x28 reset 0x0 { COUNTFLAG @ 16 rw; }
            RST @ 0x2C reset 0x0 { GO @ 0 rw; }
            COPY @ 0x30 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// CR1: CEN (bit 0, set at reset) and a bit no clock reads (bit 1). PSC is a preload value that UG makes active;
/// ARR takes effect at once. CNT reads the counter and loads it. SR: UIF (bit 0) and CMPF (bit 1), a 0 clears.
/// EGR.UG: the preload, a restart of `ck_cnt`, a load of 0, and a UIF event. SEL chooses `clk_b`. CVR loads 0 into
/// `down` and clears COUNTFLAG; CSR reads COUNTFLAG (bit 16) and a set one clears it. RST resets the model. A COPY
/// write copies the counter's value at its instant, a COPY read shows it.
#[sim_regs_macro::model(regs = tim_regs)]
pub mod tim {
    use sim_machine::Harness;
    use sim_periph::model::Effects;
    use sim_periph::time::check::{check_seek, check_timeline};
    use sim_periph::time::{
        Clock, ClockEnable, Counter, Direction, Latch, LatchSource, Stamp, Step, Timeline,
    };
    use sim_periph::{FieldWrite, Instant, State};

    use super::count;

    /// The timer's description.
    pub struct Tim {}

    struct Model {
        psc_active: State<u32>,
        uif_cleared: Stamp,
        ug: Stamp,
        cmp_cleared: Stamp,
        cf_cleared: Stamp,
    }

    impl Model {
        #[continuous]
        fn clk_a(&self) -> Clock {
            Clock::root().divide(10)
        }

        #[continuous]
        fn clk_b(&self) -> Clock {
            Clock::root().divide(40)
        }

        #[continuous]
        fn sel_clock(&self) -> Clock {
            if *self.sel.b {
                self.clk_b()
            } else {
                self.clk_a()
            }
            .into()
        }

        #[continuous]
        fn ck_cnt(&self) -> Clock {
            let psc = *self.psc_active + 1;
            (self.sel_clock().gate(ClockEnable::from(*self.cr1.cen))).divide(psc)
        }

        #[continuous]
        fn cnt(&self) -> Counter {
            count(|c| c.cnt_forms += 1);
            Counter::on(self.ck_cnt())
                .wrap(u32::from(*self.arr.arr))
                .width(16)
        }

        #[continuous]
        fn uif_flag(&self) -> Latch<impl LatchSource> {
            let ug = Step::events(&self.ug);
            Latch::since(self.cnt().wraps().either(ug), &self.uif_cleared)
        }

        #[continuous]
        fn cmp_flag(&self) -> Latch<impl LatchSource> {
            Latch::since(
                self.cnt().reaches(u32::from(*self.cmp.cmp)),
                &self.cmp_cleared,
            )
        }

        #[continuous]
        fn down(&self) -> Counter {
            let clock = Clock::root().divide(10);
            Counter::on(clock)
                .wrap(*self.rvr.reload)
                .direction(Direction::Down)
                .width(24)
        }

        #[continuous]
        fn countflag(&self) -> Latch<impl LatchSource> {
            Latch::since(self.down().reaches(0), &self.cf_cleared)
        }

        #[read(CNT)]
        fn cnt_read(&mut self, fx: &mut Effects) -> u32 {
            count(|c| c.cnt += 1);
            fx.value(&self.cnt())
        }

        #[write(CNT.CNT)]
        fn cnt_written(&mut self, req: FieldWrite<TimCnt, u16>) {
            self.cnt_mut().load(req.written().into());
        }

        #[read(SR)]
        fn sr(&mut self, fx: &mut Effects) -> u32 {
            count(|c| c.sr += 1);
            let cmpf = fx.value(&self.cmp_flag());
            u32::from(fx.value(&self.uif_flag())) | u32::from(cmpf) << 1
        }

        #[write(SR)]
        fn sr_written(&mut self, req: TimSrWrite) {
            let value = req.written().bits();
            if value & 1 == 0 {
                self.uif_cleared.record();
            }
            if value & 2 == 0 {
                self.cmp_cleared.record();
            }
        }

        #[write(EGR.UG)]
        fn ug_written(&mut self, req: FieldWrite<TimEgr, bool>) {
            if req.written() {
                *self.psc_active = u32::from(*self.psc.psc);
                self.ck_cnt_mut().restart();
                self.cnt_mut().load(0);
                self.ug.record();
            }
        }

        #[read(CVR)]
        fn cvr(&mut self, fx: &mut Effects) -> u32 {
            fx.value(&self.down())
        }

        #[write(CVR)]
        fn cvr_written(&mut self) {
            self.down_mut().load(0);
            self.cf_cleared.record();
        }

        #[read(CSR)]
        fn csr(&mut self, fx: &mut Effects) -> u32 {
            count(|c| c.csr += 1);
            let flag = fx.value(&self.countflag());
            if flag {
                self.cf_cleared.record();
            }
            u32::from(flag) << 16
        }

        #[write(RST.GO)]
        fn rst(&mut self) {
            self.reset();
        }

        #[write(COPY.V)]
        fn copy(&mut self, fx: &mut Effects) {
            *self.copy.v = fx.value(&self.cnt());
        }
    }

    /// The stored anchors of the timer in `h`, as a snapshot holds them.
    pub(super) fn stored(h: &Harness) -> serde_json::Value {
        h.inspect(|m: &Model| serde_json::to_value(&m.__anchors).expect("the anchors serialize"))
    }

    /// The value of the timer's counter at `t`, read through its accessor outside every entry.
    pub(super) fn cnt_at(h: &Harness, t: Instant) -> u32 {
        h.inspect(|m: &Model| m.cnt().value_at(t))
    }

    /// Checks the timeline contract of every query of the timer's counters and latches.
    pub(super) fn check_queries(h: &Harness) {
        h.inspect(|m: &Model| {
            let cnt = m.cnt();
            check_timeline(&cnt);
            check_seek(&cnt);
            check_timeline(&cnt.wraps());
            check_seek(&cnt.reaches(3));
            check_seek(&cnt.below(3));
            check_seek(&m.down());
            check_timeline(&m.uif_flag());
            check_timeline(&m.countflag());
        });
    }
}

const CR1: u32 = 0x00;
const PSC: u32 = 0x04;
const ARR: u32 = 0x08;
const CNT: u32 = 0x0C;
const SR: u32 = 0x10;
const EGR: u32 = 0x14;
const SEL: u32 = 0x18;
const CMP: u32 = 0x1C;
const RVR: u32 = 0x20;
const CVR: u32 = 0x24;
const CSR: u32 = 0x28;
const RST: u32 = 0x2C;
const COPY: u32 = 0x30;

/// The order of the hardware's changes in an instant, after every access and action (the `order` of a latch's set).
const HARDWARE: u32 = u32::MAX - 1;

const fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

fn tim() -> Harness {
    Harness::of(Tim::default()).expect("the harness builds")
}

fn read(h: &mut Harness, t: u64, reg: u32) -> u32 {
    h.advance_to(ps(t));
    h.access(Request::read(reg))
        .into_result()
        .expect("the register reads")
}

fn write(h: &mut Harness, t: u64, reg: u32, value: u32) {
    h.advance_to(ps(t));
    h.access(Request::write(reg, value))
        .into_result()
        .expect("the register writes");
}

/// The values of `reg` read at each instant of `times`, in order.
fn reads(h: &mut Harness, reg: u32, times: &[u64]) -> Vec<u32> {
    times.iter().map(|&t| read(h, t, reg)).collect()
}

/// A read of `reg` in the instant `i`; its value is in the replies of `same_instant` ([`values`]).
fn read_in(i: &mut SameInstant<'_>, reg: u32) {
    i.access(Request::read(reg));
}

/// A write of `value` to `reg` in the instant `i`.
fn write_in(i: &mut SameInstant<'_>, reg: u32, value: u32) {
    i.access(Request::write(reg, value));
}

/// The values of the replies of `same_instant`, in issue order: a write's 0, a read's value.
fn values(replies: Vec<Reply<u32, BusError>>) -> Vec<u32> {
    let value = |reply: Reply<u32, BusError>| reply.into_result().expect("the register answers");
    replies.into_iter().map(value).collect()
}

/// The timer of `h` saved and restored, at its current instant, into a harness of its own.
fn restored(h: &Harness) -> Harness {
    let snapshot = h.snapshot().expect("a snapshot");
    let mut back = tim();
    back.restore(&snapshot).expect("the restore");
    back
}

#[test]
fn the_counter_counts_the_edges_of_its_clock_from_the_first_instant() {
    let mut h = tim();
    assert_eq!(
        reads(&mut h, CNT, &[0, 9, 10, 95, 100, 105]),
        [0, 0, 1, 9, 0, 0]
    );
    assert_eq!(read(&mut h, 105, SR) & 1, 1, "the wrap at 100 set UIF");
}

#[test]
fn a_cen_write_holds_the_count_and_the_gate_resumes_at_the_parents_next_edge() {
    let mut h = tim();
    write(&mut h, 35, CR1, 0);
    assert_eq!(reads(&mut h, CNT, &[35, 1_000, 1_009]), [3, 3, 3]);
    write(&mut h, 1_005, CR1, 1);
    assert_eq!(reads(&mut h, CNT, &[1_009, 1_010, 1_020]), [3, 4, 5]);
}

#[test]
fn ug_with_a_psc_change_loads_0_and_starts_the_new_prescaler_at_the_ug_instant() {
    let mut h = tim();
    write(&mut h, 35, PSC, 1);
    assert_eq!(read(&mut h, 40, CNT), 4, "PSC is a preload value");
    write(&mut h, 45, EGR, 1);
    assert_eq!(reads(&mut h, CNT, &[45, 59, 60, 79, 80]), [0, 0, 1, 1, 2]);
    assert_eq!(read(&mut h, 80, SR) & 1, 1, "UG with URS 0 set UIF");
}

#[test]
fn a_mux_switch_keeps_the_count_and_takes_the_selected_clocks_own_edges() {
    let mut h = tim();
    write(&mut h, 35, SEL, 1);
    assert_eq!(reads(&mut h, CNT, &[35, 39, 40, 79, 80]), [3, 3, 4, 4, 5]);
    write(&mut h, 85, SEL, 0);
    assert_eq!(
        reads(&mut h, CNT, &[89, 90]),
        [5, 6],
        "back on clk_a's own edges"
    );
}

#[test]
fn a_load_beats_a_continuation_in_one_instant_in_either_order() {
    for load_first in [true, false] {
        let mut h = tim();
        h.advance_to(ps(35));
        let replies = h.same_instant(|i| {
            if load_first {
                write_in(i, CNT, 7);
                write_in(i, SEL, 1);
            } else {
                write_in(i, SEL, 1);
                write_in(i, CNT, 7);
            }
        });
        assert_eq!(values(replies), [0, 0]);
        assert_eq!(
            reads(&mut h, CNT, &[35, 39, 40]),
            [7, 7, 8],
            "load first: {load_first}"
        );
    }
}

#[test]
fn two_loads_in_one_instant_apply_in_the_order_of_their_actions() {
    let mut h = tim();
    h.advance_to(ps(35));
    let seen = h.same_instant(|i| {
        write_in(i, CNT, 2);
        read_in(i, CNT);
        write_in(i, CNT, 5);
    });
    assert_eq!(
        values(seen),
        [0, 2, 0],
        "a reader between the loads sees the first"
    );
    assert_eq!(reads(&mut h, CNT, &[35, 40]), [5, 6]);
}

#[test]
fn an_action_after_a_cnt_write_reads_the_loaded_value() {
    let mut h = tim();
    h.advance_to(ps(35));
    let replies = h.same_instant(|i| {
        write_in(i, CNT, 7);
        write_in(i, COPY, 0);
    });
    assert_eq!(values(replies), [0, 0]);
    assert_eq!(read(&mut h, 36, COPY), 7);
}

/// That the reads of the instant store nothing before its commit is `sim-periph`'s
/// `a_read_in_the_instant_stores_nothing_until_the_commit` (`continuous_tests.rs`): the harness inspects between
/// instants only.
#[test]
fn reads_in_the_instant_see_its_earlier_writes_and_the_commit_stores_them() {
    let mut h = tim();
    let before = tim::stored(&h);
    h.advance_to(ps(135));
    let seen = h.same_instant(|i| {
        i.on(TestPort::P1).access(Request::write(CNT, 7));
        i.on(TestPort::P1).access(Request::write(SR, 0));
        i.on(TestPort::P2).access(Request::read(CNT));
        i.on(TestPort::P2).access(Request::read(SR));
    });
    assert_eq!(
        values(seen),
        [0, 0, 7, 0],
        "port P2 sees port P1's load and its clear"
    );
    assert_ne!(
        tim::stored(&h),
        before,
        "the commit stored the load and the clear"
    );
}

#[test]
fn a_read_after_a_queued_restart_in_the_instant_sees_the_restarted_phase() {
    let mut h = tim();
    write(&mut h, 30, PSC, 3);
    h.advance_to(ps(35));
    let seen = values(h.same_instant(|i| {
        write_in(i, EGR, 1);
        read_in(i, CNT);
        read_in(i, SR);
    }));
    assert_eq!(seen.len(), 3);
    assert_eq!((seen[1], seen[2] & 1), (0, 1), "loaded 0, UIF from UG");
    assert_eq!(
        reads(&mut h, CNT, &[69, 70]),
        [0, 1],
        "four clk_a edges after the restart at 35"
    );
}

#[test]
fn an_unchanged_form_and_a_write_of_another_field_store_nothing() {
    let mut h = tim();
    let before = tim::stored(&h);
    write(&mut h, 35, CR1, 1);
    write(&mut h, 36, ARR, 9);
    write(&mut h, 37, CR1, 3);
    assert_eq!(tim::stored(&h), before, "same forms: no re-anchor");
    assert_eq!(reads(&mut h, CNT, &[40, 100]), [4, 0]);
}

#[test]
fn a_bounce_within_one_instant_stores_nothing_also_with_a_read_between() {
    for read_between in [false, true] {
        let mut h = tim();
        let before = tim::stored(&h);
        h.advance_to(ps(35));
        let seen = h.same_instant(|i| {
            write_in(i, SEL, 1);
            if read_between {
                read_in(i, CNT);
            }
            write_in(i, SEL, 0);
        });
        let mid: &[u32] = if read_between { &[0, 3, 0] } else { &[0, 0] };
        assert_eq!(values(seen), mid);
        assert_eq!(
            tim::stored(&h),
            before,
            "A -> B -> A commits A's anchor unchanged"
        );
        assert_eq!(reads(&mut h, CNT, &[39, 40]), [3, 4]);
    }
}

#[test]
fn across_instants_the_anchor_of_the_second_form_is_kept_exactly() {
    let mut h = tim();
    write(&mut h, 35, SEL, 1);
    let switched = tim::stored(&h);
    write(&mut h, 50, CMP, 3);
    write(&mut h, 60, CR1, 3);
    assert_eq!(tim::stored(&h)["sel_clock"], switched["sel_clock"]);
    assert_eq!(tim::stored(&h)["cnt"], switched["cnt"]);
}

#[test]
fn after_a_reset_the_counter_reads_0_and_its_clock_restarts() {
    let mut h = tim();
    write(&mut h, 1_005, RST, 1);
    assert_eq!(reads(&mut h, CNT, &[1_005, 1_014, 1_015]), [0, 0, 1]);
    assert_eq!(
        read(&mut h, 1_104, SR) & 1,
        0,
        "nothing from before the reset shows"
    );
    assert_eq!(read(&mut h, 1_105, SR) & 1, 1, "the first wrap after it");
    assert_eq!(read(&mut h, 1_105, CNT), 0);
}

#[test]
fn a_wrap_before_a_cnt_write_stays_counted_also_across_a_snapshot() {
    for snapshot in [false, true] {
        let mut h = tim();
        h.advance_to(ps(120));
        if snapshot {
            h = restored(&h);
        }
        write(&mut h, 150, CNT, 3);
        assert_eq!(read(&mut h, 150, SR) & 1, 1, "snapshot: {snapshot}");
        assert_eq!(read(&mut h, 200, SR) & 1, 1);
    }
}

#[test]
fn a_forecast_wrap_a_reanchor_cancels_is_never_counted() {
    let mut h = tim();
    write(&mut h, 50, CNT, 0);
    assert_eq!(
        read(&mut h, 120, SR) & 1,
        0,
        "the wrap forecast for 100 moved to 150"
    );
    write(&mut h, 120, ARR, 19);
    assert_eq!(reads(&mut h, SR, &[249, 250]), [0, 1]);
}

#[test]
fn a_wrap_at_the_reanchor_instant_is_counted() {
    let mut h = tim();
    write(&mut h, 100, ARR, 19);
    assert_eq!(read(&mut h, 100, SR) & 1, 1);
}

#[test]
fn cen_off_and_on_after_a_clear_leaves_uif_clear() {
    let mut h = tim();
    write(&mut h, 105, SR, 0);
    write(&mut h, 115, CR1, 0);
    write(&mut h, 125, CR1, 1);
    assert_eq!(read(&mut h, 130, SR) & 1, 0);
}

#[test]
fn countflag_stays_set_across_two_reload_changes() {
    let mut h = tim();
    write(&mut h, 55, RVR, 9);
    write(&mut h, 57, RVR, 6);
    assert_eq!(read(&mut h, 60, CSR), 1 << 16);
    assert_eq!(read(&mut h, 61, CSR), 0, "the read cleared it");
}

#[test]
fn countflag_cleared_by_a_read_stays_clear_across_a_reload_change() {
    let mut h = tim();
    assert_eq!(read(&mut h, 55, CSR), 1 << 16);
    write(&mut h, 57, RVR, 9);
    assert_eq!(read(&mut h, 58, CSR), 0);
}

#[test]
fn a_cvr_write_clears_countflag_and_its_load_of_0_sets_nothing() {
    let mut h = tim();
    write(&mut h, 55, CVR, 0);
    assert_eq!(reads(&mut h, CSR, &[56, 99]), [0, 0]);
    assert_eq!(read(&mut h, 99, CVR), 1);
    assert_eq!(read(&mut h, 100, CSR), 1 << 16, "the next step into 0");
}

/// The way back of a writing read action: the CSR read that clears COUNTFLAG writes, so the
/// next read records again; from that second poll on, the reads that return 0 are served from its memo until the
/// next step into 0, period after period.
#[test]
fn the_countflag_poll_is_green_from_the_second_poll_until_the_next_zero() {
    let mut h = tim();
    for period in 0..6 {
        let t = 50 * period;
        assert_eq!(read(&mut h, t + 55, CSR), 1 << 16, "period {period}: set");
        let first = calls().csr;
        let polls = reads(&mut h, CSR, &[t + 56, t + 60, t + 61, t + 80, t + 99]);
        assert_eq!(polls, [0; 5], "period {period}: cleared");
        assert_eq!(
            calls().csr,
            first + 1,
            "period {period}: only the second poll calls"
        );
    }
}

#[test]
fn a_compare_flag_stays_set_across_two_loads_that_skip_its_value() {
    for clear in [false, true] {
        let mut h = tim();
        write(&mut h, 25, CMP, 3);
        if clear {
            write(&mut h, 35, SR, 1);
        }
        write(&mut h, 40, CNT, 5);
        write(&mut h, 45, CNT, 6);
        assert_eq!(
            read(&mut h, 47, SR) >> 1,
            u32::from(!clear),
            "cleared: {clear}"
        );
    }
}

#[test]
fn every_query_of_a_reanchored_counter_and_a_continued_latch_keeps_the_contract() {
    let mut h = tim();
    let steps: [(u64, u32, u32); 5] = [
        (35, CNT, 7),
        (45, EGR, 1),
        (55, CR1, 0),
        (65, CR1, 1),
        (75, RVR, 9),
    ];
    for (t, reg, value) in steps {
        write(&mut h, t, reg, value);
        tim::check_queries(&h);
    }
}

#[test]
fn a_latch_stores_only_its_carried_instant_and_a_restored_one_reads_the_same() {
    let mut h = tim();
    h.advance_to(ps(120));
    assert_eq!(
        tim::stored(&h)["uif_flag"],
        serde_json::json!({"instant": 100, "order": HARDWARE})
    );
    let mut back = restored(&h);
    assert_eq!(read(&mut back, 130, SR) & 1, 1);
}

#[test]
fn a_restore_mid_count_gives_the_same_next_edges() {
    let mut h = tim();
    write(&mut h, 35, SEL, 1);
    h.advance_to(ps(50));
    let mut back = restored(&h);
    assert_eq!(reads(&mut back, CNT, &[79, 80, 120]), [4, 5, 6]);
}

#[test]
fn a_count_after_a_gate_off_and_a_clock_change_continues_without_a_jump() {
    let mut h = tim();
    write(&mut h, 35, CR1, 0);
    write(&mut h, 50, SEL, 1);
    write(&mut h, 70, CR1, 1);
    assert_eq!(reads(&mut h, CNT, &[70, 79, 80]), [3, 3, 4]);
}

#[test]
fn a_clock_change_at_an_instant_moves_no_edge_before_it() {
    let mut h = tim();
    h.advance_to(ps(30));
    let at_30 = h.same_instant(|i| {
        read_in(i, CNT);
        write_in(i, SEL, 1);
        read_in(i, CNT);
    });
    assert_eq!(values(at_30), [3, 0, 3], "the edge at 30 stays counted");
}

#[test]
fn a_cnt_read_memo_serves_until_the_counters_next_edge() {
    let mut h = tim();
    read(&mut h, 31, CNT);
    let first = calls().cnt;
    assert_eq!(reads(&mut h, CNT, &[32, 39]), [3, 3]);
    assert_eq!(calls().cnt, first, "green until the edge at 40");
    assert_eq!(read(&mut h, 40, CNT), 4);
    assert_eq!(calls().cnt, first + 1, "red at its expiry");
    write(&mut h, 41, PSC, 1);
    read(&mut h, 42, CNT);
    assert_eq!(calls().cnt, first + 1, "PSC alone changes no form");
    write(&mut h, 43, EGR, 1);
    read(&mut h, 44, CNT);
    assert_eq!(calls().cnt, first + 2, "the UG load turned it red");
}

#[test]
fn an_accessor_read_outside_every_entry_after_a_commit_equals_the_read_at_a_later_instant() {
    let mut h = tim();
    write(&mut h, 35, SEL, 1);
    let outside = tim::cnt_at(&h, ps(80));
    assert_eq!(read(&mut h, 80, CNT), outside);
}

/// UIF set at 100; at 200, a wrap of the counter's form before the reanchor, master A clears UIF and master B
/// writes CNT, with B reading SR between, in both orders: UIF reads 1 in the instant and after it.
#[test]
fn a_clear_and_a_reanchor_at_a_set_of_the_form_before_keep_the_flag_set_in_either_order() {
    for clear_first in [true, false] {
        let mut h = tim();
        h.advance_to(ps(200));
        let replies = h.same_instant(|i| {
            let clear = |i: &mut SameInstant<'_>| i.on(TestPort::P1).access(Request::write(SR, 0));
            let uif = |i: &mut SameInstant<'_>| i.on(TestPort::P2).access(Request::read(SR));
            if clear_first {
                clear(i);
            }
            uif(i);
            i.on(TestPort::P2).access(Request::write(CNT, 5));
            uif(i);
            if !clear_first {
                clear(i);
            }
            uif(i);
        });
        // The places of the writes and of the reads of SR in the issue order.
        let (writes, sr_reads): (&[usize], &[usize]) = if clear_first {
            (&[0, 2], &[1, 3, 4])
        } else {
            (&[1, 3], &[0, 2, 4])
        };
        let values = values(replies);
        let written: Vec<u32> = writes.iter().map(|&i| values[i]).collect();
        assert_eq!(written, [0, 0], "the writes, clear first: {clear_first}");
        let uif: Vec<u32> = sr_reads.iter().map(|&i| values[i] & 1).collect();
        assert_eq!(uif, [1, 1, 1], "UIF, clear first: {clear_first}");
        assert_eq!(
            reads(&mut h, SR, &[210, 249, 250])
                .iter()
                .map(|sr| sr & 1)
                .collect::<Vec<_>>(),
            [1, 1, 1],
            "clear first: {clear_first}: the commit at 200 stored the set, before the reanchored form's wrap at 250"
        );
    }
}

#[test]
fn a_green_counter_serves_its_stored_value_without_its_form() {
    let mut h = tim();
    assert_eq!(read(&mut h, 5, CNT), 0);
    let forms = calls().cnt_forms;
    assert_eq!(
        reads(&mut h, SR, &[30, 105]),
        [0, 1],
        "UIF from the wrap at 100"
    );
    assert_eq!(read(&mut h, 120, CNT), 2);
    assert_eq!(
        calls().cnt_forms,
        forms,
        "the commit's anchored counter, served"
    );
    write(&mut h, 130, ARR, 99);
    assert_eq!(read(&mut h, 130, CNT), 3);
    assert!(
        calls().cnt_forms > forms,
        "a write of a cell its form reads: evaluated"
    );
}

/// The SR read's memo turns red when ARR, which the counter's form reads, is written: the next SR read calls the
/// read action, where the read before the write was served.
#[test]
fn a_reader_served_a_counter_records_the_cells_of_the_counter_s_form() {
    let mut h = tim();
    assert_eq!(read(&mut h, 5, CNT), 0);
    assert_eq!(read(&mut h, 30, SR), 0);
    let first = calls().sr;
    assert_eq!(read(&mut h, 40, SR), 0);
    assert_eq!(calls().sr, first, "green at 40");
    write(&mut h, 40, ARR, 99);
    assert_eq!(read(&mut h, 40, SR), 0);
    assert_eq!(
        calls().sr,
        first + 1,
        "ARR, read by the counter's form, turned the SR memo red"
    );
    assert_eq!(read(&mut h, 150, SR), 0, "no wrap at 100 with ARR = 99");
}

/// The model of the example of `CounterMut::load`: a counter of the edges of `kernel_clock` that loads 1 when it
/// reaches 5, and a timeline output high from count 4 on.
#[sim_regs_macro::model]
pub mod reload {
    use sim_periph::time::{Counter, TimelineExt};
    use sim_periph::{Clock, Level, Polled, Timeline};

    /// The description.
    pub struct Reload {}

    struct Model {
        pub kernel_clock: Polled<Clock>,
    }

    impl Model {
        #[continuous]
        fn cnt(&self) -> Counter {
            Counter::on(*self.kernel_clock).wrap(9)
        }

        #[on(self.cnt().reaches(5))]
        fn reload(&mut self) {
            self.cnt_mut().load(1);
        }

        /// High from count 4 on.
        pub fn four(&self) -> impl Timeline<Value = Level> {
            self.cnt().map(|n| Level::from(n >= 4))
        }
    }
}

/// A counter of 10 ns edges that loads 1 when it reaches 5, at 50 ns, counts on from 1: it reaches 4 at 40 ns, again
/// at 80 ns, and leaves it at each load, at 50 ns and 90 ns.
#[test]
fn a_load_on_a_reach_counts_on_from_the_loaded_value() {
    use sim_periph::{Freq, Level};
    let part = reload::Reload::default();
    let (clock, four) = (part.kernel_clock(), part.four());
    let mut h = Harness::default()
        .join(part)
        .build()
        .expect("the harness builds");
    h.clock(&clock, Freq::hz(100_000_000).ok());
    h.advance_to(ps(125_000));
    let ns = |t: u64| ps(t * 1_000);
    assert_eq!(
        h.history(&four),
        [
            (ns(40), Level::High),
            (ns(50), Level::Low),
            (ns(80), Level::High),
            (ns(90), Level::Low),
            (ns(120), Level::High),
        ],
        "the loads at 50 ns and 90 ns, 4 again 30 ns after each"
    );
}
