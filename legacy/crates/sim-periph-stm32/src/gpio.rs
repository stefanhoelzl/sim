//! The GPIO model, [`gpio`]: its `#[model]` module sits inline in this file, which the crate root loads.

/// The STM32U585 GPIO port model (crates/sim-periph-stm32/spec/gpio/spec.md, decisions.md).
///
/// Register storage, field modes, the pins of port I (8, `pins = Eight`) and the reset values of each port (`port`)
/// come from the generated register list (`regs/gpio.overrides.toml`). The model adds the register behavior:
/// `BSRR` and `BRR` act on `ODR`, `SECCFGR` is RAZ/WI while TZEN = 0, and the port's reset input restores the
/// power-on state.
///
/// Ports: `clock` is the port's AHB2 clock line (RCC `gpioa_hclk` for GPIOA), also its bus clock (while it is off
/// the registers read 0 and ignore writes, RCC-054-board-clock-wiring), polled; `reset` the port's reset input
/// (v1: the system reset line), sampled on the root clock with `k = 1` (spec.md "Ports"); `pin` the pin pairs
/// (docs/reference/interfaces/pin.md "GPIO input: a polled read"): the input half is the pin's resolved level,
/// polled, which `IDR` reads (GPIO-046-idr-pin-level, GPIO-047-idr-sampling-delay); the output half `pin(n)` is what
/// the port drives (GPIO-041-push-pull-drive..GPIO-045-pull-drive, GPIO-048-idr-idle-value), a timeline of `Drive`:
/// a register write that changes a drive records the instant of the next port-clock edge, as the clock runs at the
/// write (GPIO-042-drive-timing), and the drive steps there.
#[sim_regs_macro::model(regs = crate::gpio_regs)]
pub mod gpio {
    use serde::{Deserialize, Serialize};
    use sim_iface::{DigitalLevel, Drive, Level};
    use sim_periph::model::Effects;
    use sim_periph::time::{Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{
        Clock, Each, FieldWrite, Instant, Pin, Polled, PortNumber, Reset, Sampled, State,
    };
    use sim_regs_macro::ModelWarning;

    /// A pin of the port, numbered as in the manual: 0 to 15 (port I: 0 to 7).
    pub type PinNumber = PortNumber<0, 15>;

    /// The port: A to I. The ports differ in the reset values of `MODER`, `OSPEEDR` and `PUPDR`
    /// (GPIO-010-moder-reset..GPIO-013-pupdr-reset).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Port {
        /// GPIOA.
        A,
        /// GPIOB.
        B,
        /// GPIOC.
        C,
        /// GPIOD.
        D,
        /// GPIOE.
        E,
        /// GPIOF.
        F,
        /// GPIOG.
        G,
        /// GPIOH.
        H,
        /// GPIOI.
        I,
    }

    /// The pins a port has: 16, or 8 for port I, whose fields of pins 8 to 15 don't exist (D-GPIO-3).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Pins {
        /// Pins 0 to 15.
        Sixteen,
        /// Pins 0 to 7 (port I).
        Eight,
    }

    /// The warnings of the GPIO port: an `IDR` read of a pin whose wire is not clean, per pin and kind; the read
    /// returns the last clean level (GPIO-046-idr-pin-level).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum GpioWarning {
        /// An `IDR` read: pin 0 floating.
        Pin0Floating,
        /// An `IDR` read: pin 1 floating.
        Pin1Floating,
        /// An `IDR` read: pin 2 floating.
        Pin2Floating,
        /// An `IDR` read: pin 3 floating.
        Pin3Floating,
        /// An `IDR` read: pin 4 floating.
        Pin4Floating,
        /// An `IDR` read: pin 5 floating.
        Pin5Floating,
        /// An `IDR` read: pin 6 floating.
        Pin6Floating,
        /// An `IDR` read: pin 7 floating.
        Pin7Floating,
        /// An `IDR` read: pin 8 floating.
        Pin8Floating,
        /// An `IDR` read: pin 9 floating.
        Pin9Floating,
        /// An `IDR` read: pin 10 floating.
        Pin10Floating,
        /// An `IDR` read: pin 11 floating.
        Pin11Floating,
        /// An `IDR` read: pin 12 floating.
        Pin12Floating,
        /// An `IDR` read: pin 13 floating.
        Pin13Floating,
        /// An `IDR` read: pin 14 floating.
        Pin14Floating,
        /// An `IDR` read: pin 15 floating.
        Pin15Floating,
        /// An `IDR` read: pin 0 undefined.
        Pin0Undefined,
        /// An `IDR` read: pin 1 undefined.
        Pin1Undefined,
        /// An `IDR` read: pin 2 undefined.
        Pin2Undefined,
        /// An `IDR` read: pin 3 undefined.
        Pin3Undefined,
        /// An `IDR` read: pin 4 undefined.
        Pin4Undefined,
        /// An `IDR` read: pin 5 undefined.
        Pin5Undefined,
        /// An `IDR` read: pin 6 undefined.
        Pin6Undefined,
        /// An `IDR` read: pin 7 undefined.
        Pin7Undefined,
        /// An `IDR` read: pin 8 undefined.
        Pin8Undefined,
        /// An `IDR` read: pin 9 undefined.
        Pin9Undefined,
        /// An `IDR` read: pin 10 undefined.
        Pin10Undefined,
        /// An `IDR` read: pin 11 undefined.
        Pin11Undefined,
        /// An `IDR` read: pin 12 undefined.
        Pin12Undefined,
        /// An `IDR` read: pin 13 undefined.
        Pin13Undefined,
        /// An `IDR` read: pin 14 undefined.
        Pin14Undefined,
        /// An `IDR` read: pin 15 undefined.
        Pin15Undefined,
        /// An `IDR` read: pin 0 in contention.
        Pin0Contention,
        /// An `IDR` read: pin 1 in contention.
        Pin1Contention,
        /// An `IDR` read: pin 2 in contention.
        Pin2Contention,
        /// An `IDR` read: pin 3 in contention.
        Pin3Contention,
        /// An `IDR` read: pin 4 in contention.
        Pin4Contention,
        /// An `IDR` read: pin 5 in contention.
        Pin5Contention,
        /// An `IDR` read: pin 6 in contention.
        Pin6Contention,
        /// An `IDR` read: pin 7 in contention.
        Pin7Contention,
        /// An `IDR` read: pin 8 in contention.
        Pin8Contention,
        /// An `IDR` read: pin 9 in contention.
        Pin9Contention,
        /// An `IDR` read: pin 10 in contention.
        Pin10Contention,
        /// An `IDR` read: pin 11 in contention.
        Pin11Contention,
        /// An `IDR` read: pin 12 in contention.
        Pin12Contention,
        /// An `IDR` read: pin 13 in contention.
        Pin13Contention,
        /// An `IDR` read: pin 14 in contention.
        Pin14Contention,
        /// An `IDR` read: pin 15 in contention.
        Pin15Contention,
    }

    impl GpioWarning {
        /// The warning of a read of pin `n` whose wire resolves to `digital`; `None` for a clean wire.
        fn of(n: PinNumber, digital: DigitalLevel) -> Option<Self> {
            let kind = match digital {
                DigitalLevel::Clean(_) => return None,
                DigitalLevel::Floating { .. } => &FLOATING,
                DigitalLevel::Undefined { .. } => &UNDEFINED,
                DigitalLevel::Contention { .. } => &CONTENTION,
            };
            Some(kind[usize::from(n)])
        }
    }

    /// The warnings of a read of a pin whose wire is floating, by pin.
    const FLOATING: [GpioWarning; 16] = [
        GpioWarning::Pin0Floating,
        GpioWarning::Pin1Floating,
        GpioWarning::Pin2Floating,
        GpioWarning::Pin3Floating,
        GpioWarning::Pin4Floating,
        GpioWarning::Pin5Floating,
        GpioWarning::Pin6Floating,
        GpioWarning::Pin7Floating,
        GpioWarning::Pin8Floating,
        GpioWarning::Pin9Floating,
        GpioWarning::Pin10Floating,
        GpioWarning::Pin11Floating,
        GpioWarning::Pin12Floating,
        GpioWarning::Pin13Floating,
        GpioWarning::Pin14Floating,
        GpioWarning::Pin15Floating,
    ];

    /// The warnings of a read of a pin whose wire is undefined, by pin.
    const UNDEFINED: [GpioWarning; 16] = [
        GpioWarning::Pin0Undefined,
        GpioWarning::Pin1Undefined,
        GpioWarning::Pin2Undefined,
        GpioWarning::Pin3Undefined,
        GpioWarning::Pin4Undefined,
        GpioWarning::Pin5Undefined,
        GpioWarning::Pin6Undefined,
        GpioWarning::Pin7Undefined,
        GpioWarning::Pin8Undefined,
        GpioWarning::Pin9Undefined,
        GpioWarning::Pin10Undefined,
        GpioWarning::Pin11Undefined,
        GpioWarning::Pin12Undefined,
        GpioWarning::Pin13Undefined,
        GpioWarning::Pin14Undefined,
        GpioWarning::Pin15Undefined,
    ];

    /// The warnings of a read of a pin whose wire is in contention, by pin.
    const CONTENTION: [GpioWarning; 16] = [
        GpioWarning::Pin0Contention,
        GpioWarning::Pin1Contention,
        GpioWarning::Pin2Contention,
        GpioWarning::Pin3Contention,
        GpioWarning::Pin4Contention,
        GpioWarning::Pin5Contention,
        GpioWarning::Pin6Contention,
        GpioWarning::Pin7Contention,
        GpioWarning::Pin8Contention,
        GpioWarning::Pin9Contention,
        GpioWarning::Pin10Contention,
        GpioWarning::Pin11Contention,
        GpioWarning::Pin12Contention,
        GpioWarning::Pin13Contention,
        GpioWarning::Pin14Contention,
        GpioWarning::Pin15Contention,
    ];

    /// One GPIO port.
    pub struct Gpio {
        port: Port,
        /// The pins of the port, 16 unless set: port I has 8 pins, which [`Gpio::of`] sets for `Port::I`, so a
        /// builder for port I needs `.pins(Pins::Eight)`.
        #[default(Pins::Sixteen)]
        pins: Pins,
    }

    impl Gpio {
        /// The builder of port `port` with its pins: 8 for port I, 16 for the others.
        #[must_use]
        pub fn of(port: Port) -> GpioBuilder<Complete> {
            let pins = if port == Port::I {
                Pins::Eight
            } else {
                Pins::Sixteen
            };
            Self::builder().port(port).pins(pins)
        }
    }

    struct Model {
        /// The port's clock line (GPIO-006-clock-timing): the cycle base of the pin drive timing.
        pub clock: Polled<Clock>,
        /// The port's reset line (GPIO-015-reset-input).
        pub reset: Sampled<Reset>,
        /// The pads: the resolved level of each pin's wire, which `IDR` reads (GPIO-046-idr-pin-level).
        pub pin: Each<PinNumber, Pin<Polled<Level>>>,
        /// The last drive step of each pin, one cell per pin: [`Model::pin`] reads its own pin's alone, so a write
        /// that changes the drive of one pin leaves the outputs of the others green.
        step: Each<PinNumber, State<PinStep>>,
        /// The instant of the last register write that changed a drive.
        written: Stamp,
        /// The port-clock edge after the first such write of that instant, as the clock ran at the write
        /// (GPIO-042-drive-timing): the clock may gate off or change frequency afterwards, the lag stays (the pins
        /// keep their drive meanwhile).
        drive_at: Stamp,
    }

    impl Model {
        /// What the port drives on pin `n` (GPIO-041-push-pull-drive..GPIO-045-pull-drive, GPIO-048-idr-idle-value):
        /// the drive of the registers, from the port-clock edge after the write that changed it on
        /// (GPIO-042-drive-timing).
        #[must_use]
        pub fn pin(&self, n: PinNumber) -> impl Timeline<Value = Drive> {
            let (step, to) = (*self.step[n], self.target(n));
            match step.at {
                Some(at) if step.from != to => Step::now(step.from).then_at(at, to).right(),
                _ => Step::now(to).left(),
            }
        }

        /// The port's reset: every register returns to its reset value (GPIO-015-reset-input).
        ///
        /// [RM0456 r7 §13.3.6 p.626, §11.3.2 p.484]
        #[on(reset)]
        fn system_reset(&mut self) {
            if self.reset.is_asserted() {
                self.reset();
            }
        }

        /// `MODER`: stored, then the pin drive follows (GPIO-020-moder-storage, GPIO-041-push-pull-drive). A field
        /// written with its own value isn't stored again, as in [`Model::set_ods`].
        ///
        /// [RM0456 r7 §13.4.1 p.632]
        #[write(GPIO_MODER.MODE[n])]
        fn mode(&mut self, req: FieldWrite<GpioModer, GpioModerMode>, n: PinNumber) {
            let mode = req.written();
            let old = self.settings(n);
            if old.mode == mode {
                return;
            }
            *self.gpio_moder.mode[n] = mode;
            self.drive_changed(n, old, Settings { mode, ..old });
        }

        /// `OTYPER`: stored, then the pin drive follows (GPIO-043-open-drain-drive); not stored again with its own
        /// value.
        ///
        /// [RM0456 r7 §13.4.2 p.633]
        #[write(GPIO_OTYPER.OT[n])]
        fn ot(&mut self, req: FieldWrite<GpioOtyper, GpioOtyperOt>, n: PinNumber) {
            let ot = req.written();
            let old = self.settings(n);
            if old.ot == ot {
                return;
            }
            *self.gpio_otyper.ot[n] = ot;
            self.drive_changed(n, old, Settings { ot, ..old });
        }

        /// `PUPDR`: stored, then the pin drive follows (GPIO-045-pull-drive); not stored again with its own value.
        ///
        /// [RM0456 r7 §13.4.4 p.634]
        #[write(GPIO_PUPDR.PUPD[n])]
        fn pupd(&mut self, req: FieldWrite<GpioPupdr, u8>, n: PinNumber) {
            let pupd = req.written();
            let old = self.settings(n);
            if old.pupd == pupd {
                return;
            }
            *self.gpio_pupdr.pupd[n] = pupd;
            self.drive_changed(n, old, Settings { pupd, ..old });
        }

        /// `ODR`: the pins of the addressed byte lanes take their written bits (GPIO-041-push-pull-drive,
        /// GPIO-003-access-widths), then the pin drives follow, in one pass over the pins of the lanes
        /// ([`Model::set_ods`]).
        ///
        /// [RM0456 r7 §13.3.5 p.626, §13.4.6 p.636]
        #[write(GPIO_ODR)]
        fn odr(&mut self, req: GpioOdrWrite) {
            let (lanes, bits) = (req.lanes() & PIN_BITS, req.written().bits());
            self.set_ods(bits & lanes, !bits & lanes);
        }

        /// `BSRR`: `BS[n]` = 1 sets `ODR` bit n (GPIO-031-bsrr-set, GPIO-035-bsrr-no-odr-lock), `BR[n]` = 1 clears
        /// it (GPIO-032-bsrr-reset), and a set written in the same access wins (GPIO-033-bsrr-set-wins). The written
        /// value holds only the addressed byte lanes (GPIO-003-access-widths), and only the pins one of its bits
        /// names are visited.
        ///
        /// [RM0456 r7 §13.3.5 p.626, §13.4.7 p.636]
        #[write(GPIO_BSRR)]
        fn bsrr(&mut self, req: GpioBsrrWrite) {
            let bits = req.written().bits();
            let set = bits & PIN_BITS;
            self.set_ods(set, bits >> 16 & !set);
        }

        /// `BRR.BR[n]` = 1 clears `ODR` bit n (GPIO-037-brr-clear); only the pins one of its bits names are visited.
        ///
        /// [RM0456 r7 §13.4.11 p.639]
        #[write(GPIO_BRR)]
        fn brr(&mut self, req: GpioBrrWrite) {
            self.set_ods(0, req.written().bits() & PIN_BITS);
        }

        /// `IDR.ID[n]`: the resolved level of pin n at the read instant, `Low` while pin n is analog, without a
        /// warning; a wire that isn't clean reads its last clean level and warns for the read
        /// (GPIO-046-idr-pin-level). The wire resolves at the commit of a change's instant, so a read in that
        /// instant sees the old level (GPIO-047-idr-sampling-delay).
        ///
        /// [RM0456 r7 §13.3.9 p.627, §13.3.12 p.629, §13.4.5 p.635]
        #[read(GPIO_IDR.ID[n])]
        fn input(&self, fx: &mut Effects, n: PinNumber) -> Level {
            if self.is_analog(n) {
                return Level::Low;
            }
            if let Some(w) = GpioWarning::of(n, self.pin[n].resolved().digital) {
                fx.warn(w);
            }
            *self.pin[n]
        }

        /// Whether pin `n` is in analog mode (`MODER` = 11).
        fn is_analog(&self, n: PinNumber) -> bool {
            *self.gpio_moder.mode[n] == GpioModerMode::B0x3
        }

        /// `SECCFGR`: RAZ/WI while TZEN = 0 (GPIO-014-seccfgr-tzen0); its SVD reset value is the TZEN = 1 one
        /// (D-GPIO-2, GPIO-066-seccfgr-tzen1 stub).
        ///
        /// [RM0456 r7 §13.4.13 p.641]
        #[read(GPIO_SECCFGR.SEC[_n])]
        fn sec(&self, _n: PinNumber) -> bool {
            false
        }

        /// `SECCFGR`: a write stores nothing while TZEN = 0 (GPIO-014-seccfgr-tzen0).
        #[write(GPIO_SECCFGR.SEC[_n])]
        fn set_sec(&mut self, _n: PinNumber) {}

        /// `ODR` bit n set to 1 for each pin n of `set` and to 0 for each of `clear` (the two are disjoint), in one
        /// pass in pin order. A bit that already holds its value isn't written: the write would change nothing, and
        /// what read the bit (the pin's drive output) stays green. The pins whose drive changes step at the edge of
        /// the instant ([`Model::edge`]), taken once for the pass.
        fn set_ods(&mut self, set: u32, clear: u32) {
            let mut edge = None;
            let mut rest = set | clear;
            // No bit left: `trailing_zeros` is 32, no pin.
            while let Ok(n) = PinNumber::try_from(rest.trailing_zeros() as usize) {
                let bit = rest.isolate_lowest_one();
                self.set_od(n, set & bit != 0, &mut edge);
                rest ^= bit;
            }
        }

        /// `ODR` bit n set to `od` unless it holds it, then the pin drive follows; `edge` is the pass's edge once a
        /// pin of the pass took it.
        fn set_od(&mut self, n: PinNumber, od: bool, edge: &mut Option<Edge>) {
            if *self.gpio_odr.od[n] == od {
                return;
            }
            let old = self.settings_with(n, !od);
            *self.gpio_odr.od[n] = od;
            let (from, to) = (old.drive(), Settings { od, ..old }.drive());
            if from != to {
                let at = *edge.get_or_insert_with(|| self.edge());
                self.step(n, from, at);
            }
        }

        /// What the registers make the port drive on pin `n`: `Strong` while the pin is an output and the output
        /// stage conducts (push-pull, or open-drain with `ODn` = 0), else the pull, which analog mode reduces to
        /// the pull-down (GPIO-041-push-pull-drive, GPIO-043-open-drain-drive..GPIO-045-pull-drive).
        fn target(&self, n: PinNumber) -> Drive {
            self.settings(n).drive()
        }

        /// The register settings of pin `n`.
        fn settings(&self, n: PinNumber) -> Settings {
            self.settings_with(n, *self.gpio_odr.od[n])
        }

        /// The register settings of pin `n` with `od` as its `ODR` bit, which the caller read already.
        fn settings_with(&self, n: PinNumber, od: bool) -> Settings {
            Settings {
                mode: *self.gpio_moder.mode[n],
                ot: *self.gpio_otyper.ot[n],
                od,
                pupd: *self.gpio_pupdr.pupd[n],
            }
        }

        /// A write of pin `n` changed its settings from `old` to `new` (a write method reads its register as
        /// before the write, so it hands its new value): if the drive changed, the pin steps at the edge of the
        /// instant ([`Model::edge`], [`Model::step`]).
        fn drive_changed(&mut self, n: PinNumber, old: Settings, new: Settings) {
            let from = old.drive();
            if new.drive() != from {
                let edge = self.edge();
                self.step(n, from, edge);
            }
        }

        /// The edge of this instant's drive steps: the port-clock edge after the first write of the instant that
        /// changed a drive, as the clock ran at that write (GPIO-042-drive-timing), which records it. Writes are at
        /// least one port-clock cycle apart (the port clock is the bus clock), so the previous step has completed
        /// by then; a later write in the same instant (another pin of the access, or a second master) keeps that
        /// edge. The write's instant comes from its own record: an instant other than the last such write's is the
        /// instant's first.
        fn edge(&mut self) -> Edge {
            let before = *self.written;
            self.written.record();
            let written = *self.written;
            if written != before {
                self.drive_at.record_after_edges(&self.clock, 1);
            }
            Edge {
                written,
                at: *self.drive_at,
            }
        }

        /// Pin `n` steps from `from`, its drive before the instant, to the drive of the registers at `edge`; a pin
        /// that stepped in the instant already keeps its drive from before the instant. Only the step of pin `n` is
        /// written, so only its output is evaluated again.
        fn step(&mut self, n: PinNumber, from: Drive, edge: Edge) {
            if self.step[n].written != edge.written {
                *self.step[n] = PinStep {
                    from,
                    written: edge.written,
                    at: edge.at,
                };
            }
        }
    }

    /// The last drive step of one pin: from `from` to the drive of the registers at `at`, set up in the instant
    /// `written`; at its default no step (`at` is `None`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
    struct PinStep {
        from: Drive,
        written: Option<Instant>,
        at: Option<Instant>,
    }

    /// The edge of an instant's drive steps ([`Model::edge`]): the instant of its first write that changed a drive,
    /// and the port-clock edge after it.
    #[derive(Clone, Copy)]
    struct Edge {
        written: Option<Instant>,
        at: Option<Instant>,
    }

    /// The register settings of one pin: its fields of `MODER`, `OTYPER`, `ODR`, and `PUPDR`.
    #[derive(Clone, Copy)]
    struct Settings {
        mode: GpioModerMode,
        ot: GpioOtyperOt,
        od: bool,
        pupd: u8,
    }

    impl Settings {
        /// What the settings make the port drive: `Strong` while the pin is an output and the output stage
        /// conducts (push-pull, or open-drain with `ODn` = 0), else the pull, which analog mode reduces to the
        /// pull-down (GPIO-041-push-pull-drive, GPIO-043-open-drain-drive..GPIO-045-pull-drive).
        fn drive(self) -> Drive {
            let open_drain = self.ot == GpioOtyperOt::B0x1;
            if self.mode == GpioModerMode::B0x1 && !(open_drain && self.od) {
                return Drive::from(Level::from(self.od));
            }
            match self.pupd {
                PULL_UP if self.mode != GpioModerMode::B0x3 => Drive::Weak(Level::High),
                PULL_DOWN => Drive::Weak(Level::Low),
                _ => Drive::Released,
            }
        }
    }

    /// The `PUPDR` codes of pull-up and pull-down (GPIO-045-pull-drive).
    const PULL_UP: u8 = 0b01;
    const PULL_DOWN: u8 = 0b10;

    /// The bits of the 16 pins in a register with one bit per pin (`ODR`, `BSRR.BS`, `BRR.BR`).
    const PIN_BITS: u32 = 0xFFFF;

    #[cfg(test)]
    mod tests;
}
