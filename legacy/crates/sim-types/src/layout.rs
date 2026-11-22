//! The state layout: where each abstract register of the IR lives in a core's JIT-visible state
//! (specs/architecture/core-machine.md). Shared by the core models and the JIT, which do not depend on each
//! other.

use std::borrow::Cow;
use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;

/// A guest register or state field: the index of its [`StateSlot`] in the core model's [`StateLayout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegId(pub u16);

/// Where one register lives in the state: its name, byte offset and storage width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateSlot {
    /// Register name (for debuggers, traces and front-ends resolving registers by name).
    pub name: &'static str,
    /// Byte offset in the state (a multiple of `width`).
    pub offset: u32,
    /// Storage width in bytes: 1, 2, 4 or 8.
    pub width: u8,
}

/// A state layout could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LayoutError {
    /// A width other than 1, 2, 4 or 8, or an offset that is not a multiple of the width.
    #[error("register {0:?}: width must be 1, 2, 4 or 8 bytes and the offset a multiple of it")]
    BadSlot(RegId),
    /// More slots than [`RegId`] can number.
    #[error("a state layout holds at most 65536 registers")]
    TooManySlots,
    /// The state type is smaller than the layout or less aligned than its widest slot ([`LayoutOf`]).
    #[error("state type smaller or less aligned than the layout")]
    StateType,
}

/// The [`LayoutOf`] state type `$state` over static slots as a constant: a layout with an invalid slot, or one that
/// `$state` does not hold, is a compile error.
///
/// It yields `&'static LayoutOf<$state>`, the type of `CoreModel::LAYOUT`, because a constant cannot take the layout
/// out of the `Result` (a layout may own a `Vec`, and a constant cannot run its destructor). Tests:
/// `tests/compile/layout`.
#[macro_export]
macro_rules! state_layout {
    ($slots:expr, $state:ty) => {
        const {
            match const { &$crate::LayoutOf::<$state>::new($slots) } {
                ::core::result::Result::Ok(layout) => layout,
                // compile-time: a layout is a constant of its model
                ::core::result::Result::Err(_) => ::core::panic!("invalid state layout"),
            }
        }
    };
}

/// Maps [`RegId`]s (slot indices) to their [`StateSlot`] in a `bytemuck::Pod` state.
///
/// ```
/// use sim_types::{LayoutOf, RegId, StateSlot};
/// static SLOTS: [StateSlot; 2] = [
///     StateSlot { name: "a", offset: 0, width: 4 },
///     StateSlot { name: "b", offset: 4, width: 1 },
/// ];
/// const LAYOUT: &LayoutOf<[u32; 2]> = sim_types::state_layout!(&SLOTS, [u32; 2]);
/// let mut state = [0u32; 2];
/// LAYOUT.write(&mut state, RegId(0), 0x1234_5678);
/// assert_eq!(LAYOUT.read(&state, RegId(0)), Some(0x1234_5678));
/// assert_eq!(LAYOUT.find("b"), Some(RegId(1)));
/// assert_eq!(LAYOUT.read(&state, RegId(9)), None);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateLayout {
    slots: Cow<'static, [StateSlot]>,
    size: u32,
    align: u8,
}

impl StateLayout {
    /// A layout over slots built at run time.
    ///
    /// # Errors
    /// Invalid widths or misaligned offsets; more than 65536 slots.
    pub fn from_vec(slots: Vec<StateSlot>) -> Result<Self, LayoutError> {
        let (size, align) = extent(&slots)?;
        Ok(Self {
            slots: Cow::Owned(slots),
            size,
            align,
        })
    }

    /// The slot of `reg`, if mapped.
    #[must_use]
    pub fn slot(&self, reg: RegId) -> Option<StateSlot> {
        self.slots.get(usize::from(reg.0)).copied()
    }

    /// The register called `name`, if any.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<RegId> {
        let i = self.slots.iter().position(|s| s.name == name)?;
        u16::try_from(i).ok().map(RegId)
    }

    /// Bytes of state the layout covers (the end of the highest slot).
    #[must_use]
    pub const fn size(&self) -> usize {
        self.size as usize
    }

    /// The widest slot in bytes: the state must be aligned to it.
    #[must_use]
    pub const fn align(&self) -> usize {
        self.align as usize
    }

    /// The value of `reg` in `state` (zero-extended), if mapped.
    ///
    /// # Panics
    /// If `state` is smaller than [`StateLayout::size`].
    #[must_use]
    pub fn read<S: bytemuck::Pod>(&self, state: &S, reg: RegId) -> Option<u64> {
        let s = self.slot(reg)?;
        let bytes = &bytemuck::bytes_of(state)[s.offset as usize..][..usize::from(s.width)];
        let mut b = [0u8; 8];
        b[..bytes.len()].copy_from_slice(bytes);
        Some(u64::from_le_bytes(b))
    }

    /// Writes the low storage-width bytes of `value` to `reg`; unmapped registers are ignored.
    ///
    /// # Panics
    /// If `state` is smaller than [`StateLayout::size`].
    pub fn write<S: bytemuck::Pod>(&self, state: &mut S, reg: RegId, value: u64) {
        if let Some(s) = self.slot(reg) {
            let width = usize::from(s.width);
            bytemuck::bytes_of_mut(state)[s.offset as usize..][..width]
                .copy_from_slice(&value.to_le_bytes()[..width]);
        }
    }
}

/// A [`StateLayout`] that the state type `S` holds: `S` covers every slot and is aligned for the widest.
///
/// A typed view of the layout (it derefs to it): the type of `CoreModel::LAYOUT` and what a JIT for register blocks
/// `S` is made with, so that the fit is checked where the layout is made (for a core's constant at compile time),
/// never by the JIT.
pub struct LayoutOf<S> {
    layout: StateLayout,
    state: PhantomData<fn() -> S>,
}

impl<S> LayoutOf<S> {
    /// The layout over static slots, if `S` holds it; a constant such as `CoreModel::LAYOUT` takes it through
    /// [`state_layout!`](crate::state_layout), which turns an error into a compile error.
    ///
    /// # Errors
    /// As [`StateLayout::from_vec`]; [`LayoutError::StateType`] if `S` does not hold the layout.
    pub const fn new(slots: &'static [StateSlot]) -> Result<Self, LayoutError> {
        match extent(slots) {
            Ok((size, align)) if holds::<S>(size, align) => Ok(Self {
                layout: StateLayout {
                    slots: Cow::Borrowed(slots),
                    size,
                    align,
                },
                state: PhantomData,
            }),
            Ok(_) => Err(LayoutError::StateType),
            Err(e) => Err(e),
        }
    }

    /// `layout` as a layout of `S` (a layout built at run time).
    ///
    /// # Errors
    /// [`LayoutError::StateType`] if `S` does not hold `layout`.
    pub fn fit(layout: StateLayout) -> Result<Self, LayoutError> {
        if holds::<S>(layout.size, layout.align) {
            Ok(Self {
                layout,
                state: PhantomData,
            })
        } else {
            Err(LayoutError::StateType)
        }
    }

    /// The layout.
    #[must_use]
    pub const fn layout(&self) -> &StateLayout {
        &self.layout
    }
}

/// Whether a state of type `S` holds a layout of `size` bytes whose widest slot is `align` bytes.
const fn holds<S>(size: u32, align: u8) -> bool {
    size as usize <= size_of::<S>() && align as usize <= align_of::<S>()
}

impl<S> Deref for LayoutOf<S> {
    type Target = StateLayout;

    fn deref(&self) -> &StateLayout {
        &self.layout
    }
}

impl<S> From<LayoutOf<S>> for StateLayout {
    fn from(layout: LayoutOf<S>) -> Self {
        layout.layout
    }
}

impl<S> Clone for LayoutOf<S> {
    fn clone(&self) -> Self {
        Self {
            layout: self.layout.clone(),
            state: PhantomData,
        }
    }
}

// Written by hand, like `Clone`: a derive would bound `S: Debug`, which a register block type need not be.
impl<S> fmt::Debug for LayoutOf<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayoutOf")
            .field("layout", &self.layout)
            .finish()
    }
}

/// `(size, alignment)` covered by `slots`, after checking every slot.
const fn extent(slots: &[StateSlot]) -> Result<(u32, u8), LayoutError> {
    if slots.len() > 1 << 16 {
        return Err(LayoutError::TooManySlots);
    }
    let (mut size, mut align, mut i) = (0, 1, 0);
    while i < slots.len() {
        let s = slots[i];
        #[expect(clippy::cast_possible_truncation, reason = "checked above")]
        let reg = RegId(i as u16);
        if !matches!(s.width, 1 | 2 | 4 | 8) || !s.offset.is_multiple_of(s.width as u32) {
            return Err(LayoutError::BadSlot(reg));
        }
        let end = s.offset + s.width as u32;
        if end > size {
            size = end;
        }
        if s.width > align {
            align = s.width;
        }
        i += 1;
    }
    Ok((size, align))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn slot(offset: u32, width: u8) -> StateSlot {
        StateSlot {
            name: "r",
            offset,
            width,
        }
    }

    #[test]
    fn layouts_cover_their_slots() {
        let l = StateLayout::from_vec(vec![slot(8, 8), slot(2, 2)]).unwrap();
        assert_eq!((l.size(), l.align()), (16, 8));
        assert_eq!(l.slot(RegId(1)), Some(slot(2, 2)));
        assert_eq!(l.slot(RegId(2)), None);
        assert_eq!(l.find("r"), Some(RegId(0)));
        assert_eq!(l.find("x"), None);
    }

    #[test]
    fn bad_slots_are_rejected() {
        assert_eq!(
            StateLayout::from_vec(vec![slot(0, 4), slot(0, 3)]),
            Err(LayoutError::BadSlot(RegId(1)))
        );
        assert_eq!(
            StateLayout::from_vec(vec![slot(2, 4)]),
            Err(LayoutError::BadSlot(RegId(0)))
        );
        assert_eq!(
            StateLayout::from_vec(vec![slot(0, 1); (1 << 16) + 1]),
            Err(LayoutError::TooManySlots)
        );
        assert!(LayoutError::BadSlot(RegId(1)).to_string().contains("width"));
        assert!(LayoutError::TooManySlots.to_string().contains("65536"));
    }

    /// Layout-panic (human 2026-11-03): `new` returns the error to a run-time caller; the macro makes it a compile
    /// error (`tests/compile/layout`).
    #[test]
    fn layout_panic_new_returns_err_on_bad_slots() {
        static BAD: [StateSlot; 2] = [slot(0, 4), slot(1, 2)];
        static GOOD: [StateSlot; 1] = [slot(4, 4)];
        type Of = LayoutOf<[u32; 2]>;
        assert_eq!(Of::new(&BAD).err(), Some(LayoutError::BadSlot(RegId(1))));
        assert_eq!(Of::new(&GOOD).map(|l| (l.size(), l.align())), Ok((8, 4)));
    }

    #[test]
    fn layout_panic_macro_builds_a_valid_layout() {
        static GOOD: [StateSlot; 2] = [slot(0, 2), slot(8, 8)];
        const L: &LayoutOf<[u64; 2]> = crate::state_layout!(&GOOD, [u64; 2]);
        assert_eq!((L.size(), L.align()), (16, 8));
        assert_eq!(L.slot(RegId(1)), Some(slot(8, 8)));
        assert_eq!(L.layout(), &StateLayout::from_vec(GOOD.to_vec()).unwrap());
    }

    /// A layout of a state type is one the type holds: it covers every slot (`[u32; 4]`: 16 bytes) and is aligned
    /// for the widest (4 bytes); the static and the run-time way check the same.
    #[test]
    fn a_layout_of_a_state_type_fits_it() {
        static FITS: [StateSlot; 2] = [slot(0, 4), slot(12, 4)];
        static TOO_BIG: [StateSlot; 1] = [slot(16, 4)];
        static TOO_WIDE: [StateSlot; 1] = [slot(0, 8)];
        static BAD: [StateSlot; 1] = [slot(1, 2)];
        type Of = LayoutOf<[u32; 4]>;
        let fits = Of::new(&FITS).unwrap();
        assert_eq!((fits.size(), fits.align()), (16, 4));
        assert_eq!(
            StateLayout::from(fits.clone()),
            StateLayout::from_vec(FITS.to_vec()).unwrap()
        );
        assert_eq!(Of::new(&TOO_BIG).err(), Some(LayoutError::StateType));
        assert_eq!(Of::new(&TOO_WIDE).err(), Some(LayoutError::StateType));
        assert_eq!(Of::new(&BAD).err(), Some(LayoutError::BadSlot(RegId(0))));
        let fit = |slots: &'static [StateSlot]| {
            Of::fit(StateLayout::from_vec(slots.to_vec()).unwrap()).err()
        };
        assert_eq!(fit(&FITS), None);
        assert_eq!(fit(&TOO_BIG), Some(LayoutError::StateType));
        assert_eq!(fit(&TOO_WIDE), Some(LayoutError::StateType));
        assert_eq!(
            LayoutError::StateType.to_string(),
            "state type smaller or less aligned than the layout"
        );
    }

    /// `LayoutOf<S>` is `Debug` for every `S`, like `Clone`: a register block type need not be `Debug`.
    #[test]
    fn a_layout_of_a_non_debug_type_formats_its_layout() {
        struct NoDebug(#[expect(dead_code, reason = "only its size matters")] u64);
        static SLOTS: [StateSlot; 1] = [slot(4, 4)];
        let l = LayoutOf::<NoDebug>::new(&SLOTS).unwrap();
        assert_eq!(
            format!("{l:?}"),
            format!("LayoutOf {{ layout: {:?} }}", l.layout())
        );
        assert!(format!("{l:?}").contains("size: 8, align: 4"));
    }

    #[test]
    fn values_are_stored_little_endian_in_their_width() {
        static GOOD: [StateSlot; 2] = [slot(0, 2), slot(4, 4)];
        let l = StateLayout::from_vec(vec![slot(0, 2), slot(4, 4)]).unwrap();
        let mut state = [0u32; 2];
        l.write(&mut state, RegId(0), 0x1_2345);
        l.write(&mut state, RegId(1), 0xDEAD_BEEF);
        l.write(&mut state, RegId(7), 1);
        assert_eq!(state, [0x2345, 0xDEAD_BEEF]);
        assert_eq!(l.read(&state, RegId(1)), Some(0xDEAD_BEEF));
        assert_eq!(l.read(&state, RegId(7)), None);
        assert_eq!(
            LayoutOf::<[u32; 2]>::new(&GOOD).map(StateLayout::from),
            Ok(l)
        );
    }
}
