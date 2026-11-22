//! The PWR model, [`pwr`]: its `#[model]` module sits inline in this file, which the crate root loads.

/// The STM32U585 PWR (power control) model, acceptance-boot scope (crates/sim-periph-stm32/spec/pwr/spec.md,
/// conflicts.md): what the boot images touch and nothing else.
///
/// Modeled: `CR3` (REGSEL, FSTEN), `VOSR` (VOS, BOOSTEN, VOSRDY, BOOSTRDY), `SVMCR` (storage), `DBPR` (the `dbp`
/// output), `UCPDR` (storage) and `SVMSR` (REGS, ACTVOS, ACTVOSRDY, the monitor bits). Every other register of the
/// SVD is `unmodeled` in the register list: storage under its SVD field modes with a trace warning on its first
/// access (PWR-031-other-svd-registers); the offsets past the last register are unmapped
/// (PWR-032-past-svd-offsets). Register storage, field modes, reset values and what each reset kind keeps come
/// from the generated register list (`regs/pwr.overrides.toml`).
///
/// The regulator, voltage-scaling and booster changes are lazy: a write records the instant of the next bus-clock
/// edge, as the clock runs at the write (convention 1b, PWR-015-regsel-set-regs, PWR-019-vos-increase-rdy,
/// PWR-021-actvos-follows-vos, PWR-023-boosten-set-rdy), and every read takes the value of a timeline over that
/// stamp at its own instant, so the model has no triggers. The changes complete while the bus clock is off
/// (PWR-005-state-retention): the stamp is in root time; only the register accesses are gated.
///
/// Deviations (HW-CHECK in the spec, each with a model warning): the supply monitors never report ready
/// (PWR-030-svmsr-ready-zero, PWR-033-svmsr-monitor-warning), the booster is ready one cycle after `BOOSTEN` in
/// every range (PWR-023-boosten-set-rdy, PWR-034-boost-vos-warning), and the RCC gets no boost state
/// (PWR-026-dbp-output).
///
/// Ports: `bus_clock` is the PWR bus clock, the RCC's `pwr_hclk` (off when unwired), polled; `reset` is the system
/// reset line (PWR-012-system-reset) and `backup_reset` the backup domain reset (PWR-036-backup-domain-reset), each
/// sampled on the root clock with `k = 1` (spec.md "Ports": the reset instant is 1 ps after the line asserts); `dbp`
/// is the backup-domain write access level for the RCC (PWR-026-dbp-output).
#[sim_regs_macro::model(regs = crate::pwr_regs)]
pub mod pwr {
    use sim_periph::model::Effects;
    use sim_periph::time::{Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{Clock, FieldWrite, Level, Polled, Reset as ResetLine, Sampled, State};
    use sim_regs_macro::{ModelWarning, ResetKind};

    /// The warnings of the PWR, one per HW-CHECK deviation: a supply monitor whose RDY bit is polled
    /// (PWR-033-svmsr-monitor-warning) and BOOSTEN outside range 1/2 (PWR-034-boost-vos-warning).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum PwrWarning {
        /// SVMSR.VDDUSBRDY is not modeled.
        VddusbrdyNotModeled,
        /// SVMSR.VDDIO2RDY is not modeled.
        Vddio2rdyNotModeled,
        /// SVMSR.VDDA1RDY is not modeled.
        Vdda1rdyNotModeled,
        /// SVMSR.VDDA2RDY is not modeled.
        Vdda2rdyNotModeled,
        /// SVMSR.PVDO is not modeled.
        PvdoNotModeled,
        /// BOOSTEN set outside range 1/2.
        BoostOutsideRange12,
    }

    /// The reset kinds of the PWR.
    ///
    /// The system reset (PWR-012-system-reset, PWR-013-cr3-reset-fsten, PWR-035-system-reset-keeps) and the backup
    /// domain reset (PWR-036-backup-domain-reset); the register list marks the registers and fields each kind keeps.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset: keeps the backup domain (`BDCR1`, `BDCR2`, `BDSR`, `SR.SBF`) and `CR3.FSTEN`.
        System,
        /// The backup domain reset: clears `BDCR1` and `BDSR` only; the pending changes complete.
        Backup,
    }

    /// The PWR: no parameters, one instance.
    pub struct Pwr {}

    struct Model {
        /// The bus clock, the RCC's `pwr_hclk`: its next edge after a write is the instant of the change the write
        /// starts (PWR-005-state-retention).
        pub bus_clock: Polled<Clock>,
        /// The system reset line (PWR-012-system-reset). A backup reset doesn't rejoin it, so a change of the line
        /// in the instant of a backup reset still reaches its reaction (PWR-037-two-resets-instant).
        #[survives(Backup)]
        pub reset: Sampled<ResetLine>,
        /// The backup domain reset line (PWR-036-backup-domain-reset). A system reset doesn't rejoin it, as
        /// `reset` (PWR-037-two-resets-instant).
        #[survives(System)]
        pub backup_reset: Sampled<ResetLine>,
        /// `SVMSR.REGS` before and after its last change (PWR-015-regsel-set-regs, PWR-016-regsel-clear-regs).
        #[survives(Backup)]
        regs_values: State<(u32, u32)>,
        /// The instant of that change; `None` while the value is settled from power-on.
        #[survives(Backup)]
        regs_at: Stamp,
        /// `SVMSR.ACTVOS` before and after its last change (PWR-021-actvos-follows-vos).
        #[survives(Backup)]
        actvos_values: State<(u32, u32)>,
        /// The instant of that change.
        #[survives(Backup)]
        actvos_at: Stamp,
        /// `VOSR.BOOSTRDY` before and after its last change (PWR-023-boosten-set-rdy, PWR-024-boosten-clear-rdy).
        #[survives(Backup)]
        boostrdy_values: State<(u32, u32)>,
        /// The instant of that change.
        #[survives(Backup)]
        boostrdy_at: Stamp,
        /// The monitors of `MONITORS` that have warned since the last system reset, one bit each
        /// (PWR-033-svmsr-monitor-warning); a backup reset keeps `SVMCR`, whose enables the warnings follow.
        #[survives(Backup)]
        warned_monitors: State<u8>,
    }

    impl Model {
        /// Backup-domain write access: high while `DBPR.DBP` = 1 (PWR-026-dbp-output).
        ///
        /// [RM0456 r7 §10.10.11 p.458]
        #[must_use]
        pub fn dbp(&self) -> Level {
            Level::from(bool::from(*self.pwr_dbpr.dbp))
        }

        /// The system reset restores every register, drops `dbp` and abandons the pending changes; `CR3.FSTEN`,
        /// the backup domain registers and the first-access marks of the `unmodeled` registers survive
        /// (PWR-012-system-reset, PWR-013-cr3-reset-fsten, PWR-035-system-reset-keeps).
        ///
        /// [RM0456 r7 §10.10.3 p.449, §11.3.2 p.484]
        #[on(reset)]
        fn system_reset(&mut self) {
            if self.reset.is_asserted() {
                self.reset(Reset::System);
            }
        }

        /// The backup domain reset restores `BDCR1` and `BDSR` and keeps the rest, the pending changes and `dbp`
        /// included (PWR-036-backup-domain-reset).
        ///
        /// [RM0456 r7 §11.3.3 p.485, §10.10.9 p.456, §10.10.17 p.463]
        #[on(backup_reset)]
        fn backup_domain_reset(&mut self) {
            if self.backup_reset.is_asserted() {
                self.reset(Reset::Backup);
            }
        }

        /// `CR3.REGSEL`: stored; a change changes `SVMSR.REGS` one bus-clock cycle later
        /// (PWR-014-cr3-storage..PWR-016-regsel-clear-regs).
        ///
        /// [RM0456 r7 §10.10.3 p.449, §10.10.16 p.463]
        #[write(PWR_CR3.REGSEL)]
        fn regsel(&mut self, fx: &mut Effects, req: FieldWrite<PwrCr3, PwrCr3Regsel>) {
            let regsel = req.written();
            if regsel != *self.pwr_cr3.regsel {
                let value = u32::from(bool::from(regsel));
                change(
                    fx,
                    &mut self.regs_values,
                    &mut self.regs_at,
                    &self.bus_clock,
                    value,
                );
            }
            *self.pwr_cr3.regsel = regsel;
        }

        /// `VOSR.VOS`: stored; a change takes effect in `SVMSR.ACTVOS` one bus-clock cycle later
        /// (PWR-017-vosr-storage, PWR-019-vos-increase-rdy, PWR-021-actvos-follows-vos).
        ///
        /// [RM0456 r7 §10.10.4 pp.449-451]
        #[write(PWR_VOSR.VOS)]
        fn vos(&mut self, fx: &mut Effects, req: FieldWrite<PwrVosr, PwrVosrVos>) {
            let vos = req.written();
            if vos != *self.pwr_vosr.vos {
                let value = vos as u32;
                change(
                    fx,
                    &mut self.actvos_values,
                    &mut self.actvos_at,
                    &self.bus_clock,
                    value,
                );
            }
            *self.pwr_vosr.vos = vos;
        }

        /// `VOSR.BOOSTEN`: stored; a change takes effect in `BOOSTRDY` one bus-clock cycle later
        /// (PWR-023-boosten-set-rdy, PWR-024-boosten-clear-rdy); a set outside range 1/2, by the `VOS` of the
        /// same write, warns (PWR-034-boost-vos-warning).
        ///
        /// [RM0456 r7 §10.10.4 pp.449-451]
        #[write(PWR_VOSR.BOOSTEN)]
        fn boosten(&mut self, fx: &mut Effects, req: FieldWrite<PwrVosr, PwrVosrBoosten>) {
            let boosten = req.written();
            if boosten != *self.pwr_vosr.boosten {
                let on = bool::from(boosten);
                let value = u32::from(on);
                change(
                    fx,
                    &mut self.boostrdy_values,
                    &mut self.boostrdy_at,
                    &self.bus_clock,
                    value,
                );
                // Range 4 and range 3 are the codes 00 and 01.
                if on && matches!(req.register().vos(), PwrVosrVos::B0x0 | PwrVosrVos::B0x1) {
                    fx.warn(PwrWarning::BoostOutsideRange12);
                }
            }
            *self.pwr_vosr.boosten = boosten;
        }

        /// `VOSR.BOOSTRDY`: the booster at the read instant (PWR-023-boosten-set-rdy, PWR-024-boosten-clear-rdy).
        /// `VOSRDY` is storage: read-only, its reset value 1 holds at every instant (PWR-019-vos-increase-rdy,
        /// PWR-020-vos-decrease-rdy).
        ///
        /// [RM0456 r7 §10.10.4 pp.449-451]
        #[read(PWR_VOSR.BOOSTRDY)]
        fn boostrdy(&self) -> impl Timeline<Value = bool> {
            self.boostrdy_value().map(|on| on != 0)
        }

        /// `SVMSR`: the regulator and the voltage range at the read instant; the monitor bits read 0, and a read
        /// with a monitor enabled warns once per monitor between system resets (PWR-011-svmsr-power-on,
        /// PWR-021-actvos-follows-vos, PWR-022-actvosrdy-always-one, PWR-030-svmsr-ready-zero,
        /// PWR-033-svmsr-monitor-warning). A read action: it marks the monitors that warned.
        ///
        /// [RM0456 r7 §10.10.16 pp.462-463]
        #[read(PWR_SVMSR)]
        fn svmsr(&mut self, fx: &mut Effects) -> u32 {
            let enabled = [
                bool::from(*self.pwr_svmcr.uvmen),
                bool::from(*self.pwr_svmcr.io2vmen),
                bool::from(*self.pwr_svmcr.avm1en),
                bool::from(*self.pwr_svmcr.avm2en),
                bool::from(*self.pwr_svmcr.pvde),
            ];
            for (i, (on, warning)) in enabled.into_iter().zip(MONITORS).enumerate() {
                if on && *self.warned_monitors & (1 << i) == 0 {
                    *self.warned_monitors |= 1 << i;
                    fx.warn(warning);
                }
            }
            let regs = fx.value(&self.regs_value()) << SVMSR_REGS_SHIFT;
            let actvos = fx.value(&self.actvos_value()) << SVMSR_ACTVOS_SHIFT;
            regs | SVMSR_ACTVOSRDY | actvos
        }

        /// `SVMSR.REGS` over time.
        fn regs_value(&self) -> impl Timeline<Value = u32> + use<> {
            settled(*self.regs_values, &self.regs_at)
        }

        /// `SVMSR.ACTVOS` over time.
        fn actvos_value(&self) -> impl Timeline<Value = u32> + use<> {
            settled(*self.actvos_values, &self.actvos_at)
        }

        /// `VOSR.BOOSTRDY` over time.
        fn boostrdy_value(&self) -> impl Timeline<Value = u32> + use<> {
            settled(*self.boostrdy_values, &self.boostrdy_at)
        }
    }

    /// A value that changes at a recorded instant: the first of `(before, after)` before the instant `at` holds,
    /// the second from it on. A change stores the value at its own instant as `before`, so a change still pending
    /// is replaced (the logic compares with what it holds then).
    fn settled((before, after): (u32, u32), at: &Stamp) -> impl Timeline<Value = u32> + use<> {
        Step::events(at).map(move |changed| if changed { after } else { before })
    }

    /// The value [`settled`] over `values` and `at` changes to `value` at the next edge of `clock`, as the clock
    /// runs at the write: its value at the write becomes the one before.
    fn change(
        fx: &mut Effects,
        values: &mut State<(u32, u32)>,
        at: &mut Stamp,
        clock: &Polled<Clock>,
        value: u32,
    ) {
        **values = (fx.value(&settled(**values, at)), value);
        at.record_after_edges(clock, 1);
    }

    /// The warnings of the supply monitors of `SVMCR`, in the order of the bits of `warned_monitors`: the RDY bit
    /// each enable (`UVMEN`, `IO2VMEN`, `AVM1EN`, `AVM2EN`, `PVDE`) makes pollable (PWR-033-svmsr-monitor-warning).
    const MONITORS: [PwrWarning; 5] = [
        PwrWarning::VddusbrdyNotModeled,
        PwrWarning::Vddio2rdyNotModeled,
        PwrWarning::Vdda1rdyNotModeled,
        PwrWarning::Vdda2rdyNotModeled,
        PwrWarning::PvdoNotModeled,
    ];

    /// The position of `SVMSR.REGS` (bit 1) [RM0456 r7 §10.10.16 p.463].
    const SVMSR_REGS_SHIFT: u32 = 1;
    /// `SVMSR.ACTVOSRDY` (bit 15): VCORE equals ACTVOS from the instant ACTVOS changes
    /// (PWR-022-actvosrdy-always-one).
    const SVMSR_ACTVOSRDY: u32 = 1 << 15;
    /// The position of `SVMSR.ACTVOS` (bits 17:16).
    const SVMSR_ACTVOS_SHIFT: u32 = 16;

    #[cfg(test)]
    mod tests;
}
