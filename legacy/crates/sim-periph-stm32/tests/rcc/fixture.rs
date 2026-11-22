//! Fixture of the RCC L3 tests (crates/sim-periph-stm32/spec/rcc/tests.md "Fixture"): a fresh model at t = 0 in a
//! `Harness`, 32-bit and sub-word accesses by privileged software, time in `hc` (one cycle of `hclk`
//! at reset, 250 ns), and the value of a clock output at a time.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Clock, Freq, InputHandle, Instant, OutputHandle, Reset, SimDuration, Size};
use sim_periph_stm32::rcc::Rcc;

/// One cycle of `hclk` at reset (4 MHz), in picoseconds.
pub(crate) const HC_PS: u64 = 250_000;

/// A clock output of the RCC, selected from its port handles.
pub(crate) type Line = fn(&Ports) -> &OutputHandle<Rcc, Clock>;

/// The port handles of the RCC the tests drive and read, taken from the description before the build.
pub(crate) struct Ports {
    /// The system reset input.
    pub(crate) reset: InputHandle<Rcc, Reset>,
    pub(crate) sysclk: OutputHandle<Rcc, Clock>,
    pub(crate) hclk: OutputHandle<Rcc, Clock>,
    pub(crate) pclk1: OutputHandle<Rcc, Clock>,
    pub(crate) pclk2: OutputHandle<Rcc, Clock>,
    pub(crate) pclk3: OutputHandle<Rcc, Clock>,
    pub(crate) systick_ref_ck: OutputHandle<Rcc, Clock>,
    pub(crate) hsi16: OutputHandle<Rcc, Clock>,
    pub(crate) pll1_r_ck: OutputHandle<Rcc, Clock>,
    pub(crate) pll1_p_ck: OutputHandle<Rcc, Clock>,
    pub(crate) pll1_q_ck: OutputHandle<Rcc, Clock>,
    pub(crate) mco: OutputHandle<Rcc, Clock>,
    pub(crate) gpdma1_hclk: OutputHandle<Rcc, Clock>,
    pub(crate) gpioa_hclk: OutputHandle<Rcc, Clock>,
    pub(crate) tim2_pclk: OutputHandle<Rcc, Clock>,
    pub(crate) tim3_pclk: OutputHandle<Rcc, Clock>,
    pub(crate) tim4_pclk: OutputHandle<Rcc, Clock>,
    pub(crate) tim2_ker_ck: OutputHandle<Rcc, Clock>,
    pub(crate) tim3_ker_ck: OutputHandle<Rcc, Clock>,
    pub(crate) tim4_ker_ck: OutputHandle<Rcc, Clock>,
    pub(crate) usart1_pclk: OutputHandle<Rcc, Clock>,
    pub(crate) usart1_ker_ck: OutputHandle<Rcc, Clock>,
}

impl Ports {
    /// The handles of `rcc`.
    fn of(rcc: &Rcc) -> Self {
        Self {
            reset: rcc.reset(),
            sysclk: rcc.sysclk(),
            hclk: rcc.hclk(),
            pclk1: rcc.pclk1(),
            pclk2: rcc.pclk2(),
            pclk3: rcc.pclk3(),
            systick_ref_ck: rcc.systick_ref_ck(),
            hsi16: rcc.hsi16(),
            pll1_r_ck: rcc.pll1_r_ck(),
            pll1_p_ck: rcc.pll1_p_ck(),
            pll1_q_ck: rcc.pll1_q_ck(),
            mco: rcc.mco(),
            gpdma1_hclk: rcc.gpdma1_hclk(),
            gpioa_hclk: rcc.gpioa_hclk(),
            tim2_pclk: rcc.tim2_pclk(),
            tim3_pclk: rcc.tim3_pclk(),
            tim4_pclk: rcc.tim4_pclk(),
            tim2_ker_ck: rcc.tim2_ker_ck(),
            tim3_ker_ck: rcc.tim3_ker_ck(),
            tim4_ker_ck: rcc.tim4_ker_ck(),
            usart1_pclk: rcc.usart1_pclk(),
            usart1_ker_ck: rcc.usart1_ker_ck(),
        }
    }
}

/// Every clock output of the RCC with its name.
pub(crate) const ALL_LINES: [(&str, Line); 21] = [
    ("sysclk", |p| &p.sysclk),
    ("hclk", |p| &p.hclk),
    ("pclk1", |p| &p.pclk1),
    ("pclk2", |p| &p.pclk2),
    ("pclk3", |p| &p.pclk3),
    ("systick_ref_ck", |p| &p.systick_ref_ck),
    ("hsi16", |p| &p.hsi16),
    ("pll1_r_ck", |p| &p.pll1_r_ck),
    ("pll1_p_ck", |p| &p.pll1_p_ck),
    ("pll1_q_ck", |p| &p.pll1_q_ck),
    ("mco", |p| &p.mco),
    ("gpdma1_hclk", |p| &p.gpdma1_hclk),
    ("gpioa_hclk", |p| &p.gpioa_hclk),
    ("tim2_pclk", |p| &p.tim2_pclk),
    ("tim3_pclk", |p| &p.tim3_pclk),
    ("tim4_pclk", |p| &p.tim4_pclk),
    ("tim2_ker_ck", |p| &p.tim2_ker_ck),
    ("tim3_ker_ck", |p| &p.tim3_ker_ck),
    ("tim4_ker_ck", |p| &p.tim4_ker_ck),
    ("usart1_pclk", |p| &p.usart1_pclk),
    ("usart1_ker_ck", |p| &p.usart1_ker_ck),
];

/// A clock of `hz` hertz.
#[must_use]
pub(crate) fn hz(hz: u64) -> Option<Freq> {
    let freq = Freq::hz(hz).ok();
    assert!(freq.is_some(), "{hz} Hz is not a valid frequency");
    freq
}

/// The reset clock of the tree: MSIS at 4 MHz.
#[must_use]
pub(crate) fn mhz4() -> Option<Freq> {
    hz(4_000_000)
}

/// The time `n` cycles of `hc` after zero.
#[must_use]
pub(crate) const fn hc(n: u64) -> Instant {
    Instant::from_ps(n * HC_PS)
}

/// `t` plus `n` cycles of `hc`.
#[must_use]
pub(crate) const fn plus_hc(t: Instant, n: u64) -> Instant {
    Instant::from_ps(t.as_ps() + n * HC_PS)
}

/// The RCC under test and the requirement the test checks (named in every failure message).
pub(crate) struct Fx {
    /// The harness around the model.
    pub(crate) h: Harness,
    /// The port handles of the model.
    pub(crate) ports: Ports,
    id: &'static str,
}

impl Fx {
    /// `poweron()`: a fresh model at t = 0; `id` names the requirement(s) of the test.
    #[must_use]
    pub(crate) fn new(id: &'static str) -> Self {
        let rcc = Rcc::default();
        let ports = Ports::of(&rcc);
        let Ok(h) = Harness::of(rcc) else {
            panic!("{id}: the harness builds")
        };
        Self { h, ports, id }
    }

    /// A write of `size` by privileged software.
    #[track_caller]
    fn write(&mut self, offset: u32, size: Size, value: u32) {
        self.h
            .access(Request::write(offset, value).with_size(size, size.lanes_at(offset)))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: {size:?} write {offset:#x} failed: {e:?}", self.id));
    }

    /// A read of `size` by privileged software.
    #[track_caller]
    fn read(&mut self, offset: u32, size: Size) -> u32 {
        self.h
            .access(Request::read(offset).with_size(size, size.lanes_at(offset)))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: {size:?} read {offset:#x} failed: {e:?}", self.id))
    }

    /// Word write by privileged software.
    #[track_caller]
    pub(crate) fn w(&mut self, offset: u32, value: u32) {
        self.write(offset, Size::Word, value);
    }

    /// Word read by privileged software.
    #[track_caller]
    pub(crate) fn r(&mut self, offset: u32) -> u32 {
        self.read(offset, Size::Word)
    }

    /// Byte write.
    #[track_caller]
    pub(crate) fn w8(&mut self, offset: u32, value: u32) {
        self.write(offset, Size::Byte, value);
    }

    /// Half-word write.
    #[track_caller]
    pub(crate) fn w16(&mut self, offset: u32, value: u32) {
        self.write(offset, Size::Half, value);
    }

    /// Byte read.
    #[track_caller]
    pub(crate) fn r8(&mut self, offset: u32) -> u32 {
        self.read(offset, Size::Byte)
    }

    /// Half-word read.
    #[track_caller]
    pub(crate) fn r16(&mut self, offset: u32) -> u32 {
        self.read(offset, Size::Half)
    }

    /// Asserts that the word at `offset` reads `want`.
    #[track_caller]
    pub(crate) fn is(&mut self, offset: u32, want: u32) {
        let got = self.r(offset);
        assert_eq!(
            got,
            want,
            "{}: read {offset:#x}: expected {want:#010x}, got {got:#010x} (t = {} ps)",
            self.id,
            self.h.now().as_ps()
        );
    }

    /// Asserts that the word at `offset` reads `want` under `mask`.
    #[track_caller]
    pub(crate) fn is_masked(&mut self, offset: u32, mask: u32, want: u32) {
        let got = self.r(offset) & mask;
        assert_eq!(
            got, want,
            "{}: read {offset:#x} & {mask:#010x}: expected {want:#010x}, got {got:#010x}",
            self.id
        );
    }

    /// `adv(n)`: advances by `n` cycles of `hc`.
    pub(crate) fn adv(&mut self, n: u64) {
        self.h.advance(SimDuration::from_ps(n * HC_PS));
    }

    /// `sysreset()`: the `reset` input asserted for one `hc`, then released.
    pub(crate) fn sysreset(&mut self) {
        self.h.drive(&self.ports.reset, Reset::Asserted);
        self.adv(1);
        self.h.drive(&self.ports.reset, Reset::Released);
    }

    /// The value of clock output `line` at time `t`: the last change at or before `t` (off before the first).
    #[must_use]
    pub(crate) fn at(&self, line: Line, t: Instant) -> Option<Freq> {
        let history = self.h.history(line(&self.ports));
        history
            .iter()
            .rev()
            .find(|(time, _)| *time <= t)
            .and_then(|(_, clock)| *clock)
    }

    /// Asserts `f(line)@t == want`.
    #[track_caller]
    pub(crate) fn line_is(&self, name: &str, line: Line, t: Instant, want: Option<Freq>) {
        let got = self.at(line, t);
        assert_eq!(
            got,
            want,
            "{}: f({name}) at {} ps: expected {want:?}, got {got:?}",
            self.id,
            t.as_ps()
        );
    }

    /// The changes of clock output `line` at or after `t`.
    #[must_use]
    pub(crate) fn changes_from(&self, line: Line, t: Instant) -> Vec<(Instant, Option<Freq>)> {
        let history = self.h.history(line(&self.ports));
        history.into_iter().filter(|(time, _)| *time >= t).collect()
    }
}
