//! The clocks of the RP2350B (README "Decisions"): the module's crystal and the two PLLs, from which the system
//! clock follows. `fw` only converts [`SYS_PLL`] and [`USB_PLL`] into embassy-rp's PLL configuration.
//!
//! [`Millis`] is the time since boot that the LED status reads.

use fw_protocol::Hz;

/// The system clock of the RP2350B: [`SYS_PLL`] from the [`CRYSTAL`].
pub(crate) const SYS_CLOCK: Hz = SYS_PLL.output(CRYSTAL);

/// The peripheral clock `clk_peri`, which clocks I2C1: the system clock, because `fw` builds its clocks with
/// embassy-rp 0.10.0's `ClockConfig::crystal`, which takes `clk_peri` from `clk_sys` (`clocks.rs` line 383).
pub(crate) const PERI_CLOCK: Hz = SYS_CLOCK;

/// The module's crystal, the reference of both PLLs.
pub const CRYSTAL: Hz = Hz::new(12_000_000);

/// The dividers of one PLL (RP2350 Datasheet release 8 §8.6.3): its output is (reference / `refdiv`) x `fbdiv` /
/// (`post_div1` x `post_div2`), through a VCO of (reference / `refdiv`) x `fbdiv`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pll {
    /// The reference divider.
    pub refdiv: u8,
    /// The feedback divider.
    pub fbdiv: u16,
    /// The first post divider.
    pub post_div1: u8,
    /// The second post divider.
    pub post_div2: u8,
}

impl Pll {
    /// The VCO frequency of the PLL from `reference`, in hertz.
    const fn vco(self, reference: Hz) -> u32 {
        reference.get() / self.refdiv as u32 * self.fbdiv as u32
    }

    /// The output of the PLL from `reference`, which derives the clock constants.
    const fn output(self, reference: Hz) -> Hz {
        Hz::new(self.vco(reference) / (self.post_div1 as u32 * self.post_div2 as u32))
    }
}

/// The system PLL: 12 MHz x 120 = 1440 MHz VCO, / 5 / 2 = 144 MHz, the clock the capture board needs.
pub const SYS_PLL: Pll = Pll {
    refdiv: 1,
    fbdiv: 120,
    post_div1: 5,
    post_div2: 2,
};

/// The USB PLL: 12 MHz x 120 = 1440 MHz VCO, / 6 / 5 = 48 MHz, the clock of the USB controller.
pub const USB_PLL: Pll = Pll {
    refdiv: 1,
    fbdiv: 120,
    post_div1: 6,
    post_div2: 5,
};

/// A point in time: milliseconds since boot.
///
/// ```
/// use fw_core::clocks::Millis;
///
/// assert_eq!(u64::from(Millis::new(1_500)), 1_500);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Millis(u64);

impl Millis {
    /// `ms` milliseconds after boot.
    #[must_use]
    pub const fn new(ms: u64) -> Self {
        Self(ms)
    }

    /// The milliseconds since boot.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The milliseconds from `earlier` to `self`; 0 when `earlier` is later.
    pub(crate) const fn since(self, earlier: Self) -> u64 {
        self.0.saturating_sub(earlier.0)
    }

    /// The time `ms` milliseconds after `self`.
    pub(crate) const fn after(self, ms: u64) -> Self {
        Self(self.0.saturating_add(ms))
    }
}

impl From<Millis> for u64 {
    fn from(ms: Millis) -> Self {
        ms.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn millis_measure_forward_and_saturate_at_both_ends() {
        let t = Millis::new(1_000);
        assert_eq!(u64::from(t), 1_000);
        assert_eq!(t.since(Millis::new(400)), 600);
        assert_eq!(Millis::new(400).since(t), 0, "earlier than the reference");
        assert_eq!(t.after(250), Millis::new(1_250));
        assert_eq!(Millis::new(u64::MAX).after(1), Millis::new(u64::MAX));
    }

    #[test]
    fn the_system_clock_is_144_mhz_and_usb_48_mhz_from_the_12_mhz_crystal() {
        assert_eq!(CRYSTAL.get(), 12_000_000);
        assert_eq!(SYS_CLOCK.get(), 144_000_000, "12 MHz x 120 / 5 / 2");
        assert_eq!(
            USB_PLL.output(CRYSTAL).get(),
            48_000_000,
            "12 MHz x 120 / 6 / 5"
        );
    }

    #[test]
    fn the_peripheral_clock_is_the_system_clock() {
        assert_eq!(PERI_CLOCK.get(), 144_000_000);
    }

    #[test]
    fn a_pll_divides_its_reference_by_refdiv_before_fbdiv() {
        // RP2350 Datasheet release 8 §8.6.3: (12 MHz / 2) x 100 = 600 MHz VCO, / (5 x 2) = 60 MHz.
        let pll = Pll {
            refdiv: 2,
            fbdiv: 100,
            post_div1: 5,
            post_div2: 2,
        };
        assert_eq!(pll.output(CRYSTAL).get(), 60_000_000);
    }

    #[test]
    fn both_plls_stay_in_the_datasheets_ranges() {
        for pll in [SYS_PLL, USB_PLL] {
            let vco = pll.vco(CRYSTAL);
            let input = CRYSTAL.get() / u32::from(pll.refdiv);
            assert_eq!(vco, 1_440_000_000, "{pll:?}");
            assert!((750_000_000..=1_600_000_000).contains(&vco), "VCO, §8.6.3");
            assert!((1..=63).contains(&pll.refdiv), "REFDIV, §8.6.1, Figure 43");
            assert!(input >= 5_000_000, "minimum reference frequency, §8.6.3");
            assert!(input <= vco / 16, "maximum input frequency, §8.6.3");
            assert!((16..=320).contains(&pll.fbdiv), "FBDIV, §8.6.3");
            assert!(
                [pll.post_div1, pll.post_div2]
                    .iter()
                    .all(|d| (1..=7).contains(d)),
                "POSTDIV1 and POSTDIV2, §8.6.3"
            );
        }
    }
}
