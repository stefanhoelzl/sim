//! Fixture of the GPIO L3 tests (crates/sim-periph-stm32/spec/gpio/tests.md "Fixture"): a fresh port at t = 0 in a
//! `Harness`, its clock input at 4 MHz (`c` = 250 ns), `reset` released, TZEN = 0, 32-bit and sub-word accesses
//! at the port base. [`Fx::with`] takes handles of the port before the build, such as its pin pairs, on whose wires
//! the test core is then a party (`ext(y, d)`).

use sim_machine::{Harness, TestPort};
use sim_periph::access::{NeutralAttrs, Request};
use sim_periph::{Freq, InputHandle, Reset, SimDuration, Size};
use sim_periph_stm32::gpio::{Gpio, Port};
use sim_periph_stm32::regs::gpio::GpioInstance;

/// One cycle of the port clock (4 MHz) in picoseconds.
const C_PS: u64 = 250_000;

/// Who makes an access: the test core's port that issues it and its attributes.
#[derive(Clone, Copy)]
pub(crate) struct By {
    port: TestPort,
    attrs: NeutralAttrs,
}

/// Unprivileged software.
pub(crate) const UNPRIVILEGED: By = By {
    port: TestPort::P0,
    attrs: NeutralAttrs::UNPRIVILEGED,
};

/// A bus master other than the CPU (GPDMA1), privileged: the test core's port 1, whose requests reach the model
/// with another master than the CPU's port 0.
pub(crate) const DMA_MASTER: By = By {
    port: TestPort::P1,
    attrs: NeutralAttrs::PRIVILEGED,
};

/// The port under test and the requirement the test checks (named in every failure message).
pub(crate) struct Fx {
    /// The harness around the model.
    pub(crate) h: Harness,
    /// The port's reset input.
    pub(crate) reset: InputHandle<Gpio, Reset>,
    id: &'static str,
}

/// The port of instance `instance`.
const fn port_of(instance: GpioInstance) -> Port {
    match instance {
        GpioInstance::Gpioa => Port::A,
        GpioInstance::Gpiob => Port::B,
        GpioInstance::Gpioc => Port::C,
        GpioInstance::Gpiod => Port::D,
        GpioInstance::Gpioe => Port::E,
        GpioInstance::Gpiof => Port::F,
        GpioInstance::Gpiog => Port::G,
        GpioInstance::Gpioh => Port::H,
        GpioInstance::Gpioi => Port::I,
    }
}

impl Fx {
    /// `poweron(p)`: a fresh port at t = 0 with its clock at 4 MHz.
    #[must_use]
    pub(crate) fn new(id: &'static str, port: GpioInstance) -> Self {
        Self::with(id, port, |_| ()).0
    }

    /// `poweron(p)`, with what `take` takes of the port's description before the build (its handles).
    pub(crate) fn with<T>(
        id: &'static str,
        port: GpioInstance,
        take: impl FnOnce(&Gpio) -> T,
    ) -> (Self, T) {
        let gpio = Gpio::of(port_of(port)).build();
        let (clock, reset, taken) = (gpio.clock(), gpio.reset(), take(&gpio));
        let Ok(mut h) = Harness::of(gpio) else {
            panic!("{id}: the harness builds")
        };
        h.clock(&clock, Freq::hz(4_000_000).ok());
        (Self { h, reset, id }, taken)
    }

    /// Word write by privileged software.
    #[track_caller]
    pub(crate) fn w(&mut self, offset: u32, value: u32) {
        self.h
            .access(Request::write(offset, value))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: write {offset:#x} failed: {e:?}", self.id));
    }

    /// Word read by privileged software.
    #[track_caller]
    pub(crate) fn r(&mut self, offset: u32) -> u32 {
        self.h
            .access(Request::read(offset))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: read {offset:#x} failed: {e:?}", self.id))
    }

    /// Byte write.
    #[track_caller]
    pub(crate) fn w8(&mut self, offset: u32, value: u32) {
        self.h
            .access(
                Request::write(offset, value).with_size(Size::Byte, Size::Byte.lanes_at(offset)),
            )
            .into_result()
            .unwrap_or_else(|e| panic!("{}: byte write {offset:#x} failed: {e:?}", self.id));
    }

    /// Half-word write.
    #[track_caller]
    pub(crate) fn w16(&mut self, offset: u32, value: u32) {
        self.h
            .access(
                Request::write(offset, value).with_size(Size::Half, Size::Half.lanes_at(offset)),
            )
            .into_result()
            .unwrap_or_else(|e| panic!("{}: half-word write {offset:#x} failed: {e:?}", self.id));
    }

    /// Byte read.
    #[track_caller]
    pub(crate) fn r8(&mut self, offset: u32) -> u32 {
        self.h
            .access(Request::read(offset).with_size(Size::Byte, Size::Byte.lanes_at(offset)))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: byte read {offset:#x} failed: {e:?}", self.id))
    }

    /// Half-word read.
    #[track_caller]
    pub(crate) fn r16(&mut self, offset: u32) -> u32 {
        self.h
            .access(Request::read(offset).with_size(Size::Half, Size::Half.lanes_at(offset)))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: half-word read {offset:#x} failed: {e:?}", self.id))
    }

    /// Word write made by `by`.
    #[track_caller]
    pub(crate) fn w_as(&mut self, offset: u32, value: u32, by: By) {
        self.h
            .on(by.port)
            .access(Request::write(offset, value).with_attrs(by.attrs))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: write {offset:#x} failed: {e:?}", self.id));
    }

    /// Word read made by `by`.
    #[track_caller]
    pub(crate) fn r_as(&mut self, offset: u32, by: By) -> u32 {
        self.h
            .on(by.port)
            .access(Request::read(offset).with_attrs(by.attrs))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: read {offset:#x} failed: {e:?}", self.id))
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

    /// `adv(n)`: advances by `n` cycles of the port clock.
    pub(crate) fn adv(&mut self, n: u64) {
        self.h.advance(SimDuration::from_ps(n * C_PS));
    }

    /// `sysreset()`: the `reset` input asserted for one cycle, then released.
    pub(crate) fn sysreset(&mut self) {
        self.h.drive(&self.reset, Reset::Asserted);
        self.adv(1);
        self.h.drive(&self.reset, Reset::Released);
    }
}
