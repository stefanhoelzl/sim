//! The generic register-policy layer in front of every register window ([`PolicyLayer`]): it applies the model's
//! own register policy. The chip bus in front of it (e.g. a bus bridge) is the path's front: the elements of the
//! segment the window is placed in (memory-access.md "Stacks").

use crate::model::ModelDef;
use crate::regs::Access;
use crate::{Attrs, BusError, MappedMemory, Request, Response, Size, Warning};

/// The decoding of a window without registers: every access is unmapped.
const fn unmapped(_: u32, _: Size) -> Result<Option<Access>, BusError> {
    Err(BusError::Unmapped)
}

/// The register-policy layer in front of a model's register window (mmio.md "The generic path", machine-description.md
/// "Access path").
///
/// One per placement, built from the model type ([`PolicyLayer::of_model`]) by its owner (the machine for every
/// window, `sim-machine`'s harness, a core's stand-in). It decodes every access to the window under the
/// model's register block and policy, refuses what the policy refuses, answers the offsets without a register
/// itself (`RazWi`: read 0, write ignored), raises their warning ([`Warning::Unmapped`]) into its owner's log and
/// hands every access to a register to the model, decoded: a byte, halfword or unaligned access inside a word
/// on its byte lanes, without a warning. It knows no chip rule: chip middleware (a bus bridge, which widens a
/// narrow access) stands in front of it, in the path's front.
#[derive(Clone, Copy, Debug)]
pub struct PolicyLayer {
    /// The model's decoding (`MappedMemory::locate`).
    locate: fn(u32, Size) -> Result<Option<Access>, BusError>,
    /// The model has an access check (`MappedMemory::check`).
    checked: bool,
}

/// What stands behind a [`PolicyLayer`]: the window's model in its slot and its owner's warning log.
pub trait PolicyNext {
    /// Whether the window's model is in its slot (`false`: it is out because its own handler runs).
    fn present(&self) -> bool;
    /// The model's access check ([`crate::Instance::access_check`]) of an access to the register of `at`
    /// (`None`: an offset without a register) with `attrs`, a write if `write`.
    ///
    /// # Errors
    /// The model's refusal.
    fn check(&self, at: Option<Access>, attrs: Attrs, write: bool) -> Result<(), BusError>;
    /// The access `req` to the register of `at` (the model's read or write).
    ///
    /// # Errors
    /// The model's [`BusError`].
    fn access(&mut self, at: Access, req: &Request) -> Response;
    /// Logs a policy warning of the current access in the owner's log, at once.
    fn warn(&mut self, w: Warning);
}

impl PolicyLayer {
    /// The layer of a window of the `#[model]` model `M`: its register table's; for a model without registers,
    /// one that refuses every access as unmapped (the machine build places no such model).
    #[must_use]
    pub fn of_model<M: ModelDef>() -> Self {
        M::REGISTERS.map_or(Self::UNMAPPED, |table| Self::of_table(&table))
    }

    /// The layer of the register table `table`.
    const fn of_table<M>(table: &MappedMemory<M>) -> Self {
        Self {
            locate: table.locate,
            checked: table.check.is_some(),
        }
    }

    /// The layer of a window without registers: every access is unmapped.
    const UNMAPPED: Self = Self {
        locate: unmapped,
        checked: false,
    };

    /// The decoded register access of every access of `size` at `offset` the layer is transparent for (it
    /// neither answers, refuses nor warns: an access to a register); `None` for the others. A function of the
    /// model type only, so it holds for every instance and state (the machine's place index, mmio.md "The routed
    /// path").
    #[must_use]
    pub fn route(&self, offset: u32, size: Size) -> Option<Access> {
        (self.locate)(offset, size).ok().flatten()
    }

    /// The access `req` (offset in the window) to the model behind `next` (mmio.md "The generic path"): a
    /// model out of its slot refuses with [`BusError::Denied`] before anything else; then the policy's refusal;
    /// an offset without a register answered here (read 0, write ignored, [`Warning::Unmapped`]), for a model with
    /// an access check after the check; every other access to the model, decoded.
    ///
    /// # Errors
    /// [`BusError::Denied`] for a model out of its slot, the policy's refusal, the model's access check or its
    /// access.
    pub fn access(&self, req: &Request, next: &mut impl PolicyNext) -> Response {
        if !next.present() {
            return Err(BusError::Denied);
        }
        let Some(at) = (self.locate)(req.addr(), req.size())? else {
            if self.checked {
                next.check(None, req.attrs(), req.data.is_some())?;
            }
            next.warn(Warning::Unmapped { offset: req.addr() });
            return Ok(0);
        };
        next.access(at, req)
    }
}

#[cfg(test)]
#[path = "bus_policy_tests.rs"]
pub(crate) mod tests;
