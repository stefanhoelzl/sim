//! The ICACHE model, [`icache`]: its `#[model]` module sits inline in this file, which the crate root loads.

/// The STM32U585 ICACHE, option (a): control and status registers only, the caching itself transparent
/// (crates/sim-periph-stm32/spec/icache/spec.md, decisions.md).
///
/// No tag or data memory, no hit or miss, no remapping, no monitor counts and no error detection: instruction
/// traffic is not touched by the model whether `EN` is 0 or 1, `HMONR` and `MMONR` stay 0 and `ERRF` is never set.
/// Every invalidate (after reset, `CACHEINV` = 1, `EN` 1 -> 0) completes in the instant that starts it
/// (D-ICACHE-2, ICACHE-011-reset-invalidate-done..ICACHE-013-disable-invalidate): `BUSYF` is never 1 on a bus read
/// and the flag `BSYENDF` is set at once, so the model has no timelines. Register storage, field modes and reset
/// values come from the generated register list (`regs/icache.overrides.toml`: `SR` resets to `BSYENDF` = 1, the
/// post-reset invalidate already complete, and `BUSYF` = 0); the model adds the locks (`WAYSEL`, `BASEADDR`,
/// `REMAPADDR` while `EN` = 1), the invalidate, the flag clear and the interrupt line.
///
/// Ports: `reset` is the system reset line (ICACHE-023-system-reset, D-ICACHE-4), sampled on the root clock with
/// `k = 1` (spec.md "Ports": the reset instant is 1 ps after the line asserts); `irq` is the interrupt
/// line (NVIC 107, ICACHE-019-bsyend-interrupt), high while `BSYENDF` and `BSYENDIE` are both set.
#[sim_regs_macro::model(regs = crate::icache_regs)]
pub mod icache {
    use sim_periph::model::Effects;
    use sim_periph::{FieldWrite, Level, Reset, Sampled};
    use sim_regs_macro::ModelWarning;

    /// The warning of the ICACHE.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum IcacheWarning {
        /// `ICACHE_CR.WAYSEL` written while `EN` = 1: ignored (ICACHE-007-waysel-write-lock).
        WayselWhileEnabled,
    }

    /// The ICACHE: no parameters, one instance.
    pub struct Icache {}

    struct Model {
        /// The system reset line (ICACHE-023-system-reset).
        pub reset: Sampled<Reset>,
    }

    impl Model {
        /// The interrupt line: `BSYENDF` and `BSYENDIE` (ICACHE-019-bsyend-interrupt). `ERRIE` alone never raises
        /// it, `ERRF` is never set.
        ///
        /// [RM0456 r7 §8.6 p.376]
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.icache_sr.bsyendf && *self.icache_ier.bsyendie)
        }

        /// The system reset restores every register, drops `irq` and runs the post-reset invalidate: the model
        /// starts again with `BSYENDF` set (ICACHE-011-reset-invalidate-done, ICACHE-023-system-reset).
        ///
        /// [RM0456 r7 §8.4.2 p.367]
        #[on(reset)]
        fn system_reset(&mut self) {
            if self.reset.is_asserted() {
                self.reset();
            }
        }

        /// `CR.WAYSEL` is ignored while `EN` = 1, with a warning where the write would change it
        /// (ICACHE-007-waysel-write-lock, D-ICACHE-9). A write method reads its register as before the write, so `EN`
        /// is the value from before the write.
        ///
        /// [RM0456 r7 §8.7.1 p.377]
        #[write(ICACHE_CR.WAYSEL)]
        fn waysel(&mut self, fx: &mut Effects, req: FieldWrite<IcacheCr, bool>) {
            let waysel = req.written();
            if !*self.icache_cr.en {
                *self.icache_cr.waysel = waysel;
            } else if waysel != *self.icache_cr.waysel {
                fx.warn(IcacheWarning::WayselWhileEnabled);
            }
        }

        /// `CR.EN`: `EN` 1 -> 0 invalidates (ICACHE-013-disable-invalidate); writing `EN` = 1, or `EN` = 0 while
        /// `EN` = 0, starts nothing (ICACHE-014-enable-no-flags, D-ICACHE-8).
        ///
        /// [RM0456 r7 §8.7.1 pp.376-377, §8.4.5 p.369]
        #[write(ICACHE_CR.EN)]
        fn en(&mut self, req: FieldWrite<IcacheCr, bool>) {
            let en = req.written();
            if *self.icache_cr.en && !en {
                self.invalidate();
            }
            *self.icache_cr.en = en;
        }

        /// `CR.CACHEINV` = 1 invalidates (ICACHE-012-cacheinv-instant). It is a request, not state: nothing is
        /// stored, so it reads 0 (ICACHE-008-cacheinv-reads-zero).
        ///
        /// [RM0456 r7 §8.7.1 p.377, §8.4.11 p.374]
        #[write(ICACHE_CR.CACHEINV)]
        fn cacheinv(&mut self, req: FieldWrite<IcacheCr, bool>) {
            if req.written() {
                self.invalidate();
            }
        }

        /// `FCR.CBSYENDF` = 1 clears `BSYENDF`, 0 has no effect; nothing is stored, the register reads 0
        /// (ICACHE-015-fcr-clears-bsyendf, ICACHE-016-fcr-reads-zero). `CERRF` clears `ERRF`, which is never set.
        ///
        /// [RM0456 r7 §8.7.4 pp.378-379]
        #[write(ICACHE_FCR.CBSYENDF)]
        fn cbsyendf(&mut self, req: FieldWrite<IcacheFcr, bool>) {
            if req.written() {
                *self.icache_sr.bsyendf = false;
            }
        }

        /// `CRRx.BASEADDR` is read-only while `EN` = 1; the value has no effect (ICACHE-021-crr-fields-storage,
        /// ICACHE-022-crr-address-lock, D-ICACHE-9).
        ///
        /// [RM0456 r7 §8.7.7 pp.379-380]
        #[write(ICACHE_CRRX[n].BASEADDR)]
        fn baseaddr(&mut self, req: FieldWrite<IcacheCrrx, u8>, n: usize) {
            if !*self.icache_cr.en {
                *self.icache_crrx[n].baseaddr = req.written();
            }
        }

        /// `CRRx.REMAPADDR` is read-only while `EN` = 1, as `BASEADDR`; the other fields stay writable
        /// (ICACHE-022-crr-address-lock, D-ICACHE-9).
        ///
        /// [RM0456 r7 §8.7.7 pp.379-380]
        #[write(ICACHE_CRRX[n].REMAPADDR)]
        fn remapaddr(&mut self, req: FieldWrite<IcacheCrrx, u16>, n: usize) {
            if !*self.icache_cr.en {
                *self.icache_crrx[n].remapaddr = req.written();
            }
        }

        /// An invalidate completes in the instant that starts it: `BUSYF` stays 0 and `BSYENDF` is set
        /// (D-ICACHE-2, ICACHE-012-cacheinv-instant, ICACHE-013-disable-invalidate). The model sets the read-only
        /// flag; a bus write leaves it.
        ///
        /// [RM0456 r7 §8.4.11 p.374]
        fn invalidate(&mut self) {
            *self.icache_sr.bsyendf = true;
        }
    }

    #[cfg(test)]
    mod tests;
}
