//! The RCC model, [`rcc`]: its `#[model]` module sits inline in this file, which the crate root loads.

/// The STM32U585 RCC (reset and clock control) model (crates/sim-periph-stm32/spec/rcc/spec.md, decisions.md).
///
/// Register storage, field modes, reserved bits and reset values come from the generated register list
/// (`regs/rcc.overrides.toml`). Behavior is what the bench firmware needs (`v1: in` requirements): the clock
/// tree after reset (MSIS at 4 MHz, every prescaler 1), the MSIS range selection at run time (RCC-063-msi-range), the
/// gating of the peripheral clocks by their enable bits with the latencies of RCC-051-clock-enable-latency,
/// RCC-052-clock-disable-latency, the system reset, the peripheral reset outputs (RCC-077-rstr-assert,
/// RCC-087-rstr-release, RCC-088-system-reset-or), the HSI48 and LSE ready flags (RCC-097-hsi48rdy-set,
/// RCC-098-hsi48rdy-clear, RCC-090-bdcr-dbp-gate..RCC-096-lsesysrdy-clear, RCC-117-lsesysen-before-lserdy,
/// RCC-118-lseon-clear-sysrdy), PLL1 from MSIS with its ready flag, its R output and the lock of its configuration
/// (RCC-099-pll1rdy-set..RCC-105-pll1divr-lock, RCC-109-pll1on-held, RCC-110-pll1ren-held), the switch of the system
/// clock between MSIS and PLL1 by `CFGR1.SW` (RCC-106-switch-to-pll1..RCC-108-switch-to-msis), and the register
/// rules (set-only bits, the write rules of CSR, BDCR and SECCFGR, every access width on every register,
/// RCC-005-access-widths). Everything else (`v1: stub`) is storage only: prescaler and kernel-clock selections, the
/// other oscillators and PLLs, MCO and interrupts have no effect and their lines stay at the reset-tree value or off.
/// The MSIK range of RCC-063-msi-range (`ICSCR1.MSIKRANGE`, `CSR.MSIKSRANGE`) is storage only, with no clock line,
/// until a consumer exists: no `v1: in` clock uses MSIK.
///
/// Ports: `reset` is the system reset input, sampled on the root clock with `k = 1`; `lse` is the LSE crystal, the
/// time base of the LSE ready flags (RCC-092-lserdy-set..RCC-096-lsesysrdy-clear, RCC-117-lsesysen-before-lserdy,
/// RCC-118-lseon-clear-sysrdy), and `dbp` the PWR backup-domain write enable that gates `BDCR` writes
/// (RCC-027-bdcr-privcfgr-power-on, RCC-090-bdcr-dbp-gate), both polled. The clock outputs are named `<periph>_hclk`
/// / `<periph>_pclk` for gated bus clocks and `<periph>_ker_ck` for kernel and timer clocks; `irq` is a stub
/// (RCC-076-ready-interrupts, `Low`); the `*_rst` outputs assert with the system reset or the `RSTR` bit. The stub
/// lines `hsi16`, `pll1_p_ck`, `pll1_q_ck` and `mco` are off; the stub tests
/// (crates/sim-periph-stm32/spec/rcc/tests.md) observe them. Not declared: the reset sources `nrst`, `sysresetreq`,
/// `iwdg_reset`, `wwdg_reset` (RCC-074-reset-source-flags, RCC-075-sysresetreq-flag) and the HSE crystal `hse`
/// (RCC-066-hse-oscillator), stubs that no behavior reads; their ports come with their promotion. The reset flags
/// of `CSR` keep their power-on value.
///
/// The clocks are `#[continuous]` methods in the hardware's order of gates and prescalers
/// (specs/architecture/timelines.md "Details and edge cases"): MSIS and PLL1 R are the arms of the `SWS` mux, `hclk`
/// and the APB clocks follow `sysclk`, and each gated line is its bus clock behind its gate. The gated lines and the
/// MSIS range turn on, off or change through a recorded edge count of the RCC's own bus clocks (`hclk`, `pclk1`,
/// `pclk2`) plus the latency of RCC-051-clock-enable-latency, RCC-052-clock-disable-latency, RCC-063-msi-range, with
/// an `#[on]` at that edge: the latency ends on the clock's edges, and a frequency change inside it rescales the
/// remaining cycles (ports.md "Clock ports", which resolves decisions.md D-RCC-10 without a fed-back clock input).
///
/// ```text
///  MSIS ──┬──────────────────────────────► SWS mux ─► sysclk ─► hclk ─┬─► pclk1, pclk2, pclk3
///         └─► PLL1 /(M+1) *(N+1) /(R+1) ─►    ▲                       ├─► systick_ref_ck (/8)
///                                       sysclk_on_pll1                └─► gate ─► <periph>_hclk
///  pclk1, pclk2 ─► gate (gate_on) ─► <periph>_pclk, <periph>_ker_ck
/// ```
///
/// The RCC is also memory access middleware: its gate sits in front of each peripheral whose bus clock it gates, at
/// the position [`rcc::BusGate`] names (`rcc.usart1_bus()`), and while that peripheral's gated line is off it
/// answers every access itself, a read 0 and a write ignored (RCC-119-gated-access-answer).
///
/// The read-only flags `CR.HSI48RDY`, `CR.PLL1RDY`, `CFGR1.SWS`, `BDCR.LSERDY` and `BDCR.LSESYSRDY` are read views
/// over cells of the model: a model can't write a read-only field.
#[sim_regs_macro::model(regs = crate::rcc_regs)]
pub mod rcc {
    use crate::due::due;
    use sim_armv8m_bus::Armv8mAhb5;
    use sim_periph::access::{Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{
        Anchored, Clock, ClockEnable, FieldWrite, Level, Polled, Reset as ResetLine, Sampled, State,
    };
    use sim_regs_macro::{ModelWarning, PortIndex, ResetKind};
    use std::ops::Range;

    /// The warnings of the RCC (`fx.warn`).
    ///
    /// The PLL1 settings outside what the RM allows (RCC-102-pll1-r-output, policy P9; the output follows the
    /// formula all the same) and the LSE cases the RM leaves open (HW-CHECK).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum RccWarning {
        /// The PLL1 reference changed while PLL1RDY = 1: `pll1_r_ck` follows it (RCC-102-pll1-r-output).
        Pll1ReferenceChangedWhileLocked,
        /// A PLL1N code 0..2, which is reserved (RCC-102-pll1-r-output).
        Pll1nReserved,
        /// An even PLL1R code from 2, which is reserved (RCC-102-pll1-r-output).
        Pll1rEvenReserved,
        /// A PLL1 reference outside 4..16 MHz (RCC-102-pll1-r-output).
        Pll1ReferenceOutOfRange,
        /// A PLL1RGE that does not match the PLL1 reference (RCC-102-pll1-r-output).
        Pll1rgeMismatch,
        /// A PLL1 VCO outside 128..544 MHz (RCC-102-pll1-r-output).
        Pll1VcoOutOfRange,
        /// PLL1FRACEN = 1, which is not modeled: the fraction is ignored (RCC-102-pll1-r-output).
        Pll1FracenNotModeled,
        /// BDCR.LSEON cleared while LSESYSRDY = 1: LSESYSRDY clears with LSERDY (RCC-118-lseon-clear-sysrdy).
        LseonClearedWhileSysReady,
        /// BDCR.LSESYSEN set while LSERDY = 0: LSESYSRDY sets after LSERDY (RCC-117-lsesysen-before-lserdy).
        LsesysenBeforeLseReady,
    }

    /// The reset kinds of the RCC: the system reset; the backup domain (`BDCR`), the reset flags of `CSR`,
    /// `CR.HSEBYP` and `CR.HSEEXT` survive it (RCC-010-system-reset).
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset (RCC-010-system-reset).
        System,
    }

    /// The RCC of the STM32U585: no parameters, one instance.
    pub struct Rcc {}

    /// The MSIS clock of each range 0..15 as `(n, m)`, `n` edges for every `m` picoseconds [RM0456 r7 §11.4.3 Table
    /// 113 p.490]: one of the four oscillators MSIRC0..3 (48 MHz, 4 MHz, 3.072 MHz, 400 kHz) divided by 1, 2, 3 or
    /// 4. Ranges 6 and 14 ("around" 1.33 MHz and 133 kHz) are the exact fractions 4/3 MHz and 400/3 kHz
    /// (RCC-063-msi-range, OPEN-RCC-S1 `derived:`). Each pair is reduced.
    const MSIS_RANGES: [(u32, u32); 16] = [
        (3, 62_500),
        (3, 125_000),
        (1, 62_500),
        (3, 250_000),
        (1, 250_000),
        (1, 500_000),
        (1, 750_000),
        (1, 1_000_000),
        (6, 1_953_125),
        (3, 1_953_125),
        (2, 1_953_125),
        (3, 3_906_250),
        (1, 2_500_000),
        (1, 5_000_000),
        (1, 7_500_000),
        (1, 10_000_000),
    ];

    /// The range field `range` reduced to its low 4 bits, the width of the range fields.
    const fn msis_range(range: u32) -> u32 {
        range & 0xF
    }

    /// The MSIS clock of range `range` (0..15): the root clock at the range's frequency.
    fn msis_clock(range: u32) -> Clock {
        let (n, m) = MSIS_RANGES[range as usize];
        Clock::root().ratio(n.into(), m.into())
    }

    /// The MSIS range after power-on and after every reset: `CSR.MSISSRANGE` = 4, 4 MHz [RM0456 r7 §11.4 p.485,
    /// §11.8.50 p.601].
    const MSIS_RESET_RANGE: u32 = 4;

    /// The positions of the RCC's gate: the peripherals of the v1 board whose clocks it gates.
    ///
    /// Each is a peripheral the RCC gates with its enable bit (RCC-050-bus-clock-gating, RCC-111-extra-clock-gating),
    /// the gate's place in front of that peripheral's registers (RCC-119-gated-access-answer, `rcc.usart1_bus()`),
    /// and inside the model the index of the peripheral's gated clock lines and reset output. A change of any enable
    /// line re-walks every RCC-gated place once, whatever its position (the gate's step reads all lines as one cell),
    /// which is cheap because the enable bits change at startup and around low-power transitions, not per access.
    ///
    /// A harness puts the gate in front of a part with `.with(range, rcc.usart1_bus())`; from reset USART1EN is 0,
    /// so the gate answers by itself and the memory behind it sees nothing:
    ///
    /// ```
    /// use sim_machine::{Harness, Memory};
    /// use sim_periph::access::Request;
    /// use sim_periph::model::Reply;
    /// use sim_periph_stm32::rcc::Rcc;
    ///
    /// let rcc = Rcc::default();
    /// let usart1 = rcc.usart1_bus();
    /// let mut h = Harness::default()
    ///     .at(0, rcc)
    ///     .at(0x4001_3800, Memory::new(4))
    ///     .with(0x4001_3800..0x4001_3804, usart1)
    ///     .build()
    ///     .unwrap();
    /// assert_eq!(h.access(Request::write(0x4001_3800, 7)), Reply::ok(0));
    /// assert_eq!(h.access(Request::read(0x4001_3800)), Reply::ok(0));
    /// assert!(h.accesses(0x4001_3800..0x4001_3804).is_empty());
    /// ```
    ///
    /// The model declares the handle of each position, `rcc.<peripheral>_bus()` (`BusGate::Usart1` is
    /// `rcc.usart1_bus()`), apart from the clock outputs such as `rcc.usart1_pclk()`.
    #[derive(PortIndex)]
    pub enum BusGate {
        /// GPDMA1, gated by `AHB1ENR.GPDMA1EN`.
        Gpdma1,
        /// FLASH, gated by `AHB1ENR.FLASHEN`.
        Flash,
        /// GPIOA, gated by `AHB2ENR1.GPIOAEN`.
        Gpioa,
        /// TIM2, gated by `APB1ENR1.TIM2EN`.
        Tim2,
        /// TIM3, gated by `APB1ENR1.TIM3EN`.
        Tim3,
        /// TIM4, gated by `APB1ENR1.TIM4EN`.
        Tim4,
        /// USART1, gated by `APB2ENR.USART1EN`.
        Usart1,
        /// PWR, gated by `AHB3ENR.PWREN`.
        Pwr,
        /// GPIOB, gated by `AHB2ENR1.GPIOBEN`.
        Gpiob,
        /// GPIOC, gated by `AHB2ENR1.GPIOCEN`.
        Gpioc,
        /// GPIOD, gated by `AHB2ENR1.GPIODEN`.
        Gpiod,
        /// GPIOE, gated by `AHB2ENR1.GPIOEEN`.
        Gpioe,
        /// GPIOF, gated by `AHB2ENR1.GPIOFEN`.
        Gpiof,
        /// GPIOG, gated by `AHB2ENR1.GPIOGEN`.
        Gpiog,
        /// GPIOH, gated by `AHB2ENR1.GPIOHEN`.
        Gpioh,
        /// GPIOI, gated by `AHB2ENR1.GPIOIEN`.
        Gpioi,
        /// AES, gated by `AHB2ENR1.AESEN`.
        Aes,
        /// USART3, gated by `APB1ENR1.USART3EN`.
        Usart3,
        /// UART4, gated by `APB1ENR1.UART4EN`.
        Uart4,
    }

    /// The number of gated peripherals.
    const GATES: usize = BusGate::ALL.len();

    impl BusGate {
        /// Every gate, in the order of the model's per-gate arrays.
        const ALL: [Self; 19] = [
            Self::Gpdma1,
            Self::Flash,
            Self::Gpioa,
            Self::Tim2,
            Self::Tim3,
            Self::Tim4,
            Self::Usart1,
            Self::Pwr,
            Self::Gpiob,
            Self::Gpioc,
            Self::Gpiod,
            Self::Gpioe,
            Self::Gpiof,
            Self::Gpiog,
            Self::Gpioh,
            Self::Gpioi,
            Self::Aes,
            Self::Usart3,
            Self::Uart4,
        ];

        /// The bus the gate's peripheral sits on: the bus of its enable register (RCC-050-bus-clock-gating,
        /// RCC-111-extra-clock-gating).
        fn bus(self) -> Bus {
            match self {
                Self::Gpdma1
                | Self::Flash
                | Self::Gpioa
                | Self::Pwr
                | Self::Gpiob
                | Self::Gpioc
                | Self::Gpiod
                | Self::Gpioe
                | Self::Gpiof
                | Self::Gpiog
                | Self::Gpioh
                | Self::Gpioi
                | Self::Aes => Bus::Ahb,
                Self::Tim2 | Self::Tim3 | Self::Tim4 | Self::Usart3 | Self::Uart4 => Bus::Apb1,
                Self::Usart1 => Bus::Apb2,
            }
        }
    }

    /// The bus a gated peripheral's registers sit on; its clock counts the turn-on latency of the gate
    /// (RCC-051-clock-enable-latency).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Bus {
        /// The AHB, clocked by `hclk`.
        Ahb,
        /// The APB1, clocked by `pclk1`.
        Apb1,
        /// The APB2, clocked by `pclk2`.
        Apb2,
    }

    /// Whether each gated line runs at power-on and after a system reset (`BusGate` order): only FLASH's, whose enable
    /// bit resets to 1 (RCC-050-bus-clock-gating, RCC-054-board-clock-wiring).
    const GATES_AT_POWER_ON: [bool; GATES] = [
        false, // Gpdma1
        true,  // Flash: the reset value of RCC_AHB1ENR.FLASHEN (SVD)
        false, // Gpioa
        false, // Tim2
        false, // Tim3
        false, // Tim4
        false, // Usart1
        false, // Pwr
        false, // Gpiob
        false, // Gpioc
        false, // Gpiod
        false, // Gpioe
        false, // Gpiof
        false, // Gpiog
        false, // Gpioh
        false, // Gpioi
        false, // Aes
        false, // Usart3
        false, // Uart4
    ];

    /// A turn-on of a gated line: 2 cycles of the bus clock after the enable bit was set
    /// (RCC-051-clock-enable-latency).
    const TURN_ON_CYCLES: u64 = 2;

    /// A turn-off of a gated line, an MSIS range change, an `RSTR` bit change and a ready-flag change of the
    /// core and the backup domain: 1 `hclk` cycle after the write (RCC-052-clock-disable-latency, RCC-063-msi-range,
    /// RCC-077-rstr-assert, RCC-087-rstr-release, RCC-092-lserdy-set, RCC-096-lsesysrdy-clear,
    /// RCC-097-hsi48rdy-set..RCC-101-pll1rdy-clear).
    const HCLK_LATENCY: u64 = 1;

    /// `LSERDY` goes low 6 `lse` cycles after LSEON is cleared (RCC-094-lserdy-clear).
    const LSERDY_OFF_CYCLES: u64 = 6;

    /// `LSESYSRDY` sets 2 `lse` cycles after LSESYSEN is set with LSERDY = 1 (RCC-095-lsesysrdy-set).
    const LSESYSRDY_CYCLES: u64 = 2;

    /// The `SysTick` reference divider: `hclk` / 8 (RCC-044-systick-ref-clock).
    const SYSTICK_DIV: u32 = 8;

    /// Picoseconds per microsecond: an `(n, m)` ratio of the root clock is `n · 10^12 / m` Hz, so `n · 10^6 / m` MHz.
    const PS_PER_US: u128 = 1_000_000;

    /// A clock line of a stub source that never runs in v1: no edge.
    fn off() -> Clock {
        Clock::root().gate(ClockEnable::Disabled)
    }

    /// The earliest pending edge count of the gates `select` picks, in `pending` (`BusGate` order).
    fn earliest(pending: &[Option<u64>; GATES], select: impl Fn(BusGate) -> bool) -> Option<u64> {
        BusGate::ALL
            .into_iter()
            .zip(pending)
            .filter(|&(gate, _)| select(gate))
            .filter_map(|(_, entry)| *entry)
            .min()
    }

    /// Which gates `select` picks have their entry of `pending` (`BusGate` order) due by edge `reached`; those are
    /// no longer pending.
    fn take_due(
        pending: &mut [Option<u64>; GATES],
        reached: u64,
        select: impl Fn(BusGate) -> bool,
    ) -> [bool; GATES] {
        let mut due = [false; GATES];
        for ((gate, entry), due) in BusGate::ALL
            .into_iter()
            .zip(pending.iter_mut())
            .zip(&mut due)
        {
            *due = select(gate) && entry.is_some_and(|count| count <= reached);
            if *due {
                *entry = None;
            }
        }
        due
    }

    /// Whether the frequency `n · 10^6 / den` MHz lies within `lo..=hi` MHz.
    fn in_mhz(n: u128, den: u128, lo: u128, hi: u128) -> bool {
        (lo * den..=hi * den).contains(&(n * PS_PER_US))
    }

    struct Model {
        /// The system reset line (RCC-010-system-reset).
        pub reset: Sampled<ResetLine>,
        /// The board's LSE crystal: the time base of the LSE ready flags (RCC-092-lserdy-set..RCC-096-lsesysrdy-clear,
        /// RCC-117-lsesysen-before-lserdy, RCC-118-lseon-clear-sysrdy).
        pub lse: Polled<Clock>,
        /// The backup-domain write enable `PWR_DBPR.DBP`, driven by the PWR model; unconnected is low
        /// (RCC-027-bdcr-privcfgr-power-on, RCC-090-bdcr-dbp-gate).
        pub dbp: Polled<Level>,
        /// Whether each gated clock line runs (`BusGate` order): follows the enable bit after the latency of
        /// RCC-051-clock-enable-latency / RCC-052-clock-disable-latency, not the register (RCC-050-bus-clock-gating).
        #[default(GATES_AT_POWER_ON)]
        gate_on: State<[bool; GATES]>,
        /// The pending turn-on of each gated line (`BusGate` order): the edge of its bus clock (`BusGate::bus`) it is due
        /// at (RCC-051-clock-enable-latency); then the line takes the enable bit's value. One change per line is
        /// pending: a turn-on cancels the turn-off.
        gate_on_at: State<[Option<u64>; GATES]>,
        /// The pending turn-off of each gated line (`BusGate` order): its `hclk` edge (RCC-052-clock-disable-latency); a
        /// turn-off cancels the turn-on.
        gate_off: State<[Option<u64>; GATES]>,
        /// The pending ready-flag changes of the core domain, 1 `hclk` cycle after the write (RCC-097-hsi48rdy-set,
        /// RCC-098-hsi48rdy-clear, RCC-099-pll1rdy-set, RCC-101-pll1rdy-clear): their `hclk` edge; then each flag
        /// takes the value its control bit implies.
        // eager: the change applies the control bits as they are at the edge, and PLL1RDY moves the clock tree
        // (`pll1_on`, `SWS`) in the same action; a read-side closed form would replay every write since
        // (RCC-097-hsi48rdy-set timing rule, OPEN-T-RCC-1).
        flags_at: State<Option<u64>>,
        /// The instant of the pending backup-domain flag change, 1 `hclk` cycle after the write as `hclk` ran then
        /// (RCC-092-lserdy-set, RCC-096-lsesysrdy-clear): then `LSERDY` and `LSESYSRDY` take the values their
        /// control bits imply. A system reset neither drops nor moves it: it restarts `hclk`, not the backup domain
        /// (RCC-010-system-reset; decisions.md "A system reset during the LSE ready latency").
        // eager: the change applies the control bits as they are at the instant and starts `lsesysrdy_at`, see
        // `flags_at` (RCC-092-lserdy-set, RCC-095-lsesysrdy-set, RCC-096-lsesysrdy-clear).
        #[survives(System)]
        lse_flags_at: Stamp,
        /// The pending fall of `LSERDY` (and with it `LSESYSRDY`), 6 `lse` edges after LSEON is cleared
        /// (RCC-094-lserdy-clear, RCC-118-lseon-clear-sysrdy); a system reset keeps it (RCC-010-system-reset).
        // eager: the fall applies only if LSEON is still clear at the edge, see `flags_at` (RCC-094-lserdy-clear).
        #[survives(System)]
        lserdy_off_at: State<Option<u64>>,
        /// The pending rise of `LSESYSRDY`, 2 `lse` edges after LSESYSEN and LSERDY are both set
        /// (RCC-095-lsesysrdy-set, RCC-117-lsesysen-before-lserdy); a system reset keeps it (RCC-010-system-reset).
        // eager: the rise applies only if LSESYSEN and LSERDY are still set at the edge, see `flags_at`
        // (RCC-095-lsesysrdy-set).
        #[survives(System)]
        lsesysrdy_at: State<Option<u64>>,
        /// The MSIS range (RCC-063-msi-range): follows the selected range register after the latency of
        /// RCC-063-msi-range.
        #[default(MSIS_RESET_RANGE)]
        msis: State<u32>,
        /// The pending MSIS range change: its `hclk` edge; then MSIS takes the selected range.
        msis_at: State<Option<u64>>,
        /// Whether the `pll1_r_ck` line runs (RCC-102-pll1-r-output, RCC-103-pll1-r-off): `PLL1RDY`, `PLL1REN` and an
        /// entry clock. It changes with `PLL1RDY` / `PLL1REN` (`flags_at`) and with the reference (`msis_at`), never
        /// with the register alone, so it is settled in those two actions.
        pll1_on: State<bool>,
        /// Whether each peripheral reset output (`BusGate` order) is driven by its `RSTR` bit: follows the bit 1 `hclk`
        /// cycle after the write (RCC-077-rstr-assert, RCC-087-rstr-release), not the register.
        rst_on: State<[bool; GATES]>,
        /// The pending change of the peripheral reset outputs: its `hclk` edge; then `rst_on` takes the `RSTR` bits.
        rst_at: State<Option<u64>>,
        /// `CR.HSI48RDY`: follows `HSI48ON` 1 `hclk` cycle after its write (RCC-097-hsi48rdy-set,
        /// RCC-098-hsi48rdy-clear).
        hsi48_ready: State<bool>,
        /// `CR.PLL1RDY`: follows `PLL1ON` with an entry clock 1 `hclk` cycle after its write (RCC-099-pll1rdy-set,
        /// RCC-101-pll1rdy-clear).
        pll1_ready: State<bool>,
        /// `CFGR1.SWS` = 11: the system clock runs on PLL1, else on MSIS
        /// (RCC-106-switch-to-pll1..RCC-108-switch-to-msis; HSI16 and HSE never run in v1).
        sysclk_on_pll1: State<bool>,
        /// `BDCR.LSERDY` (RCC-092-lserdy-set..RCC-094-lserdy-clear): a backup-domain bit, which no system reset
        /// affects.
        #[survives(System)]
        lse_ready: State<bool>,
        /// `BDCR.LSESYSRDY` (RCC-095-lsesysrdy-set, RCC-096-lsesysrdy-clear): a backup-domain bit, which no system
        /// reset affects.
        #[survives(System)]
        lsesys_ready: State<bool>,
    }

    impl Model {
        /// The system reset: every register and clock line returns to its reset value, except the `CSR` reset flags
        /// (bits 31:25, reset by power reset only), `CR.HSEBYP`, `CR.HSEEXT` and `BDCR` (no internal or external
        /// reset affects it), which the register list and the cells mark to survive (RCC-010-system-reset).
        ///
        /// [RM0456 r7 §11.3.2 p.484; §11.8.50 p.600; §11.8.49 p.597]
        #[on(reset)]
        fn system_reset(&mut self) {
            if self.reset.is_asserted() {
                self.reset(Reset::System);
            }
        }

        /// The MSIS oscillator (RCC-063-msi-range): the active range's frequency. A `SWS` arm, so it keeps its own
        /// edges while PLL1 runs the system clock.
        #[continuous]
        fn msis(&self) -> Clock {
            msis_clock(*self.msis)
        }

        /// The system clock line: PLL1 R while `SWS` = 11, else MSIS (RCC-040-sysclk-reset, RCC-063-msi-range,
        /// RCC-106-switch-to-pll1..RCC-108-switch-to-msis). The HSI16 and HSE sources are stubs
        /// (RCC-069-sysclk-switch).
        #[continuous]
        pub fn sysclk(&self) -> Clock {
            let selected = if *self.sysclk_on_pll1 {
                self.pll1_r_ck()
            } else {
                self.msis()
            };
            selected.into()
        }

        /// The AHB clock line: core, memories, DMA (RCC-041-hclk-divider). `sysclk` not divided (`HPRE` decoding:
        /// RCC-060-hpre-decode, stub).
        #[continuous]
        pub fn hclk(&self) -> Clock {
            self.sysclk().into()
        }

        /// The APB1 clock line (RCC-042-pclk-dividers). `hclk` not divided (`PPRE1` decoding: RCC-061-ppre-decode,
        /// stub).
        #[continuous]
        pub fn pclk1(&self) -> Clock {
            self.hclk().into()
        }

        /// The APB2 clock line (RCC-042-pclk-dividers). `hclk` not divided (`PPRE2` decoding: RCC-061-ppre-decode,
        /// stub).
        #[continuous]
        pub fn pclk2(&self) -> Clock {
            self.hclk().into()
        }

        /// The APB3 clock line (RCC-042-pclk-dividers). `hclk` not divided (`PPRE3` decoding: RCC-061-ppre-decode,
        /// stub).
        #[continuous]
        pub fn pclk3(&self) -> Clock {
            self.hclk().into()
        }

        /// The `SysTick` reference clock line: `hclk` / 8 (`SYSTICKSEL` = 00, RCC-044-systick-ref-clock; LSI and
        /// LSE: RCC-072-systicksel-decode, stub).
        #[continuous]
        pub fn systick_ref_ck(&self) -> Clock {
            self.hclk().divide(SYSTICK_DIV)
        }

        /// The HSI16 oscillator line (stub, RCC-064-hsi16-oscillator): never ready in v1, off.
        #[continuous]
        pub fn hsi16(&self) -> Clock {
            off()
        }

        /// The PLL1 R output line (RCC-102-pll1-r-output, RCC-103-pll1-r-off): while it runs (`pll1_on`), the MSIS
        /// reference `/ (M + 1) × (N + 1)`, then the R divider `/ (R + 1)`; else no clock at all, whatever MSIS
        /// does, as the PLL is not locked or its R output is disabled. A `SWS` arm. The lock starts the PLL's grid
        /// at the reference's edge it locks on. While PLL1 is on or ready its dividers are locked
        /// (RCC-104-pll1cfgr-lock, RCC-105-pll1divr-lock), so they never change while it runs. `PLL1FRACEN` is not
        /// modeled (the fraction is ignored).
        ///
        /// [RM0456 r7 §11.4.6 pp.494-495]
        #[continuous]
        pub fn pll1_r_ck(&self) -> Clock {
            if !*self.pll1_on {
                return off();
            }
            let (m, n, r) = self.pll1_dividers();
            self.msis()
                .ratio(u64::from(n) + 1, u64::from(m) + 1)
                .divide(r + 1)
        }

        /// The PLL1 P output line (stub, RCC-068-pll-vco-frequency): off.
        #[continuous]
        pub fn pll1_p_ck(&self) -> Clock {
            off()
        }

        /// The PLL1 Q output line (stub, RCC-068-pll-vco-frequency): off.
        #[continuous]
        pub fn pll1_q_ck(&self) -> Clock {
            off()
        }

        /// The MCO pin clock line (stub, RCC-082-mco-output): off.
        #[continuous]
        pub fn mco(&self) -> Clock {
            off()
        }

        /// The GPDMA1 bus clock, `hclk` gated by AHB1ENR.GPDMA1EN (RCC-050-bus-clock-gating).
        #[continuous]
        pub fn gpdma1_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpdma1)
        }

        /// The FLASH bus clock, `hclk` gated by AHB1ENR.FLASHEN (reset value 1: on from power-on;
        /// RCC-050-bus-clock-gating, RCC-054-board-clock-wiring).
        ///
        /// [RM0456 r7 §11.8.29 bit 8 p.556]
        #[continuous]
        pub fn flash_hclk(&self) -> Clock {
            self.bus_line(BusGate::Flash)
        }

        /// The GPIOA bus clock, `hclk` gated by AHB2ENR1.GPIOAEN (RCC-050-bus-clock-gating).
        #[continuous]
        pub fn gpioa_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpioa)
        }

        /// The TIM2 bus clock, `pclk1` gated by APB1ENR1.TIM2EN (RCC-050-bus-clock-gating).
        #[continuous]
        pub fn tim2_pclk(&self) -> Clock {
            self.bus_line(BusGate::Tim2)
        }

        /// The TIM3 bus clock, `pclk1` gated by APB1ENR1.TIM3EN (RCC-050-bus-clock-gating).
        #[continuous]
        pub fn tim3_pclk(&self) -> Clock {
            self.bus_line(BusGate::Tim3)
        }

        /// The TIM4 bus clock, `pclk1` gated by APB1ENR1.TIM4EN (RCC-050-bus-clock-gating).
        #[continuous]
        pub fn tim4_pclk(&self) -> Clock {
            self.bus_line(BusGate::Tim4)
        }

        /// The TIM2 counter clock, the APB1 timer clock gated by TIM2EN (RCC-043-timer-clock-x1,
        /// RCC-050-bus-clock-gating).
        #[continuous]
        pub fn tim2_ker_ck(&self) -> Clock {
            self.gated(BusGate::Tim2, self.apb1_timer_clock())
        }

        /// The TIM3 counter clock, the APB1 timer clock gated by TIM3EN (RCC-043-timer-clock-x1,
        /// RCC-050-bus-clock-gating).
        #[continuous]
        pub fn tim3_ker_ck(&self) -> Clock {
            self.gated(BusGate::Tim3, self.apb1_timer_clock())
        }

        /// The TIM4 counter clock, the APB1 timer clock gated by TIM4EN (RCC-043-timer-clock-x1,
        /// RCC-050-bus-clock-gating).
        #[continuous]
        pub fn tim4_ker_ck(&self) -> Clock {
            self.gated(BusGate::Tim4, self.apb1_timer_clock())
        }

        /// The USART1 bus clock, `pclk2` gated by APB2ENR.USART1EN (RCC-050-bus-clock-gating).
        #[continuous]
        pub fn usart1_pclk(&self) -> Clock {
            self.bus_line(BusGate::Usart1)
        }

        /// The USART1 kernel clock, selected by CCIPR1.USART1SEL (00: `pclk2`) and gated by USART1EN
        /// (RCC-045-usart1-kernel-clock, RCC-053-usart1-kernel-gate).
        #[continuous]
        pub fn usart1_ker_ck(&self) -> Clock {
            self.gated(BusGate::Usart1, self.pclk2())
        }

        /// The bus clock `pwr_hclk`, `hclk` gated by AHB3ENR.PWREN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn pwr_hclk(&self) -> Clock {
            self.bus_line(BusGate::Pwr)
        }

        /// The bus clock `gpiob_hclk`, `hclk` gated by AHB2ENR1.GPIOBEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn gpiob_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpiob)
        }

        /// The bus clock `gpioc_hclk`, `hclk` gated by AHB2ENR1.GPIOCEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn gpioc_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpioc)
        }

        /// The bus clock `gpiod_hclk`, `hclk` gated by AHB2ENR1.GPIODEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn gpiod_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpiod)
        }

        /// The bus clock `gpioe_hclk`, `hclk` gated by AHB2ENR1.GPIOEEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn gpioe_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpioe)
        }

        /// The bus clock `gpiof_hclk`, `hclk` gated by AHB2ENR1.GPIOFEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn gpiof_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpiof)
        }

        /// The bus clock `gpiog_hclk`, `hclk` gated by AHB2ENR1.GPIOGEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn gpiog_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpiog)
        }

        /// The bus clock `gpioh_hclk`, `hclk` gated by AHB2ENR1.GPIOHEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn gpioh_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpioh)
        }

        /// The bus clock `gpioi_hclk`, `hclk` gated by AHB2ENR1.GPIOIEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn gpioi_hclk(&self) -> Clock {
            self.bus_line(BusGate::Gpioi)
        }

        /// The bus clock `aes_hclk`, `hclk` gated by AHB2ENR1.AESEN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn aes_hclk(&self) -> Clock {
            self.bus_line(BusGate::Aes)
        }

        /// The bus clock `usart3_pclk`, `pclk1` gated by APB1ENR1.USART3EN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn usart3_pclk(&self) -> Clock {
            self.bus_line(BusGate::Usart3)
        }

        /// The kernel clock `usart3_ker_ck`: `pclk1` while USART3SEL = 00, gated by APB1ENR1.USART3EN
        /// (RCC-114-usart3-uart4-kernel).
        #[continuous]
        pub fn usart3_ker_ck(&self) -> Clock {
            self.gated(BusGate::Usart3, self.pclk1())
        }

        /// The bus clock `uart4_pclk`, `pclk1` gated by APB1ENR1.UART4EN (RCC-111-extra-clock-gating).
        #[continuous]
        pub fn uart4_pclk(&self) -> Clock {
            self.bus_line(BusGate::Uart4)
        }

        /// The kernel clock `uart4_ker_ck`: `pclk1` while UART4SEL = 00, gated by APB1ENR1.UART4EN
        /// (RCC-114-usart3-uart4-kernel).
        #[continuous]
        pub fn uart4_ker_ck(&self) -> Clock {
            self.gated(BusGate::Uart4, self.pclk1())
        }

        /// The clock interrupt line (stub, RCC-076-ready-interrupts): low.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::Low
        }

        /// The GPIOA peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpioa_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpioa)
        }

        /// The GPDMA1 peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpdma1_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpdma1)
        }

        /// The TIM2 peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn tim2_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Tim2)
        }

        /// The TIM3 peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn tim3_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Tim3)
        }

        /// The TIM4 peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn tim4_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Tim4)
        }

        /// The USART1 peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn usart1_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Usart1)
        }

        /// The GPIOB peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpiob_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpiob)
        }

        /// The GPIOC peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpioc_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpioc)
        }

        /// The GPIOD peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpiod_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpiod)
        }

        /// The GPIOE peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpioe_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpioe)
        }

        /// The GPIOF peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpiof_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpiof)
        }

        /// The GPIOG peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpiog_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpiog)
        }

        /// The GPIOH peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpioh_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpioh)
        }

        /// The GPIOI peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn gpioi_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Gpioi)
        }

        /// The USART3 peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn usart3_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Usart3)
        }

        /// The UART4 peripheral reset line (RCC-077-rstr-assert, RCC-088-system-reset-or).
        #[must_use]
        pub fn uart4_rst(&self) -> ResetLine {
            self.periph_reset(BusGate::Uart4)
        }

        /// Turn-ons of gated AHB lines are due (RCC-051-clock-enable-latency).
        #[on(due(self.hclk(), earliest(&self.gate_on_at, |gate| gate.bus() == Bus::Ahb)))]
        fn ahb_on_due(&mut self, fx: &mut Effects) {
            self.turn_ons_due(fx, Bus::Ahb);
        }

        /// Turn-ons of gated APB1 lines are due (RCC-051-clock-enable-latency).
        #[on(due(self.pclk1(), earliest(&self.gate_on_at, |gate| gate.bus() == Bus::Apb1)))]
        fn apb1_on_due(&mut self, fx: &mut Effects) {
            self.turn_ons_due(fx, Bus::Apb1);
        }

        /// Turn-ons of gated APB2 lines are due (RCC-051-clock-enable-latency).
        #[on(due(self.pclk2(), earliest(&self.gate_on_at, |gate| gate.bus() == Bus::Apb2)))]
        fn apb2_on_due(&mut self, fx: &mut Effects) {
            self.turn_ons_due(fx, Bus::Apb2);
        }

        /// Turn-offs of gated lines are due (RCC-052-clock-disable-latency).
        #[on(due(self.hclk(), earliest(&self.gate_off, |_| true)))]
        fn gate_off_due(&mut self, fx: &mut Effects) {
            let reached = fx.value(&self.hclk());
            let due = take_due(&mut self.gate_off, reached, |_| true);
            self.gates_due(&due);
        }

        /// A ready-flag change of the core domain is due: `HSI48RDY` follows `HSI48ON`, `PLL1RDY` follows `PLL1ON`
        /// with an entry clock (RCC-097-hsi48rdy-set..RCC-101-pll1rdy-clear).
        #[on(due(self.hclk(), *self.flags_at))]
        fn flags_due(&mut self, fx: &mut Effects) {
            *self.flags_at = None;
            *self.hsi48_ready = (*self.rcc_cr.hsi48on).into();
            let pll1on = bool::from(*self.rcc_cr.pll1on);
            let entry = self.pll1_entry().filter(|_| pll1on);
            if let Some(entry) = entry.filter(|_| !*self.pll1_ready) {
                self.warn_pll1_limits(fx, entry);
            }
            *self.pll1_ready = entry.is_some();
            self.settle_pll1();
        }

        /// A backup-domain flag change is due: `LSERDY` rises if LSEON is set and the `lse` input runs
        /// (RCC-092-lserdy-set, RCC-093-lserdy-no-source), `LSESYSRDY` falls with LSESYSEN (RCC-096-lsesysrdy-clear).
        #[on(Step::events(&self.lse_flags_at))]
        fn lse_flags_due(&mut self, fx: &mut Effects) {
            let lsesysen = bool::from(*self.rcc_bdcr.lsesysen);
            let rising =
                bool::from(*self.rcc_bdcr.lseon) && !*self.lse_ready && self.lse.freq().is_some();
            if rising {
                *self.lse_ready = true;
            }
            if !lsesysen {
                *self.lsesys_ready = false;
            }
            if rising && lsesysen {
                *self.lsesysrdy_at = Some(self.lse_latency(fx, LSESYSRDY_CYCLES));
            }
        }

        /// `LSERDY` falls with LSEON = 0 and takes `LSESYSRDY` with it (RCC-094-lserdy-clear,
        /// RCC-118-lseon-clear-sysrdy).
        #[on(due(*self.lse, *self.lserdy_off_at))]
        fn lserdy_off(&mut self) {
            *self.lserdy_off_at = None;
            if !bool::from(*self.rcc_bdcr.lseon) {
                *self.lse_ready = false;
                *self.lsesys_ready = false;
            }
        }

        /// `LSESYSRDY` rises while LSESYSEN and LSERDY are set (RCC-095-lsesysrdy-set,
        /// RCC-117-lsesysen-before-lserdy).
        #[on(due(*self.lse, *self.lsesysrdy_at))]
        fn lsesysrdy_on(&mut self) {
            *self.lsesysrdy_at = None;
            if bool::from(*self.rcc_bdcr.lsesysen) && *self.lse_ready {
                *self.lsesys_ready = true;
            }
        }

        /// A range change of MSIS is due: MSIS takes the range selected now (RCC-063-msi-range). A locked PLL1
        /// follows its new reference in the same instant, with a trace warning (RCC-102-pll1-r-output, HW-CHECK).
        #[on(due(self.hclk(), *self.msis_at))]
        fn msis_due(&mut self, fx: &mut Effects) {
            *self.msis_at = None;
            let before = *self.msis;
            let range = *self.rcc_icscr1.msisrange as u32;
            *self.msis = self.selected_msis((*self.rcc_icscr1.msirgsel).into(), range);
            let locked = *self.pll1_ready && *self.msis != before;
            if let Some(entry) = self.pll1_entry().filter(|_| locked) {
                fx.warn(RccWarning::Pll1ReferenceChangedWhileLocked);
                self.warn_pll1_limits(fx, entry);
            }
            self.settle_pll1();
        }

        /// A change of the peripheral reset outputs is due: each takes its `RSTR` bit (RCC-077-rstr-assert,
        /// RCC-087-rstr-release).
        #[on(due(self.hclk(), *self.rst_at))]
        fn rst_due(&mut self) {
            *self.rst_at = None;
            let rst_on = BusGate::ALL.map(|gate| self.gate_in_reset(gate));
            *self.rst_on = rst_on;
        }

        /// `ICSCR1.MSIRGSEL` is set-only (`rw` + `w1s`): a 0 keeps it. A write that changes the selected MSIS range
        /// takes effect 1 `hclk` cycle later (RCC-063-msi-range).
        ///
        /// [RM0456 r7 §11.8.2 bit 23 p.517]
        #[write(RCC_ICSCR1.MSIRGSEL)]
        fn msirgsel(&mut self, fx: &mut Effects, req: FieldWrite<RccIcscr1, bool>) {
            self.icscr1_written(fx, req.register(), req.lanes());
            if req.written() {
                *self.rcc_icscr1.msirgsel = RccIcscr1Msirgsel::B0x1;
            }
        }

        /// `ICSCR1.MSISRANGE`: a write that changes the selected MSIS range takes effect 1 `hclk` cycle later
        /// (RCC-063-msi-range).
        ///
        /// [RM0456 r7 §11.8.2 bits 31:28 pp.516-517]
        #[write(RCC_ICSCR1.MSISRANGE)]
        fn msisrange(&mut self, fx: &mut Effects, req: FieldWrite<RccIcscr1, RccIcscr1Msisrange>) {
            self.icscr1_written(fx, req.register(), req.lanes());
            *self.rcc_icscr1.msisrange = req.written();
        }

        /// `AHB1ENR.GPDMA1EN` changes the `gpdma1_hclk` line (RCC-050-bus-clock-gating).
        #[write(RCC_AHB1ENR.GPDMA1EN)]
        fn gpdma1en(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb1enr, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpdma1, en);
            *self.rcc_ahb1enr.gpdma1en = en.into();
        }

        /// `AHB1ENR.FLASHEN` changes the `flash_hclk` line (RCC-050-bus-clock-gating, RCC-054-board-clock-wiring).
        #[write(RCC_AHB1ENR.FLASHEN)]
        fn flashen(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb1enr, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Flash, en);
            *self.rcc_ahb1enr.flashen = en.into();
        }

        /// `AHB2ENR1.GPIOAEN` changes the `gpioa_hclk` line (RCC-050-bus-clock-gating).
        #[write(RCC_AHB2ENR1.GPIOAEN)]
        fn gpioaen(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpioa, en);
            *self.rcc_ahb2enr1.gpioaen = en.into();
        }

        /// `AHB2ENR1.GPIOBEN` changes the `gpiob_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.GPIOBEN)]
        fn gpioben(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpiob, en);
            *self.rcc_ahb2enr1.gpioben = en.into();
        }

        /// `AHB2ENR1.GPIOCEN` changes the `gpioc_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.GPIOCEN)]
        fn gpiocen(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpioc, en);
            *self.rcc_ahb2enr1.gpiocen = en.into();
        }

        /// `AHB2ENR1.GPIODEN` changes the `gpiod_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.GPIODEN)]
        fn gpioden(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpiod, en);
            *self.rcc_ahb2enr1.gpioden = en.into();
        }

        /// `AHB2ENR1.GPIOEEN` changes the `gpioe_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.GPIOEEN)]
        fn gpioeen(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpioe, en);
            *self.rcc_ahb2enr1.gpioeen = en.into();
        }

        /// `AHB2ENR1.GPIOFEN` changes the `gpiof_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.GPIOFEN)]
        fn gpiofen(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpiof, en);
            *self.rcc_ahb2enr1.gpiofen = en.into();
        }

        /// `AHB2ENR1.GPIOGEN` changes the `gpiog_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.GPIOGEN)]
        fn gpiogen(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpiog, en);
            *self.rcc_ahb2enr1.gpiogen = en.into();
        }

        /// `AHB2ENR1.GPIOHEN` changes the `gpioh_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.GPIOHEN)]
        fn gpiohen(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpioh, en);
            *self.rcc_ahb2enr1.gpiohen = en.into();
        }

        /// `AHB2ENR1.GPIOIEN` changes the `gpioi_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.GPIOIEN)]
        fn gpioien(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Gpioi, en);
            *self.rcc_ahb2enr1.gpioien = en.into();
        }

        /// `AHB2ENR1.AESEN` changes the `aes_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB2ENR1.AESEN)]
        fn aesen(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Aes, en);
            *self.rcc_ahb2enr1.aesen = en.into();
        }

        /// `AHB3ENR.PWREN` changes the `pwr_hclk` line (RCC-111-extra-clock-gating).
        #[write(RCC_AHB3ENR.PWREN)]
        fn pwren(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb3enr, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Pwr, en);
            *self.rcc_ahb3enr.pwren = en.into();
        }

        /// `APB1ENR1.TIM2EN` changes the TIM2 lines (RCC-050-bus-clock-gating).
        #[write(RCC_APB1ENR1.TIM2EN)]
        fn tim2en(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Tim2, en);
            *self.rcc_apb1enr1.tim2en = en.into();
        }

        /// `APB1ENR1.TIM3EN` changes the TIM3 lines (RCC-050-bus-clock-gating).
        #[write(RCC_APB1ENR1.TIM3EN)]
        fn tim3en(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Tim3, en);
            *self.rcc_apb1enr1.tim3en = en.into();
        }

        /// `APB1ENR1.TIM4EN` changes the TIM4 lines (RCC-050-bus-clock-gating).
        #[write(RCC_APB1ENR1.TIM4EN)]
        fn tim4en(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Tim4, en);
            *self.rcc_apb1enr1.tim4en = en.into();
        }

        /// `APB1ENR1.USART3EN` changes the USART3 lines (RCC-111-extra-clock-gating).
        #[write(RCC_APB1ENR1.USART3EN)]
        fn usart3en(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Usart3, en);
            *self.rcc_apb1enr1.usart3en = en.into();
        }

        /// `APB1ENR1.UART4EN` changes the UART4 lines (RCC-111-extra-clock-gating).
        #[write(RCC_APB1ENR1.UART4EN)]
        fn uart4en(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1enr1, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Uart4, en);
            *self.rcc_apb1enr1.uart4en = en.into();
        }

        /// `APB2ENR.USART1EN` changes the USART1 lines (RCC-050-bus-clock-gating, RCC-053-usart1-kernel-gate).
        #[write(RCC_APB2ENR.USART1EN)]
        fn usart1en(&mut self, fx: &mut Effects, req: FieldWrite<RccApb2enr, bool>) {
            let en = req.written();
            self.enable_written(fx, BusGate::Usart1, en);
            *self.rcc_apb2enr.usart1en = en.into();
        }

        /// `AHB1RSTR.GPDMA1RST` drives `gpdma1_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB1RSTR.GPDMA1RST)]
        fn gpdma1rst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb1rstr, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpdma1, rst);
            *self.rcc_ahb1rstr.gpdma1rst = rst.into();
        }

        /// `AHB2RSTR1.GPIOARST` drives `gpioa_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIOARST)]
        fn gpioarst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpioa, rst);
            *self.rcc_ahb2rstr1.gpioarst = rst.into();
        }

        /// `AHB2RSTR1.GPIOBRST` drives `gpiob_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIOBRST)]
        fn gpiobrst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpiob, rst);
            *self.rcc_ahb2rstr1.gpiobrst = rst.into();
        }

        /// `AHB2RSTR1.GPIOCRST` drives `gpioc_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIOCRST)]
        fn gpiocrst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpioc, rst);
            *self.rcc_ahb2rstr1.gpiocrst = rst.into();
        }

        /// `AHB2RSTR1.GPIODRST` drives `gpiod_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIODRST)]
        fn gpiodrst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpiod, rst);
            *self.rcc_ahb2rstr1.gpiodrst = rst.into();
        }

        /// `AHB2RSTR1.GPIOERST` drives `gpioe_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIOERST)]
        fn gpioerst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpioe, rst);
            *self.rcc_ahb2rstr1.gpioerst = rst.into();
        }

        /// `AHB2RSTR1.GPIOFRST` drives `gpiof_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIOFRST)]
        fn gpiofrst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpiof, rst);
            *self.rcc_ahb2rstr1.gpiofrst = rst.into();
        }

        /// `AHB2RSTR1.GPIOGRST` drives `gpiog_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIOGRST)]
        fn gpiogrst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpiog, rst);
            *self.rcc_ahb2rstr1.gpiogrst = rst.into();
        }

        /// `AHB2RSTR1.GPIOHRST` drives `gpioh_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIOHRST)]
        fn gpiohrst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpioh, rst);
            *self.rcc_ahb2rstr1.gpiohrst = rst.into();
        }

        /// `AHB2RSTR1.GPIOIRST` drives `gpioi_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_AHB2RSTR1.GPIOIRST)]
        fn gpioirst(&mut self, fx: &mut Effects, req: FieldWrite<RccAhb2rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Gpioi, rst);
            *self.rcc_ahb2rstr1.gpioirst = rst.into();
        }

        /// `APB1RSTR1.TIM2RST` drives `tim2_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_APB1RSTR1.TIM2RST)]
        fn tim2rst(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Tim2, rst);
            *self.rcc_apb1rstr1.tim2rst = rst.into();
        }

        /// `APB1RSTR1.TIM3RST` drives `tim3_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_APB1RSTR1.TIM3RST)]
        fn tim3rst(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Tim3, rst);
            *self.rcc_apb1rstr1.tim3rst = rst.into();
        }

        /// `APB1RSTR1.TIM4RST` drives `tim4_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_APB1RSTR1.TIM4RST)]
        fn tim4rst(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Tim4, rst);
            *self.rcc_apb1rstr1.tim4rst = rst.into();
        }

        /// `APB1RSTR1.USART3RST` drives `usart3_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_APB1RSTR1.USART3RST)]
        fn usart3rst(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Usart3, rst);
            *self.rcc_apb1rstr1.usart3rst = rst.into();
        }

        /// `APB1RSTR1.UART4RST` drives `uart4_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_APB1RSTR1.UART4RST)]
        fn uart4rst(&mut self, fx: &mut Effects, req: FieldWrite<RccApb1rstr1, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Uart4, rst);
            *self.rcc_apb1rstr1.uart4rst = rst.into();
        }

        /// `APB2RSTR.USART1RST` drives `usart1_rst` (RCC-077-rstr-assert, RCC-087-rstr-release).
        #[write(RCC_APB2RSTR.USART1RST)]
        fn usart1rst(&mut self, fx: &mut Effects, req: FieldWrite<RccApb2rstr, bool>) {
            let rst = req.written();
            self.rstr_written(fx, BusGate::Usart1, rst);
            *self.rcc_apb2rstr.usart1rst = rst.into();
        }

        /// `CSR.MSIKSRANGE` changes only while `ICSCR1.MSIRGSEL` = 1; it is used after a Standby exit only
        /// (RCC-007-csr-range-write-gate).
        ///
        /// [RM0456 r7 §11.8.50 bits 11:8 p.601]
        #[write(RCC_CSR.MSIKSRANGE)]
        fn msiksrange(&mut self, req: FieldWrite<RccCsr, u8>) {
            if bool::from(*self.rcc_icscr1.msirgsel) {
                *self.rcc_csr.msiksrange = req.written();
            }
        }

        /// `CSR.MSISSRANGE` changes only while `ICSCR1.MSIRGSEL` = 1; it is used after a Standby exit only, so the
        /// running MSI frequency does not change (RCC-007-csr-range-write-gate).
        ///
        /// [RM0456 r7 §11.8.50 bits 15:12 p.601]
        #[write(RCC_CSR.MSISSRANGE)]
        fn msissrange(&mut self, req: FieldWrite<RccCsr, u8>) {
            if bool::from(*self.rcc_icscr1.msirgsel) {
                *self.rcc_csr.msissrange = req.written();
            }
        }

        /// `CR.HSI48RDY`: follows `HSI48ON` one `hclk` cycle after its write (RCC-097-hsi48rdy-set,
        /// RCC-098-hsi48rdy-clear).
        ///
        /// [RM0456 r7 §11.8.1 bit 13 p.514]
        #[read(RCC_CR.HSI48RDY)]
        fn hsi48rdy(&self) -> bool {
            *self.hsi48_ready
        }

        /// `CR.PLL1RDY`: follows `PLL1ON` one `hclk` cycle after its write, while PLL1 has an entry clock
        /// (RCC-099-pll1rdy-set, RCC-100-pll1-no-input, RCC-101-pll1rdy-clear).
        ///
        /// [RM0456 r7 §11.8.1 bit 25 p.513]
        #[read(RCC_CR.PLL1RDY)]
        fn pll1rdy(&self) -> bool {
            *self.pll1_ready
        }

        /// `CR.HSI48ON`: a change reaches `HSI48RDY` one `hclk` cycle later (RCC-097-hsi48rdy-set,
        /// RCC-098-hsi48rdy-clear).
        ///
        /// [RM0456 r7 §11.8.1 bit 12 p.514]
        #[write(RCC_CR.HSI48ON)]
        fn hsi48on(&mut self, fx: &mut Effects, req: FieldWrite<RccCr, bool>) {
            let on = req.written();
            if on != bool::from(*self.rcc_cr.hsi48on) {
                *self.flags_at = Some(self.hclk_latency(fx));
            }
            *self.rcc_cr.hsi48on = on.into();
        }

        /// `CR.PLL1ON`: a change reaches `PLL1RDY` one `hclk` cycle later (RCC-099-pll1rdy-set,
        /// RCC-101-pll1rdy-clear); it stays 1 while PLL1 is the system clock (RCC-109-pll1on-held).
        ///
        /// [RM0456 r7 §11.8.1 bit 24 p.513]
        #[write(RCC_CR.PLL1ON)]
        fn pll1on(&mut self, fx: &mut Effects, req: FieldWrite<RccCr, bool>) {
            let on = req.written();
            let on = on || *self.sysclk_on_pll1;
            if on != bool::from(*self.rcc_cr.pll1on) {
                *self.flags_at = Some(self.hclk_latency(fx));
            }
            *self.rcc_cr.pll1on = on.into();
        }

        /// `CFGR1.SWS`: the source the system clock runs on, MSIS (00) or PLL1 (11)
        /// (RCC-106-switch-to-pll1..RCC-108-switch-to-msis).
        ///
        /// [RM0456 r7 §11.8.6 bits 3:2 p.522]
        #[read(RCC_CFGR1.SWS)]
        fn sws(&self) -> RccCfgr1Sws {
            if *self.sysclk_on_pll1 {
                RccCfgr1Sws::B0x3
            } else {
                RccCfgr1Sws::B0x0
            }
        }

        /// `CFGR1.SW`: a change switches `sysclk` and `SWS` one `hclk` cycle later, or when the selected source
        /// starts (RCC-106-switch-to-pll1..RCC-108-switch-to-msis).
        ///
        /// [RM0456 r7 §11.4.9 p.498; §11.8.6 pp.521-522]
        #[write(RCC_CFGR1.SW)]
        fn sw(&mut self, fx: &mut Effects, req: FieldWrite<RccCfgr1, RccCfgr1Sw>) {
            let sw = req.written();
            if sw != *self.rcc_cfgr1.sw {
                *self.flags_at = Some(self.hclk_latency(fx));
            }
            *self.rcc_cfgr1.sw = sw;
        }

        /// `PLL1CFGR.PLL1SRC` is ignored while PLL1 is on or ready (RCC-104-pll1cfgr-lock).
        ///
        /// [RM0456 r7 §11.8.9 bits 1:0 p.527]
        #[write(RCC_PLL1CFGR.PLL1SRC)]
        fn pll1src(&mut self, req: FieldWrite<RccPll1cfgr, RccPll1cfgrPll1src>) {
            if !self.pll1_busy() {
                *self.rcc_pll1cfgr.pll1src = req.written();
            }
        }

        /// `PLL1CFGR.PLL1RGE` is ignored while PLL1 is on or ready (RCC-104-pll1cfgr-lock).
        ///
        /// [RM0456 r7 §11.8.9 bits 3:2 p.527]
        #[write(RCC_PLL1CFGR.PLL1RGE)]
        fn pll1rge(&mut self, req: FieldWrite<RccPll1cfgr, u8>) {
            if !self.pll1_busy() {
                *self.rcc_pll1cfgr.pll1rge = req.written();
            }
        }

        /// `PLL1CFGR.PLL1M` is ignored while PLL1 is on or ready (RCC-104-pll1cfgr-lock).
        ///
        /// [RM0456 r7 §11.8.9 bits 11:8 p.526]
        #[write(RCC_PLL1CFGR.PLL1M)]
        fn pll1m(&mut self, req: FieldWrite<RccPll1cfgr, u8>) {
            if !self.pll1_busy() {
                *self.rcc_pll1cfgr.pll1m = req.written();
            }
        }

        /// `PLL1CFGR.PLL1MBOOST` is ignored while PLL1 is on or ready (RCC-104-pll1cfgr-lock).
        ///
        /// [RM0456 r7 §11.8.9 bits 15:12 p.526]
        #[write(RCC_PLL1CFGR.PLL1MBOOST)]
        fn pll1mboost(&mut self, req: FieldWrite<RccPll1cfgr, u8>) {
            if !self.pll1_busy() {
                *self.rcc_pll1cfgr.pll1mboost = req.written();
            }
        }

        /// `PLL1CFGR.PLL1REN` stays 1 while PLL1 is the system clock (RCC-110-pll1ren-held); a change acts one
        /// `hclk` cycle later (RCC-103-pll1-r-off).
        ///
        /// [RM0456 r7 §11.8.9 bit 18 p.525]
        #[write(RCC_PLL1CFGR.PLL1REN)]
        fn pll1ren(&mut self, fx: &mut Effects, req: FieldWrite<RccPll1cfgr, bool>) {
            let ren = req.written();
            let ren = ren || *self.sysclk_on_pll1;
            if ren != bool::from(*self.rcc_pll1cfgr.pll1ren) {
                *self.flags_at = Some(self.hclk_latency(fx));
            }
            *self.rcc_pll1cfgr.pll1ren = ren.into();
        }

        /// `PLL1DIVR.PLL1N` is ignored while PLL1 is on or ready (RCC-105-pll1divr-lock).
        ///
        /// [RM0456 r7 §11.8.12 pp.530-531]
        #[write(RCC_PLL1DIVR.PLL1N)]
        fn pll1n(&mut self, req: FieldWrite<RccPll1divr, u16>) {
            if !self.pll1_busy() {
                *self.rcc_pll1divr.pll1n = req.written();
            }
        }

        /// `PLL1DIVR.PLL1P` is ignored while PLL1 is on or ready (RCC-105-pll1divr-lock).
        ///
        /// [RM0456 r7 §11.8.12 pp.530-531]
        #[write(RCC_PLL1DIVR.PLL1P)]
        fn pll1p(&mut self, req: FieldWrite<RccPll1divr, u8>) {
            if !self.pll1_busy() {
                *self.rcc_pll1divr.pll1p = req.written();
            }
        }

        /// `PLL1DIVR.PLL1Q` is ignored while PLL1 is on or ready (RCC-105-pll1divr-lock).
        ///
        /// [RM0456 r7 §11.8.12 pp.530-531]
        #[write(RCC_PLL1DIVR.PLL1Q)]
        fn pll1q(&mut self, req: FieldWrite<RccPll1divr, u8>) {
            if !self.pll1_busy() {
                *self.rcc_pll1divr.pll1q = req.written();
            }
        }

        /// `PLL1DIVR.PLL1R` is ignored while PLL1 is on or ready (RCC-105-pll1divr-lock).
        ///
        /// [RM0456 r7 §11.8.12 pp.530-531]
        #[write(RCC_PLL1DIVR.PLL1R)]
        fn pll1r(&mut self, req: FieldWrite<RccPll1divr, u8>) {
            if !self.pll1_busy() {
                *self.rcc_pll1divr.pll1r = req.written();
            }
        }

        /// `BDCR.LSERDY` (RCC-092-lserdy-set..RCC-094-lserdy-clear).
        ///
        /// [RM0456 r7 §11.8.49 bit 1 p.599]
        #[read(RCC_BDCR.LSERDY)]
        fn lserdy(&self) -> bool {
            *self.lse_ready
        }

        /// `BDCR.LSESYSRDY` (RCC-095-lsesysrdy-set, RCC-096-lsesysrdy-clear).
        ///
        /// [RM0456 r7 §11.8.49 bit 11 p.598]
        #[read(RCC_BDCR.LSESYSRDY)]
        fn lsesysrdy(&self) -> bool {
            *self.lsesys_ready
        }

        /// `BDCR.LSEON`: a set starts `LSERDY` one `hclk` cycle later (RCC-092-lserdy-set), a clear ends it 6 `lse`
        /// cycles later (RCC-094-lserdy-clear) and warns while `LSESYSRDY` = 1 and the write keeps `LSESYSEN`
        /// (RCC-118-lseon-clear-sysrdy, HW-CHECK).
        ///
        /// [RM0456 r7 §11.8.49 bit 0 p.599]
        #[write(RCC_BDCR.LSEON)]
        fn lseon(&mut self, fx: &mut Effects, req: FieldWrite<RccBdcr, bool>) {
            let on = req.written();
            if !self.backup_writable() {
                return;
            }
            let was = bool::from(*self.rcc_bdcr.lseon);
            if on && !was {
                self.lse_flags_at
                    .record_after_edges(&self.hclk(), HCLK_LATENCY);
            }
            if !on && was {
                *self.lserdy_off_at = Some(self.lse_latency(fx, LSERDY_OFF_CYCLES));
                if req.register().lsesysen() == RccBdcrLsesysen::B0x1 && *self.lsesys_ready {
                    fx.warn(RccWarning::LseonClearedWhileSysReady);
                }
            }
            *self.rcc_bdcr.lseon = on.into();
        }

        /// `BDCR.LSEBYP`: ignored while LSEON or LSERDY is set (RCC-091-lse-config-lock).
        ///
        /// [RM0456 r7 §11.8.49 bit 2 p.599]
        #[write(RCC_BDCR.LSEBYP)]
        fn lsebyp(&mut self, req: FieldWrite<RccBdcr, RccBdcrLsebyp>) {
            if self.lse_config_writable() {
                *self.rcc_bdcr.lsebyp = req.written();
            }
        }

        /// `BDCR.LSEDRV`: ignored while LSEON or LSERDY is set (RCC-091-lse-config-lock).
        ///
        /// [RM0456 r7 §11.8.49 bits 4:3 p.599]
        #[write(RCC_BDCR.LSEDRV)]
        fn lsedrv(&mut self, req: FieldWrite<RccBdcr, RccBdcrLsedrv>) {
            if self.lse_config_writable() {
                *self.rcc_bdcr.lsedrv = req.written();
            }
        }

        /// `BDCR.LSECSSON`, behind the `dbp` gate (RCC-090-bdcr-dbp-gate).
        #[write(RCC_BDCR.LSECSSON)]
        fn lsecsson(&mut self, req: FieldWrite<RccBdcr, RccBdcrLsecsson>) {
            if self.backup_writable() {
                *self.rcc_bdcr.lsecsson = req.written();
            }
        }

        /// `BDCR.LSESYSEN`: a set starts `LSESYSRDY` 2 `lse` cycles later while `LSERDY` = 1
        /// (RCC-095-lsesysrdy-set), else warns (RCC-117-lsesysen-before-lserdy, HW-CHECK); a clear ends it one
        /// `hclk` cycle later (RCC-096-lsesysrdy-clear).
        ///
        /// [RM0456 r7 §11.8.49 bit 7 p.598]
        #[write(RCC_BDCR.LSESYSEN)]
        fn lsesysen(&mut self, fx: &mut Effects, req: FieldWrite<RccBdcr, bool>) {
            let en = req.written();
            if !self.backup_writable() {
                return;
            }
            let was = bool::from(*self.rcc_bdcr.lsesysen);
            if !en && was {
                self.lse_flags_at
                    .record_after_edges(&self.hclk(), HCLK_LATENCY);
            }
            if en && !was && *self.lse_ready {
                *self.lsesysrdy_at = Some(self.lse_latency(fx, LSESYSRDY_CYCLES));
            }
            if en && !was && !*self.lse_ready {
                fx.warn(RccWarning::LsesysenBeforeLseReady);
            }
            *self.rcc_bdcr.lsesysen = en.into();
        }

        /// `BDCR.RTCSEL`, behind the `dbp` gate (RCC-090-bdcr-dbp-gate).
        #[write(RCC_BDCR.RTCSEL)]
        fn rtcsel(&mut self, req: FieldWrite<RccBdcr, RccBdcrRtcsel>) {
            if self.backup_writable() {
                *self.rcc_bdcr.rtcsel = req.written();
            }
        }

        /// `BDCR.LSEGFON`: ignored while LSEON or LSERDY is set (RCC-091-lse-config-lock).
        ///
        /// [RM0456 r7 §11.8.49 bit 12 p.598]
        #[write(RCC_BDCR.LSEGFON)]
        fn lsegfon(&mut self, req: FieldWrite<RccBdcr, RccBdcrLsegfon>) {
            if self.lse_config_writable() {
                *self.rcc_bdcr.lsegfon = req.written();
            }
        }

        /// `BDCR.RTCEN`, behind the `dbp` gate (RCC-090-bdcr-dbp-gate).
        #[write(RCC_BDCR.RTCEN)]
        fn rtcen(&mut self, req: FieldWrite<RccBdcr, RccBdcrRtcen>) {
            if self.backup_writable() {
                *self.rcc_bdcr.rtcen = req.written();
            }
        }

        /// `BDCR.BDRST`, behind the `dbp` gate (RCC-090-bdcr-dbp-gate).
        #[write(RCC_BDCR.BDRST)]
        fn bdrst(&mut self, req: FieldWrite<RccBdcr, RccBdcrBdrst>) {
            if self.backup_writable() {
                *self.rcc_bdcr.bdrst = req.written();
            }
        }

        /// `BDCR.LSCOEN`, behind the `dbp` gate (RCC-090-bdcr-dbp-gate).
        #[write(RCC_BDCR.LSCOEN)]
        fn lscoen(&mut self, req: FieldWrite<RccBdcr, RccBdcrLscoen>) {
            if self.backup_writable() {
                *self.rcc_bdcr.lscoen = req.written();
            }
        }

        /// `BDCR.LSCOSEL`, behind the `dbp` gate (RCC-090-bdcr-dbp-gate).
        #[write(RCC_BDCR.LSCOSEL)]
        fn lscosel(&mut self, req: FieldWrite<RccBdcr, RccBdcrLscosel>) {
            if self.backup_writable() {
                *self.rcc_bdcr.lscosel = req.written();
            }
        }

        /// `BDCR.LSION`, behind the `dbp` gate (RCC-090-bdcr-dbp-gate).
        #[write(RCC_BDCR.LSION)]
        fn lsion(&mut self, req: FieldWrite<RccBdcr, RccBdcrLsion>) {
            if self.backup_writable() {
                *self.rcc_bdcr.lsion = req.written();
            }
        }

        /// `BDCR.LSIPREDIV`, behind the `dbp` gate (RCC-090-bdcr-dbp-gate).
        #[write(RCC_BDCR.LSIPREDIV)]
        fn lsiprediv(&mut self, req: FieldWrite<RccBdcr, RccBdcrLsiprediv>) {
            if self.backup_writable() {
                *self.rcc_bdcr.lsiprediv = req.written();
            }
        }

        /// `SECCFGR`: read as 0, writes ignored while TZEN = 0 (RCC-008-seccfgr-tzen0): the write stores nothing.
        ///
        /// [RM0456 r7 §11.8.51 p.602]
        #[write(RCC_SECCFGR)]
        fn seccfgr(&mut self) {}

        /// A write of `ICSCR1` (the written register `written`, in the bits `lanes`) that changes the selected MSIS
        /// range takes effect 1 `hclk` cycle later (RCC-063-msi-range): the selection of the fields as before the
        /// write against the one the write brings (`MSIRGSEL` set-only, `MSISRANGE` where the write covers its lane).
        /// One change is pending at a time: a second change inside that cycle supersedes the first. The CSR range
        /// cannot change while it is selected (RCC-007-csr-range-write-gate), so only `ICSCR1` writes change the
        /// selection. Both field methods call it; the second sees the same fields and sets the same edge.
        ///
        /// [RM0456 r7 §11.8.2 pp.516-517; timing convention item 1]
        fn icscr1_written(&mut self, fx: &mut Effects, written: RccIcscr1Written, lanes: u32) {
            let (sel, range) = (
                bool::from(*self.rcc_icscr1.msirgsel),
                *self.rcc_icscr1.msisrange as u32,
            );
            let new_sel = sel || bool::from(written.msirgsel());
            let new_range = if lanes & MSISRANGE_LANE == 0 {
                range
            } else {
                written.msisrange() as u32
            };
            if self.selected_msis(sel, range) != self.selected_msis(new_sel, new_range) {
                *self.msis_at = Some(self.hclk_latency(fx));
            }
        }

        /// Whether a bus write reaches `BDCR`: while the `dbp` input is high (RCC-027-bdcr-privcfgr-power-on,
        /// RCC-090-bdcr-dbp-gate).
        ///
        /// [RM0456 r7 §11.8.49 p.597; §10.10.11 p.458]
        fn backup_writable(&self) -> bool {
            *self.dbp == Level::High
        }

        /// Whether a bus write reaches `BDCR.LSEBYP`, `LSEDRV` and `LSEGFON`: through the `dbp` gate while LSEON and
        /// LSERDY are 0 before the write (RCC-091-lse-config-lock).
        ///
        /// [RM0456 r7 §11.8.49 pp.598-599]
        fn lse_config_writable(&self) -> bool {
            self.backup_writable() && !bool::from(*self.rcc_bdcr.lseon) && !*self.lse_ready
        }
    }

    impl Model {
        /// Whether the enable bit of `gate` is set (RCC-050-bus-clock-gating, RCC-111-extra-clock-gating).
        fn gate_enabled(&self, gate: BusGate) -> bool {
            match gate {
                BusGate::Gpdma1 => (*self.rcc_ahb1enr.gpdma1en).into(),
                BusGate::Flash => (*self.rcc_ahb1enr.flashen).into(),
                BusGate::Gpioa => (*self.rcc_ahb2enr1.gpioaen).into(),
                BusGate::Tim2 => (*self.rcc_apb1enr1.tim2en).into(),
                BusGate::Tim3 => (*self.rcc_apb1enr1.tim3en).into(),
                BusGate::Tim4 => (*self.rcc_apb1enr1.tim4en).into(),
                BusGate::Usart1 => (*self.rcc_apb2enr.usart1en).into(),
                BusGate::Pwr => (*self.rcc_ahb3enr.pwren).into(),
                BusGate::Gpiob => (*self.rcc_ahb2enr1.gpioben).into(),
                BusGate::Gpioc => (*self.rcc_ahb2enr1.gpiocen).into(),
                BusGate::Gpiod => (*self.rcc_ahb2enr1.gpioden).into(),
                BusGate::Gpioe => (*self.rcc_ahb2enr1.gpioeen).into(),
                BusGate::Gpiof => (*self.rcc_ahb2enr1.gpiofen).into(),
                BusGate::Gpiog => (*self.rcc_ahb2enr1.gpiogen).into(),
                BusGate::Gpioh => (*self.rcc_ahb2enr1.gpiohen).into(),
                BusGate::Gpioi => (*self.rcc_ahb2enr1.gpioien).into(),
                BusGate::Aes => (*self.rcc_ahb2enr1.aesen).into(),
                BusGate::Usart3 => (*self.rcc_apb1enr1.usart3en).into(),
                BusGate::Uart4 => (*self.rcc_apb1enr1.uart4en).into(),
            }
        }

        /// Whether the peripheral reset bit of `gate` is set (RCC-077-rstr-assert).
        fn gate_in_reset(&self, gate: BusGate) -> bool {
            match gate {
                BusGate::Gpdma1 => (*self.rcc_ahb1rstr.gpdma1rst).into(),
                BusGate::Gpioa => (*self.rcc_ahb2rstr1.gpioarst).into(),
                BusGate::Tim2 => (*self.rcc_apb1rstr1.tim2rst).into(),
                BusGate::Tim3 => (*self.rcc_apb1rstr1.tim3rst).into(),
                BusGate::Tim4 => (*self.rcc_apb1rstr1.tim4rst).into(),
                BusGate::Usart1 => (*self.rcc_apb2rstr.usart1rst).into(),
                BusGate::Gpiob => (*self.rcc_ahb2rstr1.gpiobrst).into(),
                BusGate::Gpioc => (*self.rcc_ahb2rstr1.gpiocrst).into(),
                BusGate::Gpiod => (*self.rcc_ahb2rstr1.gpiodrst).into(),
                BusGate::Gpioe => (*self.rcc_ahb2rstr1.gpioerst).into(),
                BusGate::Gpiof => (*self.rcc_ahb2rstr1.gpiofrst).into(),
                BusGate::Gpiog => (*self.rcc_ahb2rstr1.gpiogrst).into(),
                BusGate::Gpioh => (*self.rcc_ahb2rstr1.gpiohrst).into(),
                BusGate::Gpioi => (*self.rcc_ahb2rstr1.gpioirst).into(),
                BusGate::Usart3 => (*self.rcc_apb1rstr1.usart3rst).into(),
                BusGate::Uart4 => (*self.rcc_apb1rstr1.uart4rst).into(),
                // No RSTR bit: the PWR and the FLASH are reset by the system reset only. AESRST stays storage without
                // an output, like every RSTR bit outside the table of RCC-077-rstr-assert (RCC-009-plain-storage).
                BusGate::Pwr | BusGate::Flash | BusGate::Aes => false,
            }
        }

        /// The MSIS range the range registers select with `ICSCR1.MSIRGSEL` = `msirgsel` and `ICSCR1.MSISRANGE` =
        /// `msisrange`: `MSISRANGE` while `MSIRGSEL` = 1, else `CSR.MSISSRANGE` (RCC-063-msi-range).
        ///
        /// [RM0456 r7 §11.8.2 bit 23 p.517; §11.8.50 bits 15:12 p.601]
        fn selected_msis(&self, msirgsel: bool, msisrange: u32) -> u32 {
            msis_range(if msirgsel {
                msisrange
            } else {
                u32::from(*self.rcc_csr.msissrange)
            })
        }

        /// Whether PLL1 is enabled or ready: its configuration is locked (RCC-104-pll1cfgr-lock,
        /// RCC-105-pll1divr-lock).
        fn pll1_busy(&self) -> bool {
            bool::from(*self.rcc_cr.pll1on) || *self.pll1_ready
        }

        /// The PLL1 entry clock, as the `(n, m)` of its MSIS range: MSIS while `PLL1SRC` = 01 and MSIS is ready.
        /// HSI16 and HSE never become ready in v1 (RCC-064-hsi16-oscillator, RCC-066-hse-oscillator stub),
        /// `PLL1SRC` = 00 sends no clock (RCC-100-pll1-no-input).
        fn pll1_entry(&self) -> Option<(u32, u32)> {
            let msis_selected = *self.rcc_pll1cfgr.pll1src == RccPll1cfgrPll1src::B0x1;
            let msis_ready = bool::from(*self.rcc_cr.msisrdy);
            (msis_selected && msis_ready).then(|| MSIS_RANGES[*self.msis as usize])
        }

        /// The `PLL1M`, `PLL1N` and `PLL1R` field values.
        fn pll1_dividers(&self) -> (u32, u32, u32) {
            (
                u32::from(*self.rcc_pll1cfgr.pll1m),
                u32::from(*self.rcc_pll1divr.pll1n),
                u32::from(*self.rcc_pll1divr.pll1r),
            )
        }

        /// `PLL1RDY` or `PLL1REN` or the reference changed: the `pll1_r_ck` line runs while `PLL1RDY` = 1,
        /// `PLL1REN` = 1 and an entry clock is selected, else it is off (RCC-102-pll1-r-output, RCC-103-pll1-r-off);
        /// `SWS` then follows `SW` for the sources that run (RCC-106-switch-to-pll1..RCC-108-switch-to-msis).
        ///
        /// [RM0456 r7 §11.4.6 pp.494-495; §11.4.9 p.498]
        fn settle_pll1(&mut self) {
            let ren = bool::from(*self.rcc_pll1cfgr.pll1ren);
            *self.pll1_on = *self.pll1_ready && ren && self.pll1_entry().is_some();
            match *self.rcc_cfgr1.sw {
                RccCfgr1Sw::B0x0 => *self.sysclk_on_pll1 = false,
                RccCfgr1Sw::B0x3 if *self.pll1_on => *self.sysclk_on_pll1 = true,
                _ => {}
            }
        }

        /// One trace warning per PLL1 setting outside what the RM allows; the output follows the formula all the
        /// same (RCC-102-pll1-r-output, policy P9): `PLL1N` codes 0..2, even `PLL1R` codes from 2, a reference
        /// outside 4..16 MHz or the `PLL1RGE` range, a VCO outside 128..544 MHz, `PLL1FRACEN` = 1. `entry` is the
        /// `(n, m)` of the entry clock.
        ///
        /// [RM0456 r7 §11.4.6 pp.494-495; §11.8.9 pp.525-527; §11.8.12 pp.530-531]
        fn warn_pll1_limits(&self, fx: &mut Effects, (entry_n, entry_m): (u32, u32)) {
            let (m, n, r) = self.pll1_dividers();
            // The reference is `entry_n · 10^6 / (entry_m · (M + 1))` MHz, the VCO that times (N + 1): exact in 128
            // bits.
            let den = u128::from(entry_m) * (u128::from(m) + 1);
            let reference = u128::from(entry_n);
            let vco = reference * (u128::from(n) + 1);
            let rge_ok = match *self.rcc_pll1cfgr.pll1rge {
                0b00 => in_mhz(reference, den, 4, 8),
                0b11 => in_mhz(reference, den, 8, 16),
                _ => false,
            };
            let checks = [
                (n < 3, RccWarning::Pll1nReserved),
                (r >= 2 && r % 2 == 0, RccWarning::Pll1rEvenReserved),
                (
                    !in_mhz(reference, den, 4, 16),
                    RccWarning::Pll1ReferenceOutOfRange,
                ),
                (!rge_ok, RccWarning::Pll1rgeMismatch),
                (!in_mhz(vco, den, 128, 544), RccWarning::Pll1VcoOutOfRange),
                (
                    *self.rcc_pll1cfgr.pll1fracen,
                    RccWarning::Pll1FracenNotModeled,
                ),
            ];
            for (outside, warning) in checks {
                if outside {
                    fx.warn(warning);
                }
            }
        }

        /// `bus` behind the gate of `gate`: its edges while the gate's line runs (RCC-050-bus-clock-gating). The
        /// gate sits behind every prescaler of the bus, so it hides the bus clock's edges and never restarts them.
        fn gated(&self, gate: BusGate, bus: Anchored<Clock>) -> Clock {
            bus.gate(ClockEnable::from(self.gate_on[gate as usize]))
        }

        /// The APB1 timer clock: `pclk1` while the APB1 prescaler is 1 (RCC-043-timer-clock-x1; the x2 rule:
        /// RCC-062-timer-clock-x2, stub).
        fn apb1_timer_clock(&self) -> Anchored<Clock> {
            self.pclk1()
        }

        /// The `hclk` edge `HCLK_LATENCY` cycles after the running action.
        fn hclk_latency(&self, fx: &mut Effects) -> u64 {
            fx.value(&self.hclk()).saturating_add(HCLK_LATENCY)
        }

        /// The `lse` edge `cycles` after the running action (RCC-094-lserdy-clear, RCC-095-lsesysrdy-set).
        fn lse_latency(&self, fx: &mut Effects, cycles: u64) -> u64 {
            fx.value(&*self.lse).saturating_add(cycles)
        }

        /// The enable bit of `gate` is written with `on` in the running action. A set bit turns the line on exactly
        /// 2 cycles of its bus clock later (RCC-051-clock-enable-latency), a cleared bit turns it off 1 `hclk` cycle
        /// later (RCC-052-clock-disable-latency); the later write supersedes a change still pending; a write that
        /// keeps the bit changes nothing.
        ///
        /// [RM0456 r7 §11.4.24 p.503]
        fn enable_written(&mut self, fx: &mut Effects, gate: BusGate, on: bool) {
            if on == self.gate_enabled(gate) {
                return;
            }
            if on {
                self.gate_off[gate as usize] = None;
                let at = fx
                    .value(&self.bus_clock(gate))
                    .saturating_add(TURN_ON_CYCLES);
                self.gate_on_at[gate as usize] = Some(at);
            } else {
                self.gate_on_at[gate as usize] = None;
                self.gate_off[gate as usize] = Some(self.hclk_latency(fx));
            }
        }

        /// The bus clock of `gate`, whose cycles its turn-on latency counts (RCC-051-clock-enable-latency).
        fn bus_clock(&self, gate: BusGate) -> Anchored<Clock> {
            self.bus_clock_of(gate.bus())
        }

        /// The clock of `bus`: `hclk`, `pclk1` or `pclk2`.
        fn bus_clock_of(&self, bus: Bus) -> Anchored<Clock> {
            match bus {
                Bus::Ahb => self.hclk(),
                Bus::Apb1 => self.pclk1(),
                Bus::Apb2 => self.pclk2(),
            }
        }

        /// The bus line of `gate`: its bus clock behind its gate (RCC-050-bus-clock-gating,
        /// RCC-111-extra-clock-gating).
        fn bus_line(&self, gate: BusGate) -> Clock {
            self.gated(gate, self.bus_clock(gate))
        }

        /// The reset bit of `gate` is written with `rst` in the running action: if it changes, the outputs take the
        /// `RSTR` bits 1 `hclk` cycle later, a set bit asserts and a cleared bit releases (RCC-077-rstr-assert,
        /// RCC-087-rstr-release); the bit acts whatever the enable bit says.
        ///
        /// [RM0456 r7 §11.8.21 p.541; timing convention item 1b]
        fn rstr_written(&mut self, fx: &mut Effects, gate: BusGate, rst: bool) {
            if rst != self.gate_in_reset(gate) {
                *self.rst_at = Some(self.hclk_latency(fx));
            }
        }

        /// The reset line of `gate`: asserted by the system reset in the same instant (RCC-088-system-reset-or) or
        /// by its `RSTR` bit.
        fn periph_reset(&self, gate: BusGate) -> ResetLine {
            if self.reset.is_asserted() || self.rst_on[gate as usize] {
                ResetLine::Asserted
            } else {
                ResetLine::Released
            }
        }

        /// The turn-ons of the gates on `bus` that its clock has reached are due (RCC-051-clock-enable-latency).
        fn turn_ons_due(&mut self, fx: &mut Effects, bus: Bus) {
            let reached = fx.value(&self.bus_clock_of(bus));
            let due = take_due(&mut self.gate_on_at, reached, |gate| gate.bus() == bus);
            self.gates_due(&due);
        }

        /// A change of the line of each gate whose `due` entry (`BusGate` order) is set is due: the line takes the
        /// value of its enable bit (RCC-051-clock-enable-latency, RCC-052-clock-disable-latency).
        fn gates_due(&mut self, due: &[bool; GATES]) {
            for (gate, _) in BusGate::ALL.into_iter().zip(due).filter(|&(_, &due)| due) {
                let on = self.gate_enabled(gate);
                self.gate_on[gate as usize] = on;
            }
        }
    }

    /// The range of the gate's answer: the gate gives one answer for the whole target behind it. The framework
    /// intersects a step's range with the placement it sits in front of, and no placement covers the byte
    /// `0xFFFF_FFFF` (an interconnect output's range ends at or below it, exclusive), so that byte's absence here
    /// changes no place.
    const EVERY_ADDRESS: Range<u32> = 0..u32::MAX;

    /// The handles of the gate's positions, `rcc.<peripheral>_bus()` (memory-access.md "Positions").
    impl Model {
        #[position]
        pub fn gpdma1_bus(&self) -> BusGate {
            BusGate::Gpdma1
        }

        #[position]
        pub fn flash_bus(&self) -> BusGate {
            BusGate::Flash
        }

        #[position]
        pub fn gpioa_bus(&self) -> BusGate {
            BusGate::Gpioa
        }

        #[position]
        pub fn tim2_bus(&self) -> BusGate {
            BusGate::Tim2
        }

        #[position]
        pub fn tim3_bus(&self) -> BusGate {
            BusGate::Tim3
        }

        #[position]
        pub fn tim4_bus(&self) -> BusGate {
            BusGate::Tim4
        }

        #[position]
        pub fn usart1_bus(&self) -> BusGate {
            BusGate::Usart1
        }

        #[position]
        pub fn pwr_bus(&self) -> BusGate {
            BusGate::Pwr
        }

        #[position]
        pub fn gpiob_bus(&self) -> BusGate {
            BusGate::Gpiob
        }

        #[position]
        pub fn gpioc_bus(&self) -> BusGate {
            BusGate::Gpioc
        }

        #[position]
        pub fn gpiod_bus(&self) -> BusGate {
            BusGate::Gpiod
        }

        #[position]
        pub fn gpioe_bus(&self) -> BusGate {
            BusGate::Gpioe
        }

        #[position]
        pub fn gpiof_bus(&self) -> BusGate {
            BusGate::Gpiof
        }

        #[position]
        pub fn gpiog_bus(&self) -> BusGate {
            BusGate::Gpiog
        }

        #[position]
        pub fn gpioh_bus(&self) -> BusGate {
            BusGate::Gpioh
        }

        #[position]
        pub fn gpioi_bus(&self) -> BusGate {
            BusGate::Gpioi
        }

        #[position]
        pub fn aes_bus(&self) -> BusGate {
            BusGate::Aes
        }

        #[position]
        pub fn usart3_bus(&self) -> BusGate {
            BusGate::Usart3
        }

        #[position]
        pub fn uart4_bus(&self) -> BusGate {
            BusGate::Uart4
        }
    }

    /// The RCC's gate in front of the registers of each bus-gated peripheral (RCC-119-gated-access-answer): while the
    /// peripheral's gated line is off, including the two cycles of RCC-051-clock-enable-latency, the gate answers every
    /// access itself, a read 0 and a write ignored, without a bus error, a warning or a wait; while the line runs,
    /// the access passes.
    ///
    /// The step reads the state of every gated line (`gate_on`, one cell), so a change of any line re-walks every
    /// RCC-gated place once, whatever its position. That is cheap: the enable bits change at startup and around
    /// low-power transitions, not per access.
    impl MemoryAccessMiddleware<Armv8mAhb5> for Model {
        type Position = BusGate;

        fn request(&self, pos: BusGate, _req: &Request<Armv8mAhb5>) -> Route<Armv8mAhb5> {
            let route = if self.gate_on[pos as usize] {
                Route::pass()
            } else {
                Route::answer(Reply::ok(0))
            };
            route.within(EVERY_ADDRESS)
        }
    }

    /// The byte lane of `ICSCR1.MSISRANGE` (bits 31:28).
    const MSISRANGE_LANE: u32 = 0xFF00_0000;

    #[cfg(test)]
    mod tests;
}
