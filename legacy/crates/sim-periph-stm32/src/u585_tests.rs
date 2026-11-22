//! Spot checks of the generated U585 peripheral windows against the SVD (`STM32U585.svd`, Keil `STM32U5xx_DFP`
//! 3.2.0: `baseAddress` and `addressBlock/size` of each peripheral) and the boundary-address table
//! [RM0456 Rev 7 §2.3.2 Table 6 p.145-148].

use crate::u585;
use sim_types::{Addr, Window};

fn window(base: u32, size: u32) -> Window {
    Window {
        base: Addr::new(base),
        size,
    }
}

#[test]
fn windows_match_the_svd() {
    // SVD `USART1`: baseAddress 0x40013800, addressBlock size 0x400.
    assert_eq!(u585::USART1, window(0x4001_3800, 0x400));
    // SVD `RCC`: 0x46020C00, 0x400.
    assert_eq!(u585::RCC, window(0x4602_0C00, 0x400));
    // SVD `GPIOA`: 0x42020000, 0x400.
    assert_eq!(u585::GPIOA, window(0x4202_0000, 0x400));
    // SVD `GPDMA1`: 0x40020000, 0x1000 (4 Kbytes in Table 6).
    assert_eq!(u585::GPDMA1, window(0x4002_0000, 0x1000));
}

#[test]
fn derived_peripherals_inherit_their_address_block() {
    // SVD `SEC_USART1` (derivedFrom USART1, no addressBlock of its own): 0x50013800; secure alias of Table 6.
    assert_eq!(u585::SEC_USART1, window(0x5001_3800, 0x400));
    // SVD `TIM3` (derivedFrom TIM2): 0x40000400.
    assert_eq!(u585::TIM3, window(0x4000_0400, 0x400));
}
