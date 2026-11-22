//! Fixture of the USART L3 tests (crates/sim-periph-stm32/spec/usart/tests.md "Fixture"): a fresh model in a `Harness` with
//! `kernel_clock` driven at 16 MHz from t = 0 (PRESC = 0: kc = 62.5 ns), time in kc, 32-bit
//! accesses by privileged software (`w`/`r`) and by GPDMA1 (`wd`/`rd`), the line interface of uart.md (`rx`, `cut`,
//! `tx()`), the interrupt line, the DMA requests as GPDMA1 takes them, and the warnings. Every access is made on a kc
//! boundary, so "next kc" is `t_w` + 1 kc.

use crate::regs::{BRR, CR1, CR2, CR3, ISR, UE};
use sim_iface::{
    BitTime, BusDrive, DmaRequest, Format, Level as LineLevel, Parity, StopBits, Symbol, Truncated,
    UartDrive, UartRx,
};
use sim_machine::{Harness, Partner, TestPort};
use sim_periph::access::Request;
use sim_periph::model::Requester;
use sim_periph::{Clock, Freq, InputHandle, Instant, Level, OutputHandle, Reset, Stream};
use sim_periph_stm32::regs::usart_v4::UsartInstance;
use sim_periph_stm32::usart::Usart;

/// One kc at 16 MHz with PRESC = 0, in picoseconds.
pub(crate) const KC_PS: u64 = 62_500;

/// `ready` = t0 + 1760 kc: after the idle frame of USART-039-te-idle-frame (t0 + 1 .. t0 + 1601).
pub(crate) const READY: u64 = 1760;

/// The time `kc` cycles of kc after zero.
#[must_use]
pub(crate) const fn t(kc: u64) -> Instant {
    Instant::from_ps(kc * KC_PS)
}

/// `hz` hertz.
#[must_use]
pub(crate) fn hz(hz: u64) -> Freq {
    let Ok(freq) = Freq::hz(hz) else {
        panic!("{hz} Hz is not a valid frequency")
    };
    freq
}

/// The fixture's kernel clock, 16 MHz.
#[must_use]
pub(crate) fn mhz16() -> Freq {
    hz(16_000_000)
}

/// A bit time of `kc` cycles of the 16 MHz kernel clock.
#[must_use]
pub(crate) fn bt(kc: u32) -> BitTime {
    let Some(cycles) = std::num::NonZeroU32::new(kc) else {
        panic!("a bit time of 0 kc")
    };
    let Ok(bit_time) = BitTime::of_clock(mhz16(), cycles) else {
        panic!("{kc} kc of 16 MHz is not a bit time")
    };
    bit_time
}

/// `fmt` with `data_bits`, `parity` and `stop` (bit time 10 µs = 160 kc).
#[must_use]
pub(crate) fn format(data_bits: u8, parity: Parity, stop: StopBits) -> Format {
    Format {
        bit_time: bt(160),
        data_bits,
        parity,
        stop,
    }
}

/// `fmt` = `Format { bit_time: 10 µs, data_bits: 8, parity: None, stop: One }`.
#[must_use]
pub(crate) fn fmt() -> Format {
    format(8, Parity::None, StopBits::One)
}

/// `ch(data, parity_bit, stop_ok, format)`: a `Symbol::Char` exactly as given.
#[must_use]
pub(crate) fn chr(data: u16, parity_bit: Option<bool>, stop_ok: bool, format: Format) -> Symbol {
    Symbol::Char {
        data,
        parity_bit,
        stop_ok,
        format,
    }
}

/// `ch(data)`: 8N1 at 10 µs, intact stop bit.
#[must_use]
pub(crate) fn ch(data: u16) -> Symbol {
    chr(data, None, true, fmt())
}

/// A break of `bits` bit times of 10 µs.
#[must_use]
pub(crate) fn brk(bits: u32) -> Symbol {
    Symbol::Break {
        bits,
        bit_time: bt(160),
    }
}

/// `t` in kc when it is on a kc boundary, else in picoseconds (for messages).
fn show(t: Instant) -> String {
    let ps = t.as_ps();
    if ps.is_multiple_of(KC_PS) {
        format!("{} kc", ps / KC_PS)
    } else {
        format!("{ps} ps")
    }
}

/// The USART under test and the requirement the test checks (named in every failure message).
pub(crate) struct Fx {
    /// The harness around the model.
    pub(crate) h: Harness,
    kernel_clock: InputHandle<Usart, Clock>,
    reset: InputHandle<Usart, Reset>,
    rx: InputHandle<Usart, Stream<UartRx>>,
    tx: OutputHandle<Usart, Stream<UartDrive>>,
    irq: OutputHandle<Usart, Level>,
    /// The GPDMA1 end of the transmit DMA request: the request it takes.
    dma_tx: Partner<Usart, Requester<DmaRequest>>,
    /// The GPDMA1 end of the receive DMA request.
    dma_rx: Partner<Usart, Requester<DmaRequest>>,
    id: &'static str,
}

impl Fx {
    /// USART1, `kernel_clock` at 16 MHz from t = 0; `id` names the requirement(s) of the test.
    #[must_use]
    pub(crate) fn new(id: &'static str) -> Self {
        Self::of(id, UsartInstance::Usart1)
    }

    /// Instance `inst`, `kernel_clock` at 16 MHz from t = 0.
    #[must_use]
    pub(crate) fn of(id: &'static str, inst: UsartInstance) -> Self {
        Self::clocked(id, inst, Some(mhz16()))
    }

    /// Instance `inst` with `kernel_clock` driven to `clock` at t = 0.
    #[must_use]
    pub(crate) fn clocked(
        id: &'static str,
        inst: UsartInstance,
        clock: impl Into<Option<Freq>>,
    ) -> Self {
        let mut fx = Self::unclocked(id, inst);
        fx.kernel_clock(clock);
        fx
    }

    /// Instance `inst` with `kernel_clock` never driven (off), errata parameters at their default (rev U):
    /// `Usart::usart()` for USART1..3, `Usart::uart()` for UART4/5.
    #[must_use]
    pub(crate) fn unclocked(id: &'static str, inst: UsartInstance) -> Self {
        let usart = match inst {
            UsartInstance::Usart1 | UsartInstance::Usart2 | UsartInstance::Usart3 => {
                Usart::usart().build()
            }
            UsartInstance::Uart4 | UsartInstance::Uart5 => Usart::uart().build(),
        };
        Self::built(id, usart)
    }

    /// The description `usart` (for example with an erratum parameter `Absent`), `kernel_clock` at 16 MHz from t = 0.
    #[must_use]
    pub(crate) fn described(id: &'static str, usart: Usart) -> Self {
        let mut fx = Self::built(id, usart);
        fx.kernel_clock(Some(mhz16()));
        fx
    }

    /// `usart` in a harness.
    fn built(id: &'static str, usart: Usart) -> Self {
        let (kernel_clock, reset) = (usart.kernel_clock(), usart.reset());
        let (rx, tx, irq) = (usart.rx(), usart.tx(), usart.irq());
        let (dma_tx, dma_rx) = (usart.dma_tx(), usart.dma_rx());
        let Ok(h) = Harness::of(usart) else {
            panic!("{id}: the harness builds")
        };
        let (dma_tx, dma_rx) = (h.partner(&dma_tx), h.partner(&dma_rx));
        Self {
            h,
            kernel_clock,
            reset,
            rx,
            tx,
            irq,
            dma_tx,
            dma_rx,
            id,
        }
    }

    /// The requirement(s) of the test.
    #[must_use]
    pub(crate) const fn id(&self) -> &'static str {
        self.id
    }

    // ---- time ------------------------------------------------------------------------------------------------

    /// The current time in kc (it is always on a kc boundary in these tests).
    #[must_use]
    pub(crate) fn now(&self) -> u64 {
        self.h.now().as_ps() / KC_PS
    }

    /// Advances to `kc`.
    #[track_caller]
    pub(crate) fn at(&mut self, kc: u64) {
        self.at_time(t(kc));
    }

    /// Advances to `time` (a test never goes back: that would observe the wrong instant).
    #[track_caller]
    pub(crate) fn at_time(&mut self, time: Instant) {
        assert!(
            time >= self.h.now(),
            "{}: test bug: advance to {} from {}",
            self.id,
            show(time),
            show(self.h.now())
        );
        self.h.advance_to(time);
    }

    /// `adv(n)`: advances by `n` kc.
    pub(crate) fn adv(&mut self, n: u64) {
        let now = self.now();
        self.at(now + n);
    }

    // ---- bus -------------------------------------------------------------------------------------------------

    /// Word write by privileged software.
    #[track_caller]
    pub(crate) fn w(&mut self, offset: u32, value: u32) {
        self.wa(offset, value, TestPort::P0);
    }

    /// Word read by privileged software.
    #[track_caller]
    pub(crate) fn r(&mut self, offset: u32) -> u32 {
        self.ra(offset, TestPort::P0)
    }

    /// `wd`: word write by GPDMA1.
    #[track_caller]
    pub(crate) fn wd(&mut self, offset: u32, value: u32) {
        self.wa(offset, value, dma());
    }

    /// `rd`: word read by GPDMA1.
    #[track_caller]
    pub(crate) fn rd(&mut self, offset: u32) -> u32 {
        self.ra(offset, dma())
    }

    #[track_caller]
    fn wa(&mut self, offset: u32, value: u32, port: TestPort) {
        let id = self.id;
        self.h
            .on(port)
            .access(Request::write(offset, value))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
    }

    #[track_caller]
    fn ra(&mut self, offset: u32, port: TestPort) -> u32 {
        let id = self.id;
        self.h
            .on(port)
            .access(Request::read(offset))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: read {offset:#x} failed: {e:?}"))
    }

    /// Writes `value` to `offset` and reads `then` in the same instant ("in the write instant").
    #[track_caller]
    pub(crate) fn w_then(&mut self, offset: u32, value: u32, then: u32) -> u32 {
        self.wa_then(offset, value, TestPort::P0, then)
    }

    /// `wd` to `offset` and a read of `then` in the same instant.
    #[track_caller]
    pub(crate) fn wd_then(&mut self, offset: u32, value: u32, then: u32) -> u32 {
        self.wa_then(offset, value, dma(), then)
    }

    #[track_caller]
    fn wa_then(&mut self, offset: u32, value: u32, port: TestPort, then: u32) -> u32 {
        let id = self.id;
        let replies = self.h.same_instant(|s| {
            s.on(port).access(Request::write(offset, value));
            s.access(Request::read(then));
        });
        replies[0]
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
        replies[1]
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: read {then:#x} failed: {e:?}"))
    }

    /// Reads `offset`, then `then`, in the same instant ("in the read instant"): (first, second).
    #[track_caller]
    pub(crate) fn r_then(&mut self, offset: u32, then: u32) -> (u32, u32) {
        let id = self.id;
        let replies = self.h.same_instant(|s| {
            s.access(Request::read(offset));
            s.access(Request::read(then));
        });
        let first = replies[0]
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: read {offset:#x} failed: {e:?}"));
        let second = replies[1]
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: read {then:#x} failed: {e:?}"));
        (first, second)
    }

    // ---- configuration ---------------------------------------------------------------------------------------

    /// With UE = 0: BRR = `brr`, CR2 = `cr2`, CR3 = `cr3`.
    #[track_caller]
    pub(crate) fn cfg(&mut self, brr: u32, cr2: u32, cr3: u32) {
        self.w(BRR, brr);
        self.w(CR2, cr2);
        self.w(CR3, cr3);
    }

    /// `setup(bits)`: with UE = 0 BRR = 0x00A0, CR2 = 0, CR3 = 0, then CR1 = `bits` | UE. Returns t0 (kc).
    #[track_caller]
    pub(crate) fn setup(&mut self, bits: u32) -> u64 {
        self.setup_with(0, 0, bits)
    }

    /// `setup(bits)` with CR2 = `cr2` and CR3 = `cr3`. Returns t0 (kc).
    #[track_caller]
    pub(crate) fn setup_with(&mut self, cr2: u32, cr3: u32, bits: u32) -> u64 {
        self.cfg(0x00A0, cr2, cr3);
        let t0 = self.now();
        self.w(CR1, bits | UE);
        t0
    }

    // ---- observation -----------------------------------------------------------------------------------------

    /// `tx()`: everything the USART put on `tx`, with its time.
    #[must_use]
    pub(crate) fn tx(&self) -> Vec<(Instant, UartDrive)> {
        self.h.history(&self.tx)
    }

    /// The `Start`s of `tx()` (time, symbol).
    #[must_use]
    pub(crate) fn starts(&self) -> Vec<(Instant, Symbol)> {
        let starts = self
            .tx()
            .into_iter()
            .filter_map(|(time, drive)| match drive {
                BusDrive::Start(symbol) => Some((time, symbol)),
                _ => None,
            });
        starts.collect()
    }

    /// The times of the `Abort`s of `tx()`.
    #[must_use]
    pub(crate) fn aborts(&self) -> Vec<Instant> {
        let aborts = self
            .tx()
            .into_iter()
            .filter_map(|(time, drive)| match drive {
                BusDrive::Abort => Some(time),
                _ => None,
            });
        aborts.collect()
    }

    /// The data of every `Start` so far (`u16::MAX` for a break).
    #[must_use]
    pub(crate) fn data_sent(&self) -> Vec<u16> {
        let data = self.starts().into_iter().map(|(_, s)| match s {
            Symbol::Char { data, .. } => data,
            Symbol::Break { .. } => u16::MAX,
        });
        data.collect()
    }

    /// The `n`-th `Start` (from 1): (time, symbol).
    #[track_caller]
    #[must_use]
    pub(crate) fn start(&self, n: usize) -> (Instant, Symbol) {
        let starts = self.starts();
        let Some(start) = n.checked_sub(1).and_then(|i| starts.get(i)) else {
            panic!(
                "{}: no Start #{n} on tx by {}{}",
                self.id,
                show(self.h.now()),
                self.ctx()
            )
        };
        *start
    }

    /// `t_S` of the `n`-th `Start`, in kc.
    #[track_caller]
    #[must_use]
    pub(crate) fn t_s(&self, n: usize) -> u64 {
        let (time, _) = self.start(n);
        assert_eq!(
            time.as_ps() % KC_PS,
            0,
            "{}: Start #{n} at {} is not on a kc boundary{}",
            self.id,
            show(time),
            self.ctx()
        );
        time.as_ps() / KC_PS
    }

    /// Asserts `tx()` == `want` (times in kc).
    #[track_caller]
    pub(crate) fn tx_is(&self, want: &[(u64, UartDrive)]) {
        let want: Vec<(Instant, UartDrive)> = want.iter().map(|&(kc, d)| (t(kc), d)).collect();
        let got = self.tx();
        assert_eq!(
            got,
            want,
            "{}: tx() at {}{}",
            self.id,
            show(self.h.now()),
            self.ctx()
        );
    }

    /// Asserts that the `n`-th `Start` is `want` at `kc`.
    #[track_caller]
    pub(crate) fn start_is(&self, n: usize, kc: u64, want: Symbol) {
        let got = self.start(n);
        assert_eq!(got, (t(kc), want), "{}: Start #{n}{}", self.id, self.ctx());
    }

    /// Asserts that the `n`-th `Start` carries `want` (at any time).
    #[track_caller]
    pub(crate) fn symbol_is(&self, n: usize, want: Symbol) {
        let (_, got) = self.start(n);
        assert_eq!(got, want, "{}: symbol of Start #{n}{}", self.id, self.ctx());
    }

    /// The number of trace warnings raised so far.
    #[must_use]
    pub(crate) fn nwarn(&self) -> usize {
        self.h.warnings().len()
    }

    /// Asserts that `n` warnings were raised since `before` (a `nwarn()` value).
    #[track_caller]
    pub(crate) fn new_warnings(&self, before: usize, n: usize, what: &str) {
        let got = self.nwarn() - before;
        assert_eq!(
            got,
            n,
            "{}: new warnings after {what}{}",
            self.id,
            self.ctx()
        );
    }

    /// Asserts that the state output `name`, `got` now, == `want`.
    #[track_caller]
    fn level_is(&self, name: &str, got: bool, want: bool) {
        assert_eq!(
            got,
            want,
            "{}: {name} at {}{}",
            self.id,
            show(self.h.now()),
            self.ctx()
        );
    }

    /// Asserts `irq` == `want` now.
    #[track_caller]
    pub(crate) fn irq_is(&self, want: bool) {
        self.level_is("irq", self.h.output(&self.irq).is_high(), want);
    }

    /// Asserts the transmit DMA request (`dma_tx`, as GPDMA1 takes it) == `want` now.
    #[track_caller]
    pub(crate) fn tx_dma_is(&self, want: bool) {
        let got = self.h.output(self.dma_tx.input()).is_requested();
        self.level_is("dma_tx", got, want);
    }

    /// Asserts the receive DMA request (`dma_rx`, as GPDMA1 takes it) == `want` now.
    #[track_caller]
    pub(crate) fn rx_dma_is(&self, want: bool) {
        let got = self.h.output(self.dma_rx.input()).is_requested();
        self.level_is("dma_rx", got, want);
    }

    /// Asserts the word at `offset` reads `want` now.
    #[track_caller]
    pub(crate) fn is(&mut self, offset: u32, want: u32) {
        let got = self.r(offset);
        self.value_is(&format!("read {offset:#04x}"), got, want);
    }

    /// Asserts `got` == `want` for a value read at the current time.
    #[track_caller]
    pub(crate) fn value_is(&self, what: &str, got: u32, want: u32) {
        assert_eq!(
            got,
            want,
            "{}: {what} at {}: expected {want:#010x}, got {got:#010x}{}",
            self.id,
            show(self.h.now()),
            self.ctx()
        );
    }

    /// Asserts ISR bit `bit` (`name`) == `want` now.
    #[track_caller]
    pub(crate) fn flag(&mut self, name: &str, bit: u32, want: bool) {
        let isr = self.r(ISR);
        self.bit_is(name, isr, bit, want);
    }

    /// Asserts bit `bit` (`name`) of the ISR value `isr` == `want`.
    #[track_caller]
    pub(crate) fn bit_is(&self, name: &str, isr: u32, bit: u32, want: bool) {
        let got = isr >> bit & 1 == 1;
        assert_eq!(
            got,
            want,
            "{}: ISR.{name} at {} (ISR = {isr:#010x}){}",
            self.id,
            show(self.h.now()),
            self.ctx()
        );
    }

    /// Advances to `kc` and asserts ISR bit `bit` (`name`) == `want` there.
    #[track_caller]
    pub(crate) fn flag_at(&mut self, name: &str, bit: u32, kc: u64, want: bool) {
        self.at(kc);
        self.flag(name, bit, want);
    }

    /// `tx()` and the last warnings, for failure messages.
    fn ctx(&self) -> String {
        let tx: Vec<String> = self
            .tx()
            .iter()
            .map(|(time, drive)| format!("{} {drive:?}", show(*time)))
            .collect();
        let warnings = self.h.warnings();
        let last = &warnings[warnings.len().saturating_sub(3)..];
        format!("\n  tx() = {tx:#?}\n  last warnings = {last:?}")
    }

    // ---- inputs ----------------------------------------------------------------------------------------------

    /// `rx(t_r, symbol)`: the start edge at `t_r` (kc), the symbol pushed on `rx` ½ of its bit time later (its
    /// start-bit middle); the USART takes it 1 ps after the push.
    pub(crate) fn rx(&mut self, t_r: u64, symbol: Symbol) {
        let bit_time = match symbol {
            Symbol::Char { format, .. } => format.bit_time,
            Symbol::Break { bit_time, .. } => bit_time,
        };
        let half = std::num::NonZeroU64::MIN.saturating_add(1);
        let Some(middle) = bit_time.at_fraction(t(t_r), 0, 1, half) else {
            panic!("the start-bit middle after {t_r} kc is past the time range")
        };
        self.at_time(middle);
        self.h.push(&self.rx, UartRx::Symbol(symbol));
    }

    /// Receives `data` (8N1) back to back from `t_r` (one frame of 1600 kc each); the time is then at the last
    /// character's RXNE instant (+ 1540 kc). Returns the start of the frame after the last one.
    pub(crate) fn rx_frames(&mut self, t_r: u64, data: &[u16]) -> u64 {
        let mut next = t_r;
        for &d in data {
            self.rx(next, ch(d));
            next += 1600;
        }
        self.at(next - 60);
        next
    }

    /// `cut(t, bits_sent, line)`: `Truncated { bits_sent, line }` pushed on `rx` at `kc`; the USART takes it 1 ps
    /// later.
    pub(crate) fn cut(&mut self, kc: u64, bits_sent: u32, line: LineLevel) {
        self.at(kc);
        let cut = Truncated { bits_sent, line };
        self.h.push(&self.rx, UartRx::Truncated(cut));
    }

    /// Drives the `reset` input to `value` now.
    pub(crate) fn reset(&mut self, value: Reset) {
        self.h.drive(&self.reset, value);
    }

    /// Drives `kernel_clock` to `clock` now.
    pub(crate) fn kernel_clock(&mut self, clock: impl Into<Option<Freq>>) {
        self.h.clock(&self.kernel_clock, clock);
    }
}

/// The port of a GPDMA1 access (privileged, the test core's port 1, whose requests reach the model with another
/// master than the CPU's port 0; the model treats it like a CPU access, USART-089-dma-access-flags).
const fn dma() -> TestPort {
    TestPort::P1
}
