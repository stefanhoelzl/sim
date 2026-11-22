//! The FLASH model, [`flash`]: its `#[model]` module sits inline in this file, which the crate root loads.

/// The STM32U585 FLASH register block, option (a) (crates/sim-periph-stm32/spec/flash/spec.md, decisions.md):
/// `FLASH_ACR` only.
///
/// `LATENCY`, `PRFTEN`, `LPM` and `SLEEP_PD` are stored and read back, with no effect (no wait states, no prefetch,
/// no check of `LATENCY` against HCLK and VCORE: FLASH-004-latency-readback..FLASH-008-lpm-sleeppd-storage);
/// `PDREQ1/2` and the reserved bits read 0 (FLASH-012-pdreq-reserved-zero). Every other offset of the 0x400 window
/// is unmapped: zero on read, ignored on write, one trace warning per access (FLASH-011-unmodeled-offsets). Register
/// storage, field modes and the reset value come from the generated register list (`regs/flash.overrides.toml`);
/// sub-word accesses act per byte lane without a warning (FLASH-010-access-widths). There is no behavior to model,
/// so the register is plain storage and the model has no timelines.
///
/// Ports: `reset` is the system reset line (FLASH-009-system-reset; which reset sources reach the FLASH is the RCC's
/// matter), sampled on the root clock with `k = 1` (spec.md "Input sampling": the reset instant is 1 ps after the
/// line asserts).
#[sim_regs_macro::model(regs = crate::flash_regs)]
pub mod flash {
    use sim_periph::{Reset, Sampled};

    /// The FLASH: no parameters, one instance.
    pub struct Flash {}

    struct Model {
        /// The system reset line (FLASH-009-system-reset).
        pub reset: Sampled<Reset>,
    }

    impl Model {
        /// The system reset restores `FLASH_ACR` to its reset value in the reset instant (FLASH-009-system-reset).
        ///
        /// [RM0456 r7 §7.9.1 p.329]
        #[on(reset)]
        fn system_reset(&mut self) {
            if self.reset.is_asserted() {
                self.reset();
            }
        }
    }

    #[cfg(test)]
    mod tests;
}
