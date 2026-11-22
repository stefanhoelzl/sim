//! [`MappedMemory`]: the bus-register table of a model with registers (decoding, access check, read, write, peek),
//! which `#[model]` generates ([`super::methods::registers`]) and the instance and the machine call through.

use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use sim_types::image::{ImageLayout, ImagePage};

use super::{Access, RegDesc};
use crate::model::Effects;
use crate::{Attrs, BusError, Mmio, ReadMemos, Response, Size};

/// The bus registers of model `M` in an address window.
///
/// The machine's MMIO entry points, one constant table per model type
/// ([`crate::model::ModelDef::REGISTERS`]), so a call through it is a direct call once the constant is propagated.
/// The window's base and size come from the mapping, not the model.
///
/// The register-policy layer in front of the window ([`crate::PolicyLayer`], built from `locate` and
/// `check`) decodes every access and answers the offsets without a register, with their warning;
/// `read`, `read_pure`, `write` and `peek` get only clean accesses to a register, decoded ([`Access`]), with
/// the access as the model sees it ([`Mmio`], which carries its time).
pub struct MappedMemory<M> {
    /// The size of the model's window: the window its register list states, else the end of the list (offset of
    /// the first byte after its last register, [`super::RegisterBlock::EXTENT`] of its block); the machine builder
    /// refuses a mapping smaller than this.
    pub extent: u32,
    /// The decoding of a bus access of a size at an offset under the model's register block and policy
    /// ([`super::locate`]; its `Err` is the policy's refusal): a function of the model type only, so it
    /// holds for every instance and state.
    pub locate: fn(u32, Size) -> Result<Option<Access>, BusError>,
    /// The model's access check, `None` for a model without one: of an access to the register of the
    /// [`Access`] (`None`: an offset without a register) with the [`Attrs`], a write if the flag is set; pure.
    /// The layer asks it before it answers an offset without a register; an `Err` ends the access.
    pub check: Option<AccessCheck<M>>,
    /// Side-effecting read. Register accesses have no bus port (machine-description.md "Access path", "No nested
    /// accesses"): bus traffic a read starts runs in a later event (a timer handler the read arms). A
    /// [`BusError`] becomes a bus fault on the accessing master. The instance lends the memos of the model's read
    /// methods ([`ReadMemos`]) and the action's [`Effects`].
    pub read: fn(&mut M, Access, Mmio, &mut ReadMemos<'_>, &mut Effects<'_>) -> Response,
    /// The read if it is pure, that is, it cannot change the model (hence `&M`): its result, which must be what
    /// `read` returns for it; `None` if the read has effects. After a pure read the framework skips the
    /// reconciliation of the model's bookkeeping (nothing changed). A read method's green memo makes a read pure.
    pub read_pure: fn(&M, Access, Mmio, &mut ReadMemos<'_>) -> Option<Response>,
    /// Side-effecting write of the value; no bus port, as `read`: a write starts bus traffic at the earliest
    /// from the next event (a timer handler it arms). A [`BusError`] becomes a bus fault on the accessing master.
    /// The action's warnings go to its [`Effects`].
    pub write: fn(&mut M, Access, Mmio, u32, &mut Effects<'_>) -> Result<(), BusError>,
    /// Side-effect-free read for internal tools (test assertions, dashboards, trace register views, snapshot
    /// inspection): never changes the model, even for registers whose read has side effects; `None` where a
    /// read is not meaningful. Debugger reads use `read`.
    pub peek: fn(&M, Access, Mmio) -> Option<u32>,
    /// The register descriptions of this instance, in storage order (the [`Access::index`] of a decoded access
    /// indexes them), for profiles and other tools; empty for a model without descriptions.
    pub descs: fn(&M) -> &'static [RegDesc],
    /// How many read methods return an `Anchored<Counter>`: the instance's formula slots.
    pub formulas: usize,
    /// Per register: the formula slot of its read method if the method returns an `Anchored<Counter>`, whose green
    /// memo the register image serves as a formula, with the method's field (`(mask, lsb)`, `None` for the whole
    /// register) ([`RegisterMethods::FORMULA_HOOKS`](super::methods::RegisterMethods::FORMULA_HOOKS)).
    pub formula_hooks: &'static [Option<super::methods::FormulaHook>],
    /// Per register of the instance: the read and write methods' part of its allowance in the register image (the
    /// model's table less what the instance's parameters rule out); empty for a model without a register block.
    pub image_hooks: ImageHooks<M>,
    /// The image of the model's register block with its layout, the pair the engine maps at each window site
    /// (`None` for a model without a register block).
    pub image: BlockImage<M>,
    /// Whether an access may answer timed (a read or write method returns a `Reply`): the instance then records
    /// the reads of each attempt for its master's hold ([`sim_types::track::attempt`]).
    pub stalls: bool,
}

/// The image of a model's register block with its layout ([`MappedMemory::image`]).
type BlockImage<M> = fn(&M) -> Option<(Arc<[ImagePage]>, &'static ImageLayout)>;

/// The methods' part of the allowance of an instance's registers ([`MappedMemory::image_hooks`]).
type ImageHooks<M> = fn(&M) -> Cow<'static, [u8]>;

impl<M> MappedMemory<M> {
    /// The register table of the fields set here, without a register image (no formula slots): the image gives no
    /// register of the window a kind, so every access is a call. The table `#[model]` generates sets the image's
    /// fields too; the memory of `sim_machine::Harness` takes this table until the rewrite of its placement.
    ///
    /// ```
    /// use sim_periph::__private::MappedMemory;
    /// use sim_periph::regs::{Access, RegDesc, locate_word};
    /// use sim_periph::model::Effects;
    /// use sim_periph::{BusError, Mmio, ReadMemos, Response};
    ///
    /// struct Words([u32; 4]);
    ///
    /// fn read(m: &mut Words, at: Access, _: Mmio, _: &mut ReadMemos<'_>, _: &mut Effects<'_>) -> Response {
    ///     Ok(m.0[at.index()])
    /// }
    /// fn read_pure(m: &Words, at: Access, _: Mmio, _: &mut ReadMemos<'_>) -> Option<Response> {
    ///     Some(Ok(m.0[at.index()]))
    /// }
    /// fn write(m: &mut Words, at: Access, _: Mmio, value: u32, _: &mut Effects<'_>) -> Result<(), BusError> {
    ///     m.0[at.index()] = value;
    ///     Ok(())
    /// }
    /// fn peek(m: &Words, at: Access, _: Mmio) -> Option<u32> {
    ///     Some(m.0[at.index()])
    /// }
    ///
    /// let table = MappedMemory::new(
    ///     16,
    ///     locate_word,
    ///     None,
    ///     (read, read_pure, write, peek),
    ///     |_: &Words| -> &'static [RegDesc] { &[] },
    /// );
    /// assert_eq!((table.extent, table.formulas), (16, 0));
    /// assert!((table.image)(&Words([0; 4])).is_none(), "no register image");
    /// ```
    #[doc(hidden)]
    #[must_use]
    pub const fn new(
        extent: u32,
        locate: fn(u32, Size) -> Result<Option<Access>, BusError>,
        check: Option<AccessCheck<M>>,
        (read, read_pure, write, peek): Methods<M>,
        descs: fn(&M) -> &'static [RegDesc],
    ) -> Self {
        Self {
            extent,
            locate,
            check,
            read,
            read_pure,
            write,
            peek,
            descs,
            formulas: 0,
            formula_hooks: &[],
            image_hooks: |_| Cow::Borrowed(&[]),
            image: |_| None,
            stalls: false,
        }
    }

    /// The tools' read of `size` bytes at `offset` of `model`'s window at `now` ([`crate::Instance::peek`]): the
    /// decoded register's read view or storage, as a debugger sees it; `None` where no register is or its read
    /// changes the model. It runs no operation: it only sets the recorder's instant to `now`, so a read view reads
    /// that instant.
    pub(crate) fn peek_at(
        &self,
        model: &M,
        (offset, size): (u32, Size),
        now: sim_types::Instant,
    ) -> Option<u32> {
        let at = (self.locate)(offset, size).ok().flatten();
        let access = Mmio::new(offset, size, now).with(Attrs::DEBUG);
        let order = sim_types::track::order();
        at.and_then(|at| sim_types::track::at(now, order, || (self.peek)(model, at, access)))
    }
}

/// The access methods of a register table ([`MappedMemory::new`]): `read`, `read_pure`, `write`, and `peek`.
type Methods<M> = (
    fn(&mut M, Access, Mmio, &mut ReadMemos<'_>, &mut Effects<'_>) -> Response,
    fn(&M, Access, Mmio, &mut ReadMemos<'_>) -> Option<Response>,
    fn(&mut M, Access, Mmio, u32, &mut Effects<'_>) -> Result<(), BusError>,
    fn(&M, Access, Mmio) -> Option<u32>,
);

impl<M> fmt::Debug for MappedMemory<M> {
    /// The extent and whether the model has an access check; the function pointers are left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedMemory")
            .field("extent", &self.extent)
            .field("checked", &self.check.is_some())
            .finish_non_exhaustive()
    }
}

/// A model's access check ([`MappedMemory::check`]).
type AccessCheck<M> = fn(&M, Option<Access>, Attrs, bool) -> Result<(), BusError>;

#[cfg(test)]
#[path = "mapped_tests.rs"]
mod tests;
