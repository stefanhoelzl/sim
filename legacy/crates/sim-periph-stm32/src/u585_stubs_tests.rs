//! Spot checks of the generated Default Stubs against the SVD (`STM32U585.svd`, Keil STM32U5xx_DFP 3.2.0) and
//! `regs/stubs.toml`: the placement table [`STUBS`], and the rules of a stub on generated models through
//! [`Harness`] reads (each module's own test, in `u585_stubs.rs`, checks one register of every module).

use crate::u585;
use crate::u585_stubs::{self as stubs, STUBS, StubPlacement, dbgmcu, i2c, lpdma, pka};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::{Description, Reply};
use sim_periph::{Reset, SimDuration, Size, Warning};
use sim_types::Window;
use std::collections::BTreeSet;

/// The row of the part `name`.
fn row(name: &str) -> StubPlacement {
    *STUBS.iter().find(|p| p.name == name).unwrap()
}

fn read(h: &mut Harness, offset: u32) -> u32 {
    h.access(Request::read(offset)).into_result().unwrap()
}

fn write(h: &mut Harness, offset: u32, value: u32) {
    assert_eq!(
        h.access(Request::write(offset, value)),
        Reply::ok(0),
        "write {offset:#x}"
    );
}

#[test]
fn each_window_is_the_svd_block_or_the_slot_of_stubs_toml() {
    assert_eq!(row("i2c1").window, u585::I2C1);
    assert_eq!(row("i2c1").secure, Some(u585::SEC_I2C1));
    assert_eq!(row("dbgmcu").window, u585::DBGMCU);
    assert_eq!(row("dbgmcu").secure, None, "the DBGMCU has no secure alias");
    let slot = |svd: Window, size| Window { size, ..svd };
    assert_eq!(row("pka").window, slot(u585::PKA, 0x2000));
    assert_eq!(row("otg_fs").window, slot(u585::OTG_FS, 0x8_0000));
    assert_eq!(row("otg_fs").secure, Some(slot(u585::SEC_OTG_FS, 0x8_0000)));
    assert_eq!(
        STUBS.len(),
        81,
        "the 79 of the board's composite, EXTI, and DBGMCU"
    );
}

/// The secure alias of a peripheral is the same registers `0x1000_0000` above (the IDAU alias, memory-access.md
/// "Aliases"), no two rows share a name, and no two windows overlap: a slot ends where the next peripheral
/// begins (ADC1 and the common ADC12 registers share one slot).
#[test]
fn secure_aliases_lie_one_bus_alias_above_and_no_windows_overlap() {
    for p in &STUBS {
        if let Some(secure) = p.secure {
            assert_eq!(
                secure.base.get(),
                p.window.base.get() + 0x1000_0000,
                "{}",
                p.name
            );
            assert_eq!(secure.size, p.window.size, "{}", p.name);
        }
    }
    let names: BTreeSet<_> = STUBS.iter().map(|p| p.name).collect();
    assert_eq!(names.len(), STUBS.len());
    let ranges: BTreeSet<(u32, u32)> = STUBS
        .iter()
        .flat_map(|p| std::iter::once(p.window).chain(p.secure))
        .map(|w| (w.base.get(), w.size))
        .collect();
    let ranges: Vec<_> = ranges.into_iter().collect();
    for pair in ranges.windows(2) {
        assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{pair:x?}");
    }
}

/// The peripherals the boards model have no stub, at either window.
#[test]
fn no_modeled_peripheral_has_a_stub() {
    let modeled = [
        u585::FLASH,
        u585::ICACHE,
        u585::PWR,
        u585::RCC,
        u585::GPDMA1,
        u585::GPIOA,
        u585::GPIOB,
        u585::GPIOC,
        u585::GPIOD,
        u585::GPIOE,
        u585::GPIOF,
        u585::GPIOG,
        u585::GPIOH,
        u585::GPIOI,
        u585::TIM2,
        u585::TIM3,
        u585::TIM4,
        u585::USART1,
        u585::USART3,
        u585::UART4,
    ];
    for p in &STUBS {
        for w in std::iter::once(p.window).chain(p.secure) {
            let alias = |m: Window| m.base.get() + 0x1000_0000;
            assert!(
                modeled
                    .iter()
                    .all(|m| m.base != w.base && alias(*m) != w.base.get()),
                "{} is modeled",
                p.name
            );
        }
    }
}

/// Peripherals with equal registers and windows share a module, a secure alias is its peripheral's module placed
/// again, and peripherals with other registers have modules of their own.
#[test]
fn equal_layouts_share_a_module() {
    for name in ["i2c1", "i2c2", "i2c3", "i2c4"] {
        assert_eq!(row(name).module, "i2c");
    }
    assert_eq!(
        row("otfdec1").module,
        row("otfdec2").module,
        "both in a 0x400 slot"
    );
    assert_eq!(row("tim1").module, row("tim8").module);
    assert_ne!(row("tim1").module, row("tim15").module);
    assert_ne!(row("adc1").module, row("adc12").module);
}

/// The register words of the stub `stub` of the module `module`: its window is that of every row of the module
/// (`STUBS`) and of each row's secure alias, a whole number of words, and holds a register. One register is the
/// bound every stub meets: the SVD gives some modules a single register (`adc12_regs` holds only `ADC12_CCR`).
fn check_register_words<D: Description + 'static>(module: &str, stub: D)
where
    D::Model: Send,
{
    let size = stub.extent().unwrap();
    for p in STUBS.iter().filter(|p| p.module == module) {
        assert_eq!(size, p.window.size, "{}: the window of its row", p.name);
        let alias = p.secure.map(|w| w.size);
        assert!(alias.is_none_or(|s| s == size), "{}: the alias", p.name);
    }
    assert_eq!(size % 4, 0, "{module}: whole words");
    let h = Harness::of(stub).unwrap();
    let registers = (0..size)
        .step_by(4)
        .filter(|&at| h.image_allowance(at).is_some());
    assert_ne!(registers.count(), 0, "{module}: a register");
}

/// [`check_register_words`] of each module `m::T` given, and the names of the modules given.
macro_rules! check_modules {
    ($($m:ident::$t:ident),* $(,)?) => {{
        $(check_register_words(stringify!($m), stubs::$m::$t::default());)*
        BTreeSet::from([$(stringify!($m)),*])
    }};
}

/// Every module's registers lie in whole words inside the window of each of its placements. The macro refuses an
/// unaligned or a shared offset at compile time, and the builder a window smaller than the register list.
#[test]
fn every_module_s_registers_are_whole_words_inside_the_window_of_each_placement() {
    let checked = check_modules! {
        i2c::I2c, dcache::Dcache, iwdg::Iwdg, lptim1::Lptim1, lptim4::Lptim4,
        gtzc1_mpcbb1::Gtzc1Mpcbb1, gtzc1_mpcbb2::Gtzc1Mpcbb2, gtzc1_mpcbb3::Gtzc1Mpcbb3,
        gtzc1_tzic::Gtzc1Tzic, gtzc1_tzsc::Gtzc1Tzsc, gtzc2_mpcbb::Gtzc2Mpcbb, gtzc2_tzic::Gtzc2Tzic,
        gtzc2_tzsc::Gtzc2Tzsc, rtc::Rtc, sai::Sai, lpdma::Lpdma, spi::Spi, tim1::Tim1, tim5::Tim5,
        tim15::Tim15, tim16::Tim16, tim6::Tim6, wwdg::Wwdg, syscfg::Syscfg, pka::Pka, octospi::Octospi,
        lpuart::Lpuart, comp::Comp, vrefbuf::Vrefbuf, tsc::Tsc, ucpd::Ucpd, fdcan1_ram::Fdcan1Ram, crc::Crc,
        crs::Crs, usart::Usart, hash::Hash, tamp::Tamp, mdf::Mdf, adf::Adf, lpgpio::Lpgpio,
        octospim::Octospim, adc1::Adc1, adc4::Adc4, adc12::Adc12, fmc::Fmc, rng::Rng, aes::Aes,
        fmac::Fmac, cordic::Cordic, dac::Dac, sdmmc::Sdmmc, opamp::Opamp, dlybos::Dlybos, saes::Saes,
        otg_fs::OtgFs, pssi::Pssi, otfdec::Otfdec, dma2d::Dma2d, ramcfg::Ramcfg, dcmi::Dcmi, exti::Exti,
        dbgmcu::Dbgmcu,
    };
    let placed: BTreeSet<&str> = STUBS.iter().map(|p| p.module).collect();
    assert_eq!(checked, placed, "each module of the placement table");
}

#[test]
fn the_registers_have_their_svd_reset_values() {
    let mut h = Harness::of(dbgmcu::Dbgmcu::default()).unwrap();
    assert_eq!(read(&mut h, 0x0), 0x3007_6482, "DBGMCU_IDCODE");
    assert_eq!(read(&mut h, 0x4), 0, "DBGMCU_CR");
}

#[test]
fn stores_go_through_the_svd_field_modes() {
    // I2C_ISR (0x18): TXE and TXIS rw, the rest ro, reset 0x1; I2C_ICR (0x1C): write-only.
    let mut h = Harness::of(i2c::I2c::default()).unwrap();
    write(&mut h, 0x18, u32::MAX);
    assert_eq!(
        read(&mut h, 0x18),
        0x3,
        "the read-only bits keep their reset value"
    );
    write(&mut h, 0x18, 0);
    assert_eq!(read(&mut h, 0x18), 0);
    write(&mut h, 0x1C, u32::MAX);
    assert_eq!(read(&mut h, 0x1C), 0, "write-only bits read 0");
}

#[test]
fn reset_bits_outside_the_fields_read_as_set_and_keep_their_value() {
    // DBGMCU_IDCODE resets to 0x3007_6482; bits 13:14 (0x6000 of it) lie outside DEV_ID and REV_ID.
    let mut h = Harness::of(dbgmcu::Dbgmcu::default()).unwrap();
    write(&mut h, 0x0, 0);
    assert_eq!(read(&mut h, 0x0), 0x3007_6482);
}

#[test]
fn the_first_access_to_each_register_warns_once_and_a_word_without_one_every_time() {
    // I2C_CR1 (0x0), I2C_CR2 (0x4); no register at 0x30.
    let mut h = Harness::of(i2c::I2c::default()).unwrap();
    read(&mut h, 0x0);
    write(&mut h, 0x0, 1);
    read(&mut h, 0x0);
    write(&mut h, 0x4, 1);
    assert_eq!(read(&mut h, 0x30), 0);
    write(&mut h, 0x30, 1);
    assert_eq!(
        h.warnings(),
        [
            Warning::Unmodeled { offset: 0x0 },
            Warning::Unmodeled { offset: 0x4 },
            Warning::Unmapped { offset: 0x30 },
            Warning::Unmapped { offset: 0x30 },
        ]
    );
}

#[test]
fn sub_word_accesses_act_on_their_lanes_without_a_warning_of_their_own() {
    // I2C_TIMINGR (0x10): bits 0-23 and 28-31 rw, 24-27 reserved.
    let mut h = Harness::of(i2c::I2c::default()).unwrap();
    write(&mut h, 0x10, 0x1022_3344);
    let byte =
        h.access(Request::write(0x12, 0xAA).with_size(Size::Byte, Size::Byte.lanes_at(0x12)));
    assert_eq!(byte, Reply::ok(0));
    assert_eq!(read(&mut h, 0x10), 0x10AA_3344);
    let half = h.access(Request::read(0x12).with_size(Size::Half, Size::Half.lanes_at(0x12)));
    assert_eq!(
        half.into_result().unwrap(),
        0x10AA,
        "the half-word, in the low lanes"
    );
    assert_eq!(h.warnings(), [Warning::Unmodeled { offset: 0x10 }]);
}

#[test]
fn a_reset_restores_the_svd_values_and_keeps_the_marks() {
    let stub = i2c::I2c::default();
    let reset = stub.reset();
    let mut h = Harness::of(stub).unwrap();
    write(&mut h, 0x10, 0x1234);
    h.drive(&reset, Reset::Asserted);
    h.advance(SimDuration::from_ps(2));
    assert_eq!(read(&mut h, 0x10), 0);
    assert_eq!(h.warnings(), [Warning::Unmodeled { offset: 0x10 }]);
}

#[test]
fn the_window_is_the_slot_and_its_last_word_is_served() {
    let mut h = Harness::of(pka::Pka::default()).unwrap();
    assert_eq!(read(&mut h, 0x1FFC), 0, "inside the 0x2000 slot");
    assert!(
        h.access(Request::read(0x2000)).into_result().is_err(),
        "past the slot"
    );
    let mut h = Harness::of(lpdma::Lpdma::default()).unwrap();
    assert_eq!(read(&mut h, 0xFFC), 0, "the last word of a 0x1000 window");
}
