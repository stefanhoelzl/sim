//! The fields of `PadConfig`, one enum each: the pad control bits of a GPIO (RP2350 Datasheet r8 §9.11.3,
//! `PADS_BANK0: GPIO0` to `GPIO47`).

use serde::{Deserialize, Serialize};

/// The pad's pull resistors (PUE and PDE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pull {
    /// Neither pull.
    None,
    /// The pull-up.
    Up,
    /// The pull-down.
    Down,
    /// Both, which make a bus keeper.
    Keeper,
}

/// The pad's output drive strength (DRIVE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Drive {
    /// 2 mA.
    Ma2,
    /// 4 mA.
    Ma4,
    /// 8 mA.
    Ma8,
    /// 12 mA.
    Ma12,
}

/// The pad's output slew rate (SLEWFAST).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Slew {
    /// Slow.
    Slow,
    /// Fast.
    Fast,
}

/// The pad's Schmitt trigger (SCHMITT).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Schmitt {
    /// Off.
    Off,
    /// On.
    On,
}

/// The pad's input buffer (IE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Input {
    /// Off.
    Off,
    /// On.
    On,
}
