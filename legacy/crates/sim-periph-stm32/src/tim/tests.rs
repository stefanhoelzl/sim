//! Unit tests of the TIM that the L3 requirement tests (`tests/tim/`) don't reach: a DMAR access has the observable
//! effects of the same access to the register behind the window (warnings, storage, the interrupt line, the
//! counter), the order of events that share an instant, the time base's laziness (`lazy`), and its timelines across
//! re-anchors and restores (`timeline`).

use super::{Event, Model, Tim, TimWarning};
use sim_iface::DmaRequest;
use sim_machine::{Harness, Partner};
use sim_periph::access::Request;
use sim_periph::model::{Reply, Requester};
use sim_periph::{
    Ack, Clock, Freq, InputHandle, Instant, Level, OutputHandle, Reset, Size, Warning,
};

mod lazy;
mod timeline;

pub(super) const CR1: u32 = 0x00;
const CR2: u32 = 0x04;
const SMCR: u32 = 0x08;
pub(super) const DIER: u32 = 0x0C;
pub(super) const SR: u32 = 0x10;
pub(super) const EGR: u32 = 0x14;
const CCER: u32 = 0x20;
pub(super) const CNT: u32 = 0x24;
pub(super) const PSC: u32 = 0x28;
pub(super) const ARR: u32 = 0x2C;
const DCR: u32 = 0x3DC;
const DMAR: u32 = 0x3E0;
pub(super) const CEN: u32 = 1;
pub(super) const UDIS: u32 = 1 << 1;
pub(super) const URS: u32 = 1 << 2;
pub(super) const ARPE: u32 = 1 << 7;
pub(super) const UIE: u32 = 1;
pub(super) const UDE: u32 = 1 << 8;

/// One kernel cycle at 4 MHz.
pub(super) const K_PS: u64 = 250_000;

/// The instant of kernel cycle `k` at 4 MHz.
pub(super) const fn t(k: u64) -> Instant {
    Instant::from_ps(k * K_PS)
}

/// A TIM in a harness, its bus clock and its 4 MHz kernel clock running from t = 0, with the handles of its ports.
pub(super) struct Bench {
    pub(super) h: Harness,
    pub(super) kernel: InputHandle<Tim, Clock>,
    reset: InputHandle<Tim, Reset>,
    irq: OutputHandle<Tim, Level>,
    /// The GPDMA1 end of `upd_dma`: the request it takes, the acknowledges it gives.
    dma: Partner<Tim, Requester<DmaRequest>>,
}

impl Bench {
    /// A fresh TIM with its kernel clock at 4 MHz from t = 0.
    pub(super) fn running() -> Self {
        let tim = Tim::default();
        let (kernel, reset) = (tim.kernel_clock(), tim.reset());
        let (irq, upd_dma) = (tim.event(Event::Update), tim.upd_dma());
        let mut h = Harness::of(tim).expect("the harness builds");
        h.clock(&kernel, Freq::hz(4_000_000).ok());
        let dma = h.partner(&upd_dma);
        Self {
            h,
            kernel,
            reset,
            irq,
            dma,
        }
    }

    /// The bench's machine saved now and restored into a fresh bench.
    pub(super) fn restored(self) -> Self {
        let snapshot = self.h.snapshot().expect("the snapshot is taken");
        let mut fresh = Self::running();
        fresh.h.restore(&snapshot).expect("the snapshot restores");
        fresh
    }

    /// Advances to kernel cycle `k`.
    pub(super) fn at(&mut self, k: u64) {
        self.h.advance_to(t(k));
    }

    /// Writes `value` to `offset` now.
    #[track_caller]
    pub(super) fn w(&mut self, offset: u32, value: u32) {
        assert_eq!(
            self.h.access(Request::write(offset, value)),
            Reply::ok(0),
            "write {offset:#x}"
        );
    }

    /// Reads `offset` now.
    #[track_caller]
    pub(super) fn r(&mut self, offset: u32) -> u32 {
        let read = self.h.access(Request::read(offset)).into_result();
        read.unwrap_or_else(|e| panic!("read {offset:#x}: {e:?}"))
    }

    /// `SR.UIF` now.
    pub(super) fn uif(&mut self) -> u32 {
        self.r(SR) & 1
    }

    /// `DMAR` accesses the register at `offset` (`DCR.DBA` = offset / 4).
    fn window(&mut self, offset: u32) {
        self.w(DCR, offset / 4);
    }

    /// The level of the update interrupt line now.
    pub(super) fn irq_level(&self) -> bool {
        self.h.output(&self.irq).is_high()
    }

    /// The changes of the update interrupt line after the initial level at zero.
    pub(super) fn rises(&self) -> Vec<(Instant, bool)> {
        changes(self.h.history(&self.irq))
    }

    /// The changes of `upd_dma` after the initial level at zero.
    pub(super) fn requests(&self) -> Vec<(Instant, bool)> {
        changes(self.h.history(self.dma.input()))
    }

    /// The GPDMA1 acknowledge of `upd_dma`, now.
    pub(super) fn dack(&mut self) {
        self.h.push(self.dma.output(), Ack { last: false });
    }

    /// Drives the reset input to `value` now.
    pub(super) fn reset(&mut self, value: Reset) {
        self.h.drive(&self.reset, value);
    }

    /// A read of the model's cells.
    pub(super) fn model<R>(&self, f: impl FnOnce(&Model) -> R) -> R {
        self.h.inspect::<Model, _>(f)
    }

    /// The warnings so far.
    fn warnings(&self) -> Vec<Warning> {
        self.h.warnings().to_vec()
    }
}

/// The changes of a history after the initial level at zero, as (instant, level high).
fn changes<V>(history: Vec<(Instant, V)>) -> Vec<(Instant, bool)>
where
    Level: From<V>,
{
    history
        .into_iter()
        .filter(|&(at, _)| at != Instant::ZERO)
        .map(|(at, value)| (at, Level::from(value).is_high()))
        .collect()
}

#[test]
fn the_update_event_output_follows_a_kernel_clock_change_before_its_predicted_rise() {
    let mut b = Bench::running();
    b.w(PSC, 0);
    b.w(ARR, 39);
    b.at(1);
    b.w(EGR, 1);
    b.at(2);
    b.w(SR, 0);
    b.at(3);
    b.w(DIER, UIE);
    b.at(10);
    b.w(CR1, CEN);
    b.at(20);
    let kernel = b.kernel.clone();
    b.h.clock(&kernel, Freq::hz(8_000_000).ok());
    b.h.advance_to(Instant::from_ps(20_000_000));
    assert_eq!(b.r(SR), 1);
    assert_eq!(
        b.rises(),
        [(Instant::from_ps(8_875_000), true)],
        "the overflow on the 8 MHz clock, not the 4 MHz prediction (12.75 us)"
    );
}

#[test]
fn a_dmar_write_of_a_stubbed_control_warns_and_stores_like_a_direct_write() {
    let mut b = Bench::running();
    for (offset, value) in [(CR1, 0x10), (CR2, 0x10), (SMCR, 0x01), (CCER, 0x01)] {
        let before = b.warnings().len();
        b.window(offset);
        b.w(DMAR, value);
        let direct = {
            let mut d = Bench::running();
            d.w(offset, value);
            d.warnings()
        };
        assert_eq!(b.warnings()[before..], direct, "warning for {offset:#x}");
        assert_eq!(direct.len(), 1, "{offset:#x} warns");
        assert_eq!(b.r(offset), value, "storage of {offset:#x}");
        assert_eq!(b.r(DMAR), value, "DMAR read of {offset:#x}");
    }
}

#[test]
fn dmar_reaches_the_counter_and_the_active_auto_reload() {
    let mut b = Bench::running();
    b.w(DIER, UIE);
    // CNT through the window: the counter takes the value and DMAR reads it counting.
    b.window(CNT);
    b.w(DMAR, 7);
    assert_eq!(b.r(CNT), 7);
    b.w(CR1, CEN);
    b.at(3);
    assert_eq!(b.r(DMAR), 9, "enabled at @1, ticks at @2 and @3");
    // ARR through the window with ARPE = 0: ARR_act follows one kernel cycle later, so the counter overflows
    // after 12 instead of running to 0xFFFF_FFFF.
    b.window(ARR);
    b.w(DMAR, 12);
    assert_eq!(b.r(ARR), 12);
    b.at(6);
    assert!(!b.irq_level());
    b.at(7);
    assert!(b.irq_level(), "overflow after CNT = 12");
    assert_eq!(b.r(CNT), 0);
    assert!(b.warnings().is_empty(), "no warning on the way");
}

#[test]
fn dmar_writes_to_dier_and_egr_raise_the_interrupt() {
    let mut b = Bench::running();
    b.window(DIER);
    b.w(DMAR, UIE);
    assert!(!b.irq_level());
    assert_eq!(b.r(DIER), UIE);
    b.window(EGR);
    b.w(DMAR, 1);
    assert!(b.irq_level(), "UG through the window sets UIF");
    assert_eq!(b.r(SR), 1);
    // SR through the window, in the instant of UG: rc_w0 clears the flag and the line falls.
    b.window(SR);
    assert_eq!(b.r(DMAR), 1);
    b.w(DMAR, 0);
    assert!(!b.irq_level());
    assert_eq!(b.r(SR), 0);
}

#[test]
fn dmar_to_an_unlisted_offset_reads_zero_ignores_writes_and_warns_like_a_direct_access() {
    let mut b = Bench::running();
    b.w(PSC, 0x56);
    b.window(PSC);
    assert_eq!(b.r(DMAR), 0x56);
    assert!(b.warnings().is_empty(), "a listed register: no warning");
    b.window(0x30);
    assert_eq!(b.r(DMAR), 0, "read of 0x30");
    b.w(DMAR, 0xFFFF_FFFF);
    assert_eq!(b.r(DMAR), 0, "the write is ignored");
    let direct = {
        let mut d = Bench::running();
        d.r(0x30);
        d.w(0x30, 0xFFFF_FFFF);
        d.r(0x30);
        d.warnings()
    };
    assert_eq!(direct, [Warning::Unmapped { offset: 0x30 }; 3]);
    assert_eq!(b.warnings(), direct, "read, write, read: one warning each");
    let peeked = b.h.peek(DMAR);
    assert_eq!(
        (peeked, b.warnings().len()),
        (None, 3),
        "the window has no peek, and the peek warns nothing"
    );
}

#[test]
fn an_overflow_goes_before_a_follow_of_arr_in_its_instant() {
    // ARR = 9 and CNT = 9 at @20: the overflow is due at @21, the same instant as the follow of ARR = 4; the
    // overflow happens with the old active value, and the counter then runs to the new one.
    let mut b = Bench::running();
    b.w(ARR, 9);
    b.w(DIER, UIE);
    b.at(10);
    b.w(CR1, CEN);
    b.at(20);
    b.w(ARR, 4);
    b.w(CNT, 9);
    b.at(21);
    assert!(b.irq_level(), "UEV at @21");
    b.at(22);
    b.w(SR, 0);
    b.at(25);
    assert_eq!(b.r(CNT), 4);
    assert!(!b.irq_level());
    b.at(26);
    assert!(b.irq_level(), "next UEV after ARR + 1 = 5 ticks");
    assert_eq!(b.r(CNT), 0);
}

/// A peek reads at the harness's instant: after a wrap it shows UIF as the bus read at the same instant does.
#[test]
fn a_peek_of_sr_after_a_wrap_equals_the_read_at_the_same_instant() {
    let mut b = Bench::running();
    b.w(ARR, 3);
    b.w(CR1, CEN);
    b.at(10);
    let peeked = b.h.peek(SR);
    assert_eq!(peeked.map(|sr| sr & 1), Some(1), "UIF");
    assert_eq!(Some(b.r(SR)), peeked);
}

/// An acknowledge noted in the instant of a wrap keeps that wrap's request; one noted at an earlier instant clears
/// the request it answers (TIM-061-dma-ack-lower).
#[test]
fn an_acknowledge_in_the_instant_of_a_wrap_keeps_its_request_and_an_earlier_one_clears() {
    // ARR = 3 from @1, started at @0: wraps at @5, @9, @13.
    let mut b = Bench::running();
    b.w(ARR, 3);
    b.w(DIER, UDE);
    b.w(CR1, CEN);
    b.at(5);
    b.dack();
    b.at(7);
    assert_eq!(b.requests(), [(t(5), true)], "the wrap at @5 requests");
    b.dack();
    b.at(9);
    b.dack();
    b.at(11);
    assert_eq!(
        b.requests(),
        [(t(5), true), (t(7), false), (t(9), true)],
        "the acknowledge at @7 clears; the one at @9 keeps the wrap of @9"
    );
    b.dack();
    b.at(12);
    assert_eq!(
        b.requests(),
        [(t(5), true), (t(7), false), (t(9), true), (t(11), false)]
    );
}

impl Bench {
    /// Writes the low `size` bytes of `value` at `addr` now.
    #[track_caller]
    fn w_as(&mut self, addr: u32, size: Size, value: u32) {
        let reply = self
            .h
            .access(Request::write(addr, value).with_size(size, size.lanes_at(addr)));
        assert_eq!(reply, Reply::ok(0), "{size:?} write {addr:#x}");
    }

    /// The warnings of the write of `size` bytes of `value` at `addr` on a fresh bench.
    fn warnings_of(addr: u32, size: Size, value: u32) -> Vec<Warning> {
        let mut b = Self::running();
        b.w_as(addr, size, value);
        b.warnings()
    }
}

/// TIM-072-stub-control-warning: a byte write to the second byte of `CR1` (the lane of `UIFREMAP`, `DITHEN`) warns
/// once when it sets a stubbed control there, and not when it sets none.
#[test]
fn a_byte_write_to_the_second_byte_of_cr1_warns_once_for_a_stubbed_control() {
    let dithen = 1 << (12 - 8);
    let warning = Warning::from(TimWarning::Cr1StubControl);
    assert_eq!(Bench::warnings_of(CR1 + 1, Size::Byte, dithen), [warning]);
    assert_eq!(Bench::warnings_of(CR1 + 1, Size::Byte, 0), []);
}

/// TIM-072-stub-control-warning: a byte write to the high byte of `CR2` (the lane of `MMS_3`) warns once.
#[test]
fn a_byte_write_to_the_high_byte_of_cr2_warns_once_for_mms_3() {
    let mms_3 = 1 << (25 - 24);
    let warning = Warning::from(TimWarning::Cr2MmsNotModeled);
    assert_eq!(Bench::warnings_of(CR2 + 3, Size::Byte, mms_3), [warning]);
}

/// TIM-072-stub-control-warning: a half-word write to `DIER` covers two lanes with a stubbed enable and warns
/// once, in the low half (`CC1IE`) and in the high one (`TERRIE`).
#[test]
fn a_half_word_write_to_dier_warns_once() {
    let warning = Warning::from(TimWarning::DierStubEnable);
    let (cc1ie, terrie) = (1 << 1, 1 << (23 - 16));
    assert_eq!(Bench::warnings_of(DIER, Size::Half, cc1ie), [warning]);
    assert_eq!(Bench::warnings_of(DIER + 2, Size::Half, terrie), [warning]);
}

/// TIM-072-stub-control-warning: a byte write to a lane without a stubbed control (`CR2` bits 15:8, `SMCR` bits
/// 31:24) warns nothing.
#[test]
fn a_byte_write_to_a_lane_without_a_stubbed_control_warns_nothing() {
    assert_eq!(Bench::warnings_of(CR2 + 1, Size::Byte, 0xFF), []);
    assert_eq!(Bench::warnings_of(SMCR + 3, Size::Byte, 0xFF), []);
}

/// TIM-029-cnt-write: a byte or half-word write to `CNT` loads its lanes and keeps the others.
#[test]
fn a_byte_or_half_word_write_to_cnt_keeps_the_other_lanes() {
    let mut b = Bench::running();
    b.w(CNT, 0x1234_5678);
    b.w_as(CNT + 1, Size::Byte, 0xAB);
    assert_eq!(b.r(CNT), 0x1234_AB78);
    b.w_as(CNT + 2, Size::Half, 0xCDEF);
    assert_eq!(b.r(CNT), 0xCDEF_AB78);
}
