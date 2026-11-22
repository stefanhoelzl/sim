//! The bus side of a `#[model]` model's registers (model.md "Read and write methods"): the register table
//! ([`MappedMemory`]) the bus calls, over the read and write methods the macro dispatches per register index
//! ([`RegisterMethods`]), and the access each call gets ([`AccessRequest`]).
//!
//! ```text
//!  bus read  ──► read method of the register ──────────────────────────► read value ──► lanes, read actions
//!            └─► stored word, the field read methods' values merged in ──┘
//!  bus write ──► write method of the register
//!            └─► field modes into storage, write-method fields kept ──► each covered field write method
//! ```

use super::{Access, ReadClass, ReadValue, RegDesc, RegId, RegisterBlock, Unmapped, locate};
use crate::access::{MasterPort, NeutralAttrs, RegisterAccess};
use crate::model::Effects;
use crate::model::cells::FieldValue;
use crate::time::{Anchored, Counter, Now, Timeline};
use crate::{Attrs, BusError, MappedMemory, Mmio, ReadMemos, Response, Size, Warning};
use sim_types::image::{
    ALLOW_APART, ALLOW_FORMULA, ALLOW_LOAD, ALLOW_STORE, ALLOW_VIEW, ImageLayout, ImagePage,
};
use sim_types::track::{self, Completion};
use std::borrow::Cow;
use std::sync::Arc;

/// The formula hook of a register ([`RegisterMethods::FORMULA_HOOKS`]): its formula slot and its read method's field
/// `(mask, lsb)`, `None` for the whole register.
pub(crate) type FormulaHook = (usize, Option<(u32, u32)>);

/// The read and write methods of a `#[model]` model, dispatched by register index (generated code only implements
/// it).
#[doc(hidden)]
pub trait RegisterMethods: Sized + 'static {
    /// The model's register block.
    type Regs: RegisterBlock;
    /// The window's size where the register list states one (`window <bytes>;`, at least the list's extent, which
    /// the macro checks); `None`: the window ends with the list.
    const WINDOW: Option<u32> = None;
    /// What an access to an offset without a register answers (`#[model(.., unmapped = ..)]`, kept until the bus
    /// policies move into the element traits).
    const UNMAPPED: Unmapped = Unmapped::RazWi;
    /// The model's access check (`#[model(.., check = ..)]`, kept until the bus policies move into the element
    /// traits), `None` without one: of an access to the register of the [`Access`] (`None`: an offset without a
    /// register) with the [`Attrs`], a write if the flag is set. It decides every bus access to a register before
    /// the register's methods or storage, and the register-policy layer asks it for the other accesses
    /// ([`MappedMemory::check`]); the generated code calls the model's method through [`access_check`].
    const CHECK: Option<Check<Self>> = None;
    /// The model's access rules (`#[access(..)]`, model.md "Access rules"), `None` without one: of an access to the
    /// register of the index with the attributes, the bits the rules hide, or the error of the first rule that
    /// refuses; `None` for a register no rule covers. Each rule over the register's fields runs, in source order, and
    /// a `Hide` hides its fields. A model without rules compiles every step of hiding out ([`RegisterMethods::RULED`]).
    const RULES: Option<Rules<Self>> = None;
    /// Whether the model has access rules: the hidden bits of an access exist only then.
    const RULED: bool = Self::RULES.is_some();
    /// Per register index: how its read methods serve a read (`mutates`: one takes `&mut self`), `None` for a
    /// register served from storage. An `unmodeled` register's is storage that changes the model
    /// ([`ReadValue::Plain`], `mutates`): its `read_action` marks the first access and answers `None`, storage.
    const READS: &'static [Option<ReadClass>];
    /// Per register index: whether a write method of the whole register serves a write.
    const WRITES: &'static [bool];
    /// Per register index: the bits of the fields with write methods, which a write leaves to the methods.
    const KEPT: &'static [u32];
    /// Per register index: the methods' part of the register's allowance in the register image
    /// ([`image_allowance`]); the descriptors' part is the block's layout.
    const IMAGE_HOOKS: &'static [u8];
    /// Per register index: the formula slot of a register whose one read method takes `&self` and returns an
    /// `Anchored<Counter>`, with the method's field `(mask, lsb)` where it is narrower than the register (`None` for
    /// a register's method and a field of the whole word); `None` for the others.
    const FORMULA_HOOKS: &'static [Option<FormulaHook>];
    /// The number of formula slots.
    const FORMULA_SLOTS: usize;

    /// The register block.
    fn regs(&self) -> &Self::Regs;
    /// The register block, mutable.
    fn regs_mut(&mut self) -> &mut Self::Regs;
    /// The offset of the register an access to register `index` goes to, if `index` is an alias register
    /// (`#[alias(REG, offset = ..)]`; register-dsl.md "Register methods"): a read of the model's cells, like a view.
    fn alias(&self, index: usize) -> Option<u32>;
    /// The bits of register `index` whose fields the parameters rule out (`requires`, model.md "Parameters"): a
    /// write leaves them 0, and a read gives 0 there.
    fn absent(&self, index: usize) -> u32;
    /// The read value of the register `req` addresses from its read methods that take `&self` (`None` without
    /// one); the completion of their replies joined into `timing` (each method below the same).
    fn read_view(&self, req: AccessRequest, timing: &mut Timing) -> Option<Response>;
    /// Per register: whether its read methods take `&self` and one takes `fx` to warn (register-dsl.md "Register
    /// methods"), so its read is no pure read: it reaches [`RegisterMethods::read_warning_view`] with the reader's
    /// effects. The default, empty, is no such register.
    const WARNS: &'static [bool] = &[];
    /// Whether a read or write method returns a `Reply`, so an access may answer timed ([`MappedMemory::stalls`]).
    const STALLS: bool = false;
    /// The read value of the register `req` addresses from its read methods that take `&self` when one takes `fx`
    /// to warn (`None` without one, the default); `raised` takes each field read method's warnings with its field's
    /// bits.
    fn read_warning_view(
        &self,
        req: AccessRequest,
        fx: &mut Effects<'_>,
        raised: &mut FieldBits<'_>,
        timing: &mut Timing,
    ) -> Option<Response> {
        let _ = (req, fx, raised, timing);
        None
    }
    /// The counter of the formula read method of the register `req` addresses and the register's stored word, as
    /// the method's field merges into it (`None` without one): the read value of [`RegisterMethods::read_view`] as
    /// the register image serves it, the counter in the field of [`RegisterMethods::FORMULA_HOOKS`] beside the
    /// word's other bits.
    fn formula(&self, req: AccessRequest) -> Option<(Anchored<Counter>, u32)>;
    /// The read value of the register `req` addresses from its read methods, one of which takes `&mut self`
    /// (`None` without one).
    fn read_action(
        &mut self,
        req: AccessRequest,
        fx: &mut Effects<'_>,
        timing: &mut Timing,
    ) -> Option<Response>;
    /// The write methods of the register `req` addresses for the bus value `data` (register position): the
    /// register's method, or each field method whose bits the access's lanes cover; of an element of an `unmodeled`
    /// register, the mark of its first access, which warns `Unmodeled { offset }` once (register-dsl.md "Details and
    /// edge cases").
    ///
    /// # Errors
    /// The error answer of a write method.
    fn write_methods(
        &mut self,
        req: AccessRequest,
        data: u32,
        fx: &mut Effects<'_>,
        timing: &mut Timing,
    ) -> Result<(), BusError>;
}

/// The access check of a model's register table ([`RegisterMethods::CHECK`], [`MappedMemory::check`]).
type Check<M> = fn(&M, Option<Access>, Attrs, bool) -> Result<(), BusError>;

/// The access rules of a model's register table ([`RegisterMethods::RULES`], `ModelDef::RULES`).
pub(crate) type Rules<M> = fn(&M, usize, &NeutralAttrs) -> Option<Result<u32, BusError>>;

/// The direction of a bus access, as a model's access check (`#[model(.., check = ..)]`) sees it.
///
/// ```
/// use sim_periph::regs::{AccessDir, RegId};
/// use sim_periph::{Attrs, BusError};
///
/// /// Privileged only, but for a debugger; a read of any register is free.
/// fn check(reg: Option<RegId>, attrs: Attrs, dir: AccessDir) -> Result<(), BusError> {
///     let free = dir == AccessDir::Read && reg.is_some();
///     if free || attrs.is_privileged() || attrs.debug {
///         Ok(())
///     } else {
///         Err(BusError::Denied)
///     }
/// }
/// assert_eq!(check(None, Attrs::UNPRIVILEGED, AccessDir::Read), Err(BusError::Denied));
/// assert_eq!(check(None, Attrs::DEBUG, AccessDir::Write), Ok(()));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessDir {
    /// A load.
    Read,
    /// A store.
    Write,
}

/// The access check `check` of `model` (`#[model(.., check = ..)]`) for an access to the register of `at`
/// (`None`: an offset without a register) with `attrs`, a write if `write`: the register's [`RegId`] and the
/// [`AccessDir`] are what the model's method takes.
///
/// # Errors
/// The model's refusal.
#[doc(hidden)]
pub fn access_check<M: RegisterMethods>(
    check: fn(&M, Option<RegId>, Attrs, AccessDir) -> Result<(), BusError>,
    model: &M,
    at: Option<Access>,
    attrs: Attrs,
    write: bool,
) -> Result<(), BusError> {
    let reg = at.map(|at| {
        let desc = &model.regs().descs()[at.index()];
        RegId {
            index: at.index(),
            offset: desc.offset,
            writable: desc.writable() != 0,
        }
    });
    let dir = if write {
        AccessDir::Write
    } else {
        AccessDir::Read
    };
    check(model, reg, attrs, dir)
}

/// The access `at` of `model` for the access `access`, a write if `write`, after the access check and the access
/// rules (model.md "Access rules"): with the bits the rules hide hidden. An access the rules in front of a chain's
/// window target decided ([`super::block::access_hiding`]) carries their verdict, so no rule runs again.
///
/// # Errors
/// The refusal of the access check or of an access rule.
fn checked<M: RegisterMethods>(
    model: &M,
    at: Access,
    access: Mmio,
    write: bool,
) -> Result<Access, BusError> {
    M::CHECK.map_or(Ok(()), |check| check(model, Some(at), access.attrs, write))?;
    // A copy of this function runs one side of the constant only, so the choice is a closure, and the rules' answer
    // is taken apart outside the copies (coverage counts the best copy of a generic function).
    // Without a verdict (no rule covers the register, or the rules decided before) nothing more is hidden.
    let rules = M::RULES.filter(|_| !at.decided());
    let verdict = rules.and_then(|rules| rules(model, at.index(), &access.attrs.without_master()));
    hiding(at, verdict.unwrap_or(Ok(0)))
}

/// The access `at` with the bits `hidden` hidden, or the rules' refusal.
///
/// # Errors
/// The refusal of an access rule.
fn hiding(at: Access, hidden: Result<u32, BusError>) -> Result<Access, BusError> {
    Ok(at.hiding(hidden?))
}

/// What an access rule `access` decides for the field bits `mask` (register position): a `Hide` adds them to
/// `hidden`.
///
/// # Errors
/// The error of a `Refuse`.
#[doc(hidden)]
pub fn rule<E: Into<BusError>>(
    hidden: &mut u32,
    mask: u32,
    access: RegisterAccess<E>,
) -> Result<(), BusError> {
    match access {
        RegisterAccess::Allow => Ok(()),
        RegisterAccess::Hide => {
            *hidden |= mask;
            Ok(())
        }
        RegisterAccess::Refuse(e) => Err(e.into()),
    }
}

/// The allowance `allow` of a register of a model with an access check (`#[model(.., check = ..)]`), or of a register
/// under an access rule (`#[access(..)]`), in the register image: no load, store, view, or formula, so every access
/// takes the call, its check, and its rules; the view slot apart stays a fact of the register's layout.
#[doc(hidden)]
#[must_use]
pub const fn checked_allowance(allow: u8) -> u8 {
    allow & ALLOW_APART
}

/// The warnings a view that warns raised, in the order raised, each with its register bits (register-dsl.md
/// "Register methods"): a field read method's carry its field's bits, so a sub-word read reports only the warnings
/// whose bits lie in the byte lanes it reads; a register read method's carry all bits, so every read reports them.
#[doc(hidden)]
#[derive(Debug)]
pub struct FieldBits<'a> {
    raised: &'a mut Vec<(Warning, u32)>,
    /// The number of warnings before the view ran.
    start: usize,
}

impl<'a> FieldBits<'a> {
    /// `method`'s answer and the warnings it raises to `fx`, each with its bits in `raised` (cleared first); those no
    /// field tagged with all bits.
    pub fn raise<R>(
        raised: &'a mut Vec<(Warning, u32)>,
        fx: &mut Effects<'_>,
        method: impl FnOnce(&mut Effects<'_>, &mut Self) -> R,
    ) -> R {
        raised.clear();
        let mut bits = Self {
            raised,
            start: fx.mark(),
        };
        let out = method(fx, &mut bits);
        bits.field(fx, u32::MAX);
        out
    }

    /// Tags the warnings `fx` holds after those tagged so far with the bits `bits` of the field whose read method
    /// raised them.
    pub fn field(&mut self, fx: &Effects<'_>, bits: u32) {
        let untagged = fx.since(self.start + self.raised.len());
        self.raised.extend(untagged.iter().map(|&w| (w, bits)));
    }
}

/// One bus access to a register of a `#[model]` model, owned: what the register's generated request type
/// (`SpiTxdrRequest`, model.md "Read and write methods") holds and gives its method.
///
/// Its master port, attributes, size, and lanes differ between the reads one memo answers, so reading one marks the
/// method's result unmemoizable ([`track::unmemoizable`]). Its register index and lanes reach
/// the generated dispatch without a record ([`AccessRequest::index`], [`AccessRequest::lanes`]).
///
/// ```
/// use sim_periph::__private::AccessRequest;
/// use sim_periph::access::{MasterPort, NeutralAttrs};
/// use sim_periph::{Instant, MasterId, Mmio, Size};
///
/// let req = AccessRequest::new(Mmio::new(0x6, Size::Half, Instant::ZERO), 1, 0xFFFF_0000);
/// assert_eq!((req.size(), req.recorded_lanes()), (Size::Half, 0xFFFF_0000));
/// assert_eq!(req.master(), MasterPort::from(MasterId::new(0)));
/// assert_eq!(*req.attrs(), NeutralAttrs::PRIVILEGED);
/// ```
///
/// It has no `PartialEq`: a comparison would read the attributes without the record.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct AccessRequest {
    size: Size,
    attrs: NeutralAttrs,
    master: MasterPort,
    index: usize,
    lanes: u32,
    hidden: u32,
}

impl AccessRequest {
    /// The access `mmio` to the register of index `index`, in its bits `lanes` (register position): the master of
    /// the old access path's attributes becomes the request's master port, the rest its attributes.
    #[must_use]
    pub fn new(mmio: Mmio, index: usize, lanes: u32) -> Self {
        Self {
            size: mmio.size,
            attrs: mmio.attrs.without_master(),
            master: MasterPort::from(mmio.attrs.master),
            index,
            lanes,
            hidden: 0,
        }
    }

    /// The access `mmio` that the decoded access `at` of a model of type `M` addresses, with the bits its access rules
    /// hide.
    fn of<M: RegisterMethods>(mmio: Mmio, at: Access) -> Self {
        Self {
            hidden: at.hidden_if(M::RULED),
            ..Self::new(mmio, at.index(), at.lanes_if(M::RULED))
        }
    }

    /// The master port that issued the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn master(&self) -> MasterPort {
        track::unmemoizable();
        self.master
    }

    /// The bus attributes of the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn attrs(&self) -> &NeutralAttrs {
        track::unmemoizable();
        &self.attrs
    }

    /// The size of the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn size(&self) -> Size {
        track::unmemoizable();
        self.size
    }

    /// The bits of the register the access addresses (its byte lanes in register position): reading it marks
    /// the method's result unmemoizable. The requests' public `lanes()` reads it.
    #[must_use]
    pub fn recorded_lanes(&self) -> u32 {
        track::unmemoizable();
        self.lanes
    }

    /// The register index of the addressed register, for the dispatch: no record (the memo is per index).
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// The addressed bits, for the dispatch of a write: no record (a write isn't memoized).
    #[must_use]
    pub const fn lanes(&self) -> u32 {
        self.lanes
    }

    /// Whether the access rules hide none of the field bits `mask` (register position), for the dispatch of a read
    /// action: the read method of a hidden field isn't called. No record: a read with hidden bits takes no memo.
    #[must_use]
    pub const fn shows(&self, mask: u32) -> bool {
        self.hidden & mask == 0
    }
}

/// The register table of the `#[model]` model `M`: its block's extent and decoding, and the forms here.
#[doc(hidden)]
#[must_use]
pub const fn registers<M: RegisterMethods>() -> MappedMemory<M> {
    MappedMemory {
        formulas: M::FORMULA_SLOTS,
        formula_hooks: M::FORMULA_HOOKS,
        image_hooks: instance_hooks::<M>,
        image: image::<M>,
        stalls: M::STALLS,
        ..MappedMemory::new(
            window_of::<M>(),
            locate_in::<M>,
            M::CHECK,
            (read::<M>, read_pure::<M>, write::<M>, peek::<M>),
            descs::<M>,
        )
    }
}

/// The size of `M`'s window: the `WINDOW` its register list states, else the list's extent.
const fn window_of<M: RegisterMethods>() -> u32 {
    window_or(M::WINDOW, <M::Regs as RegisterBlock>::EXTENT)
}

/// `window` where the list states one, else `extent`: one function for every model, so the choice is one code path
/// whichever model a test builds.
const fn window_or(window: Option<u32>, extent: u32) -> u32 {
    match window {
        Some(bytes) => bytes,
        None => extent,
    }
}

/// The image of `M`'s register block with its layout, which lose their page count together here.
fn image<M: RegisterMethods>(model: &M) -> Option<(Arc<[ImagePage]>, &'static ImageLayout)> {
    struct Take(Option<(Arc<[ImagePage]>, &'static ImageLayout)>);
    impl super::ImageVisitor for Take {
        fn image<const P: usize>(
            &mut self,
            image: &sim_types::image::RegisterImage<P>,
            layout: &'static sim_types::image::SizedLayout<P>,
        ) {
            self.0 = Some((image.pages(), layout.layout()));
        }
    }
    let mut take = Take(None);
    model.regs().visit_image(&mut take);
    take.0
}

/// The read value of the `&self` read methods of `at` through the views' memos: a formula's from its slot, its shape
/// (the whole register or its field) chosen when its memo computes it (`Formula::of`), any other's from its memo.
fn shared<M: RegisterMethods>(
    model: &M,
    (at, access): (Access, Mmio),
    memos: &mut ReadMemos<'_>,
    timing: &mut Timing,
) -> Option<Response> {
    let (index, req) = (at.index(), AccessRequest::of::<M>(access, at));
    let hook = &M::FORMULA_HOOKS[index];
    match hook {
        Some((slot, field)) => memos.formula((index, *slot), || {
            let formula = model.formula(req);
            formula.map(|(counter, word)| crate::request::Formula::of(counter, *field, word))
        }),
        None => memos.shared(index, || model.read_view(req, timing)),
    }
}

/// The methods' part of a register's allowance in the register image: a load and a store without methods. A
/// read method takes both away and allows the view slot apart, and a view (all `&self`, `shared`) or a formula
/// (`counter`). A write method takes the store away. A field the parameters rule out takes more away, on the
/// instances whose parameters rule it out only ([`instance_hooks`]).
#[doc(hidden)]
#[must_use]
pub const fn image_allowance((reads, shared, counter): (bool, bool, bool), writes: bool) -> u8 {
    let mut allow = ALLOW_LOAD | ALLOW_STORE;
    if reads {
        allow = ALLOW_APART;
        if shared {
            allow |= if counter { ALLOW_FORMULA } else { ALLOW_VIEW };
        }
    }
    if writes {
        allow &= !ALLOW_STORE;
    }
    allow
}

/// The methods' part of the allowance of `model`'s registers: `M::IMAGE_HOOKS`, where a register has a field the
/// instance's parameters rule out ([`RegisterMethods::absent`]) without a view, a formula, or a store, because each
/// serves the register's bits past the bus path that keeps the field 0. An instance whose parameters rule out no
/// field borrows the static table.
fn instance_hooks<M: RegisterMethods>(model: &M) -> Cow<'static, [u8]> {
    let hooks = M::IMAGE_HOOKS;
    let ruled_out = |index: usize| model.absent(index) != 0;
    if !(0..hooks.len()).any(ruled_out) {
        return Cow::Borrowed(hooks);
    }
    let withheld = ALLOW_VIEW | ALLOW_FORMULA | ALLOW_STORE;
    let own = hooks.iter().enumerate();
    Cow::Owned(
        own.map(|(i, &a)| if ruled_out(i) { a & !withheld } else { a })
            .collect(),
    )
}

/// The decoding of an access under the model's unmapped policy.
fn locate_in<M: RegisterMethods>(offset: u32, size: Size) -> Result<Option<Access>, BusError> {
    locate::<M::Regs>(offset, size, M::UNMAPPED)
}

/// The descriptions of `M`'s registers.
fn descs<M: RegisterMethods>(model: &M) -> &'static [RegDesc] {
    model.regs().descs()
}

/// The bus read of `at`: of an alias register, the read of its target (register-dsl.md "Register methods"); else
/// [`read_at`].
fn read<M: RegisterMethods>(
    model: &mut M,
    at: Access,
    access: Mmio,
    memos: &mut ReadMemos<'_>,
    fx: &mut Effects<'_>,
) -> Response {
    // The rules may hide every addressed bit: then no method or read action runs, and the read gives 0.
    let Some(at) = admitted(model, at, access, false)? else {
        return Ok(0);
    };
    match model.alias(at.index()) {
        None => read_at(model, at, access, memos, fx),
        Some(to) => match forward(model, (at, access), to, fx, false)? {
            Some((at, access)) => read_at(model, at, access, memos, fx),
            None => Ok(0),
        },
    }
}

/// The access `at` of `model` for the access `access`, a write if `write`, after the access check and the access
/// rules ([`checked`]); `None` if the rules hide every addressed bit, so that no method, store, or read action runs.
///
/// # Errors
/// The refusal of the access check or of an access rule.
#[expect(
    clippy::inline_always,
    reason = "p2_timebase callgrind, gate profile: 20 384 821 Ir/iter not inlined, 20 283 626 always inlined"
)]
#[inline(always)]
fn admitted<M: RegisterMethods>(
    model: &M,
    at: Access,
    access: Mmio,
    write: bool,
) -> Result<Option<Access>, BusError> {
    let at = checked(model, at, access, write)?;
    // Without rules the condition folds to `true`: no access is hidden.
    Ok((!M::RULED || at.lanes_if(M::RULED) != 0).then_some(at))
}

/// The access `access` to alias register `at`, forwarded to the register at offset `to` and decoded as the
/// register-policy layer decodes a bus access there: the same size at the same place in the register, the policy's
/// warning to `fx`, then the target's access check and rules ([`admitted`], a write if `write`), as for a bus
/// access to it; `None` for an offset without a register (read as zero, write ignored) or a target whose rules
/// hide every addressed bit.
///
/// # Errors
/// The policy's refusal of the forwarded access, or the refusal of the target's check or rules.
fn forward<M: RegisterMethods>(
    model: &M,
    (at, access): (Access, Mmio),
    to: u32,
    fx: &mut Effects<'_>,
    write: bool,
) -> Result<Option<(Access, Mmio)>, BusError> {
    let within = access.offset - model.regs().descs()[at.index()].offset;
    let access = Mmio {
        offset: to.saturating_add(within),
        ..access
    };
    let Some(at) = locate_in::<M>(access.offset, access.size)? else {
        fx.warn(Warning::Unmapped {
            offset: access.offset,
        });
        return Ok(None);
    };
    Ok(admitted(model, at, access, write)?.map(|at| (at, access)))
}

/// The bus read of a register `at`, crossed to the master if its read methods' replies made it timed ([`crossed`]).
fn read_at<M: RegisterMethods>(
    model: &mut M,
    at: Access,
    access: Mmio,
    memos: &mut ReadMemos<'_>,
    fx: &mut Effects<'_>,
) -> Response {
    let mut timing = None;
    let response = read_value(model, (at, access), (memos, fx), &mut timing);
    crossed(response, timing)
}

/// The bus read of a register `at`: the read methods or storage, then the addressed lanes and the read actions; the
/// completion of the methods' replies joined into `timing`.
fn read_value<M: RegisterMethods>(
    model: &mut M,
    (at, access): (Access, Mmio),
    (memos, fx): (&mut ReadMemos<'_>, &mut Effects<'_>),
    timing: &mut Timing,
) -> Response {
    let index = at.index();
    let value = method_answer(model, (at, access), memos, fx, timing)
        .unwrap_or_else(|| Ok(stored(model, index)))?;
    // A stalled attempt is no access yet: the read actions take effect at the repeat. The choice is a closure, so a
    // copy of this function needs no stalling model to run it.
    Ok(stalled(timing, value).unwrap_or_else(|| read_done(model, at, value)))
}

/// The value `value` of a stalled attempt (`timing` repeats the access), which answers it as it is; `None` for a
/// read that takes effect.
const fn stalled(timing: &Timing, value: u32) -> Option<u32> {
    if repeats(timing) { Some(value) } else { None }
}

/// The bus read of a register `at` that takes effect, its read methods' or storage's value `value`: the read
/// actions, then the addressed lanes.
fn read_done<M: RegisterMethods>(model: &mut M, at: Access, value: u32) -> u32 {
    let index = at.index();
    model.regs_mut().read_actions(index, at.lanes_if(M::RULED));
    let absent = model.absent(index);
    if absent != 0
        && let Some(word) = word_of::<M>(index)
    {
        // A read action sets no bit of an absent field: an `rs` bit there stays 0.
        let stored = model.regs().word(word);
        model.regs_mut().store_word(word, stored & !absent);
    }
    at.extract_if(
        M::RULED,
        model.regs().descs()[index].read_value(value) & !absent,
    )
}

/// The read value of register `at` from its read methods (`None` for storage): a read action's, a view that warns'
/// with the reader's effects `fx`, or a view's.
fn method_answer<M: RegisterMethods>(
    model: &mut M,
    (at, access): (Access, Mmio),
    memos: &mut ReadMemos<'_>,
    fx: &mut Effects<'_>,
    timing: &mut Timing,
) -> Option<Response> {
    let (index, req) = (at.index(), AccessRequest::of::<M>(access, at));
    match M::READS[index] {
        Some(ReadClass { mutates: true, .. }) => {
            read_action(model, (req, at.hidden_if(M::RULED)), (memos, fx), timing)
        }
        Some(_) if warns::<M>(index) => memos
            .warning_view((index, at.lanes_if(M::RULED), fx), |fx, raised| {
                model.read_warning_view(req, fx, raised, timing)
            }),
        Some(_) => shared(model, (at, access), memos, timing),
        None => None,
    }
}

/// The read value of the register `req` addresses from its read methods, one of which takes `&mut self`, with the
/// bits `hidden` the rules hide: through its memo, or, with hidden bits, a call, since the read methods of hidden
/// fields don't run and the answer is no memo's.
fn read_action<M: RegisterMethods>(
    model: &mut M,
    (req, hidden): (AccessRequest, u32),
    (memos, fx): (&mut ReadMemos<'_>, &mut Effects<'_>),
    timing: &mut Timing,
) -> Option<Response> {
    if hidden != 0 {
        return model.read_action(req, fx, timing);
    }
    memos.action((req.index(), fx), |fx| model.read_action(req, fx, timing))
}

/// Whether the read methods of register `index` of `M` take `&self` and one takes `fx` to warn
/// ([`RegisterMethods::WARNS`]).
fn warns<M: RegisterMethods>(index: usize) -> bool {
    M::WARNS.get(index).copied().unwrap_or(false)
}

/// The bus read of `at` if it changes nothing and warns nothing (no read actions, no `&mut self` read method whose
/// memo is red or kept warnings, no view that warns).
fn read_pure<M: RegisterMethods>(
    model: &M,
    at: Access,
    access: Mmio,
    memos: &mut ReadMemos<'_>,
) -> Option<Response> {
    let at = match admitted(model, at, access, false) {
        Ok(Some(at)) => at,
        Ok(None) => return Some(Ok(0)),
        Err(refused) => return Some(Err(refused)),
    };
    let index = at.index();
    let desc = &model.regs().descs()[index];
    if desc.storage_read_class().mutates | warns::<M>(index) {
        return None;
    }
    let mut timing = None;
    let answer = match M::READS[index] {
        Some(ReadClass { mutates: true, .. }) => memos.green(index)?,
        Some(_) => shared(model, (at, access), memos, &mut timing),
        None => None,
    };
    let value = answer.unwrap_or_else(|| Ok(stored(model, index)));
    let absent = model.absent(index);
    Some(crossed(
        value.map(|v| at.extract_if(M::RULED, desc.read_value(v) & !absent)),
        timing,
    ))
}

/// The bus write of `value` to `at`: of an alias register, the write of its target (register-dsl.md "Register
/// methods"); else [`write_at`].
fn write<M: RegisterMethods>(
    model: &mut M,
    at: Access,
    access: Mmio,
    value: u32,
    fx: &mut Effects<'_>,
) -> Result<(), BusError> {
    // The rules may hide every addressed bit: then no method runs, and the write changes nothing.
    let Some(at) = admitted(model, at, access, true)? else {
        return Ok(());
    };
    match model.alias(at.index()) {
        None => write_at(model, at, access, value, fx),
        Some(to) => match forward(model, (at, access), to, fx, true)? {
            Some((at, access)) => write_at(model, at, access, value, fx),
            None => Ok(()),
        },
    }
}

/// The bus write of `value` to a register `at`, crossed to the master if its write methods' replies made it timed
/// ([`crossed`]): a timed write answers 0.
fn write_at<M: RegisterMethods>(
    model: &mut M,
    at: Access,
    access: Mmio,
    value: u32,
    fx: &mut Effects<'_>,
) -> Result<(), BusError> {
    let mut timing = None;
    let written = write_value(model, (at, access), value, fx, &mut timing);
    crossed(written.map(|()| 0), timing).map(drop)
}

/// The bus write of `value` to a register `at`: the register's write method, or storage through the field modes
/// with the write-method fields kept, then their methods ([`write_fields`]); the completion of the methods' replies
/// joined into `timing`. A register served by read methods has no storage: its write methods take the write alone,
/// over its reset value from the register list.
fn write_value<M: RegisterMethods>(
    model: &mut M,
    (at, access): (Access, Mmio),
    value: u32,
    fx: &mut Effects<'_>,
    timing: &mut Timing,
) -> Result<(), BusError> {
    let index = at.index();
    let (req, placed) = (
        AccessRequest::of::<M>(access, at),
        at.place_if(M::RULED, value),
    );
    if M::WRITES[index] {
        return model.write_methods(req, placed, fx, timing);
    }
    let Some(word) = word_of::<M>(index) else {
        return model.write_methods(req, placed, fx, timing);
    };
    if M::KEPT[index] != 0 {
        return write_fields(model, (at, req, word), value, fx, timing);
    }
    // The absent fields keep their stored bits (0). The store isn't folded: no field method runs.
    let absent = model.absent(index);
    let mut reg = model.regs_mut().reg_mut(word);
    let storage = reg.write(placed, at.lanes_if(M::RULED));
    // No branch: putting no bits changes nothing, and one copy of this function needs no absent field to run it.
    reg.put(absent, storage.old);
    drop(reg);
    model.write_methods(req, placed, fx, timing)
}

/// The bus write of `value` to a register `at` with field write methods (`req`, its request; `word`, the storage
/// index of its word).
///
/// The methods of one write read the register as before the write, and the write's changes take effect together
/// after the last one: the storage fields' new bits, and each method's stored bits over them. The stores of the
/// register's own word fold into the block's register write in progress ([`RegisterBlock::begin_write`]), and the
/// end of the write stores the word once, with one record of the cells it changed. If a method answers an error,
/// the register and its write-once locks stay as before the write; a method's writes to other registers and to
/// cells take effect at once and stay.
/// A stall answers no error: the methods' own stores of the attempt take effect, the storage fields keep their bits,
/// and the access repeats.
fn write_fields<M: RegisterMethods>(
    model: &mut M,
    (at, req, word): (Access, AccessRequest, usize),
    value: u32,
    fx: &mut Effects<'_>,
    timing: &mut Timing,
) -> Result<(), BusError> {
    let index = at.index();
    // The write-method fields and the absent fields keep their stored bits (0 for an absent one).
    let kept = M::KEPT[index] | model.absent(index);
    let (stored, old, locks) = {
        let mut reg = model.regs_mut().reg_mut(word);
        let locks = reg.locks();
        let storage = reg.write(at.place_if(M::RULED, value), at.lanes_if(M::RULED));
        reg.discard();
        let stored = (storage.new & !kept) | (storage.old & kept);
        (stored, storage.old, locks)
    };
    model.regs_mut().begin_write(word);
    let written = model.write_methods(req, at.place_if(M::RULED, value), fx, timing);
    let (bits, changed) = model.regs_mut().end_write();
    let repeat = repeats(timing);
    let mut reg = model.regs_mut().reg_mut(word);
    match written {
        // A stalled attempt commits only the methods' own stores; the storage fields take the write at the repeat.
        Ok(()) if repeat => {
            reg.set_bits((old & !changed) | (bits & changed));
            reg.set_locks(locks);
        }
        Ok(()) => reg.set_bits((stored & !changed) | (bits & changed)),
        Err(_) => reg.set_locks(locks),
    }
    drop(reg);
    written
}

/// The storage index of the word of register `index` of `M`, `None` for a register served by read methods.
fn word_of<M: RegisterMethods>(index: usize) -> Option<usize> {
    <M::Regs as RegisterBlock>::word_of(index)
}

/// The stored word of register `index` of `model`, which records a read of its field cells; of a register served by
/// read methods, which has no word, its reset value from the register list.
pub(super) fn stored<M: RegisterMethods>(model: &M, index: usize) -> u32 {
    word_of::<M>(index).map_or_else(
        || model.regs().descs()[index].reset,
        |word| model.regs().word(word),
    )
}

/// The tools' read of `at`: the `&self` read methods or storage, without read actions; `None` for a register
/// whose read method takes `&mut self` or answers an error; a view that warns warns nothing here. A read served from
/// storage that can change the model (an `unmodeled` register's, which marks its first access) peeks its storage.
fn peek<M: RegisterMethods>(model: &M, at: Access, access: Mmio) -> Option<u32> {
    let index = at.index();
    let value = match M::READS[index] {
        None
        | Some(ReadClass {
            value: ReadValue::Plain,
            ..
        }) => stored(model, index),
        Some(ReadClass { mutates: true, .. }) => return None,
        Some(_) => {
            let req = AccessRequest::of::<M>(access, at);
            let read = if warns::<M>(index) {
                // A tool's read raises no warning: a view's warnings are the guest's reads'.
                let (mut dropped, mut bits) = (Vec::new(), Vec::new());
                let fx = &mut Effects::new(&mut dropped);
                FieldBits::raise(&mut bits, fx, |fx, raised| {
                    model.read_warning_view(req, fx, raised, &mut None)
                })
            } else {
                // A tool's read computes no timing: it hands the master no timed answer.
                model.read_view(req, &mut None)
            };
            read.and_then(Result::ok)?
        }
    };
    Some(at.extract_if(
        M::RULED,
        model.regs().descs()[index].read_value(value) & !model.absent(index),
    ))
}

/// The bits of read value `v`.
#[doc(hidden)]
pub fn answer<V: FieldValue>(v: V) -> Response {
    Ok(v.bits())
}

/// The bits of read value `v`, or its error answer.
///
/// # Errors
/// The error answer `E`.
#[doc(hidden)]
pub fn answer_result<V: FieldValue, E: Into<BusError>>(v: Result<V, E>) -> Response {
    v.map(FieldValue::bits).map_err(Into::into)
}

/// The bits of reply `v`, or its error answer; its completion joined into the access's `timing`. A stall reads 0
/// in its attempt: the repeat answers.
///
/// # Errors
/// The error answer `E`.
#[doc(hidden)]
pub fn answer_reply<V: FieldValue, E: Into<BusError>>(
    v: crate::model::Reply<V, E>,
    timing: &mut Timing,
) -> Response {
    v.into_unrecorded(timing).map_or(Ok(0), answer_result)
}

/// The bits of `timeline`'s value at the read's instant; its next change is the expiry of the read's memo.
#[doc(hidden)]
pub fn answer_timeline<T: Timeline>(timeline: &T) -> Response
where
    T::Value: FieldValue,
{
    Ok(Now::default().value(timeline).bits())
}

/// The answer of a write method that returns a `Result`.
///
/// # Errors
/// The error answer `E`.
#[doc(hidden)]
pub fn written_result<E: Into<BusError>>(v: Result<(), E>) -> Result<(), BusError> {
    v.map_err(Into::into)
}

/// The answer of a write method that returns a `Reply`; its completion joined into the access's `timing`. A stall
/// is no error: its attempt's writes take effect.
///
/// # Errors
/// The error answer `E`.
#[doc(hidden)]
pub fn written_reply<E: Into<BusError>>(
    v: crate::model::Reply<(), E>,
    timing: &mut Timing,
) -> Result<(), BusError> {
    v.into_unrecorded(timing).map_or(Ok(()), written_result)
}

/// The completion of one register access, joined over the replies of its methods (`None`: untimed).
#[doc(hidden)]
pub type Timing = Option<Completion>;

/// Whether `timing` repeats the access: its attempt is no access, so the access's own effects wait for the repeat.
const fn repeats(timing: &Timing) -> bool {
    matches!(timing, Some(Completion::Repeat(_)))
}

/// The answer `response` of one register access, after its read actions and its writes, for the master: a timed
/// one crosses as the marker [`BusError::Timed`], the answer and its completion in the recorder's timed slot
/// ([`track::put_timed`]), so a response stays a word or an error ([`completion`]).
fn crossed(response: Response, timing: Timing) -> Response {
    match timing {
        None => response,
        Some(completion) => Err(track::put_timed(response, completion)),
    }
}

/// The answer of a register access its master issued, `response`, and when the access completes if it is timed:
/// the master takes the timed slot right after the access, for the marker only ([`crossed`]). A marker without an
/// answer in the slot stays an untimed bus error.
#[doc(hidden)]
pub fn completion(response: Response) -> (Response, Timing) {
    let Err(BusError::Timed(_)) = response else {
        return (response, None);
    };
    match track::take_timed() {
        None => (response, None),
        Some(track::Timed { answer, completion }) => (answer, Some(completion)),
    }
}

/// Register value `word` with the bits `mask` replaced by `bits` (field position, from bit `lsb`).
#[doc(hidden)]
#[must_use]
pub const fn merge(word: u32, mask: u32, lsb: u32, bits: u32) -> u32 {
    (word & !mask) | ((bits << lsb) & mask)
}

/// The field value of the bits `mask` (from bit `lsb`) of the bus value `data`.
#[must_use]
pub(crate) fn field_of<V: FieldValue>(data: u32, mask: u32, lsb: u32) -> V {
    V::from_bits((data & mask) >> lsb)
}

/// The value a bus write of `data` (register position) in the bits `lanes` gives its register, whose old word `old`
/// reads: `data` in the written lanes, the old word in the others. A write that covers the whole word reads no old
/// word. The one lane merge of a write method's request, a field's and a register's.
#[doc(hidden)]
#[must_use]
#[inline]
pub fn lane_merged(lanes: u32, data: u32, old: impl FnOnce() -> u32) -> u32 {
    if lanes == u32::MAX {
        data
    } else {
        (old() & !lanes) | (data & lanes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regs::testing::TestRegs;
    use sim_types::Instant;
    use sim_types::track::{self, RowPlace};

    /// The framework's own read of a method's reply isn't a step's read of a reply: a walk records none.
    #[test]
    fn the_answer_of_a_method_s_reply_is_an_unrecorded_read() {
        use crate::model::Reply;
        use sim_types::track::{self, Table};
        let mut reads = Vec::new();
        track::walk(Table::Machine, &mut reads, || {
            let mut timing = None;
            assert_eq!(
                answer_reply(Reply::<u32, BusError>::ok(5), &mut timing),
                Ok(5)
            );
            assert_eq!(
                written_reply(Reply::<(), BusError>::err(BusError::Denied), &mut timing),
                Err(BusError::Denied)
            );
            assert_eq!(timing, None, "untimed");
        });
        assert_eq!(reads, []);
    }

    /// The response of one access whose methods answer `f` at 15 ps, as an entry runs it, crossed to the master; the
    /// timed slot empty before.
    fn cross(f: impl FnOnce(&mut Timing) -> Response) -> Response {
        let _ = track::take_timed();
        track::at(Instant::from_ps(15), 0, || {
            let mut timing = None;
            let response = f(&mut timing);
            crossed(response, timing)
        })
    }

    /// One edge of root / 10, the first after 15 ps at 20 ps.
    fn one_edge() -> crate::time::Latency {
        crate::time::Latency::edges(
            &crate::time::check::anchor(crate::Clock::root().divide(10)),
            1,
        )
    }

    /// A completion at `ps`.
    const fn at(ps: u64) -> Completion {
        Completion::At(Some(Instant::from_ps(ps)))
    }

    /// A timed value crosses as the marker with the answer in the slot; the master takes both, once.
    #[test]
    fn a_timed_read_crosses_with_its_answer_in_the_slot() {
        use crate::model::Reply;
        let response = cross(|t| answer_reply(Reply::<u32, BusError>::ok(5).after(one_edge()), t));
        let marker = response.map_err(|e| e.to_string());
        assert_eq!(marker, Err("timed answer".to_owned()), "the marker");
        assert_eq!(completion(response), (Ok(5), Some(at(20))));
        assert_eq!(track::take_timed(), None, "taken");
    }

    /// A timed error and a timed write cross as the marker too: the error and the write's 0 in the slot.
    #[test]
    fn a_timed_error_and_a_timed_write_cross() {
        use crate::model::Reply;
        let refused = cross(|t| {
            answer_reply(
                Reply::<u32, BusError>::err(BusError::Denied).after(one_edge()),
                t,
            )
        });
        assert_eq!(completion(refused), (Err(BusError::Denied), Some(at(20))));
        let written = cross(|t| {
            written_reply(Reply::<(), BusError>::ok(()).after(one_edge()), t).map(|()| 0)
        });
        assert_eq!(completion(written), (Ok(0), Some(at(20))));
    }

    /// A stall reads 0 in its attempt and crosses as a repeat.
    #[test]
    fn a_stall_crosses_as_a_repeat() {
        use crate::model::Reply;
        use crate::time::Step;
        let busy = Step::now(true).then_at(Instant::from_ps(30), false);
        let response =
            cross(|t| answer_reply(Reply::<u32, BusError>::stall_until(&busy, false), t));
        let repeat = Some(Completion::Repeat(Some(Instant::from_ps(30))));
        assert_eq!(completion(response), (Ok(0), repeat));
        let written = cross(|t| {
            written_reply(Reply::<(), BusError>::stall_until(&busy, false), t).map(|()| 0)
        });
        assert_eq!(
            completion(written),
            (Ok(0), repeat),
            "no error: the attempt's writes stay"
        );
    }

    /// The parts of one access join their completions: two fields with latencies complete at the later one.
    #[test]
    fn the_timed_fields_of_one_read_complete_at_the_later_one() {
        use crate::model::Reply;
        let response = cross(|t| {
            let two_edges = one_edge().then(one_edge());
            let low = answer_reply(Reply::<u32, BusError>::ok(1).after(two_edges), t);
            let high = answer_reply(Reply::<u32, BusError>::ok(2).after(one_edge()), t);
            low.and_then(|low| high.map(|high| high << 4 | low))
        });
        assert_eq!(completion(response), (Ok(0x21), Some(at(30))));
    }

    /// An untimed answer leaves the slot alone, and only the marker opens it: a left answer never turns an
    /// untimed error or value into another answer, and a marker without an answer stays an error.
    #[test]
    fn only_the_marker_opens_the_slot() {
        use crate::model::Reply;
        assert_eq!(
            cross(|t| answer_reply(Reply::<u32, BusError>::ok(5), t)),
            Ok(5)
        );
        assert_eq!(track::take_timed(), None, "nothing handed over");
        let marker = track::put_timed(Ok(1), Completion::Repeat(None));
        assert_eq!(
            completion(Err(BusError::Denied)),
            (Err(BusError::Denied), None)
        );
        assert_eq!(completion(Ok(3)), (Ok(3), None));
        assert!(track::take_timed().is_some(), "still there");
        assert_eq!(
            completion(Err(marker)),
            (Err(marker), None),
            "a marker taken before"
        );
    }

    /// A write of some lanes reads the old word and keeps its other lanes; a write of the whole word reads none: the
    /// tracking records no read of the register's cells.
    #[test]
    fn a_field_write_reads_an_old_value_only_for_some_lanes() {
        let mut regs = TestRegs::default();
        regs.reg_mut(0).set_bits(0x1234_5678);
        let merged = |lanes, data| {
            let (value, _, recorded) = track::frame(RowPlace::UNPLACED, &mut Vec::new(), || {
                lane_merged(lanes, data, || regs.word(0))
            });
            (value, recorded.unknown)
        };
        assert_eq!(merged(0x0000_FF00, 0xAB00), (0x1234_AB78, true));
        assert_eq!(
            merged(u32::MAX, 0xAB00),
            (0xAB00, false),
            "no old word read"
        );
    }

    #[test]
    fn a_checked_register_keeps_only_its_view_slot_apart_in_the_image() {
        let every = ALLOW_LOAD | ALLOW_STORE | ALLOW_VIEW | ALLOW_FORMULA | ALLOW_APART;
        assert_eq!(checked_allowance(every), ALLOW_APART);
        assert_eq!(checked_allowance(ALLOW_LOAD | ALLOW_STORE), 0);
    }

    /// A view's warnings carry the bits of the field whose read method raised them, those of a register method
    /// (untagged) all bits; a read reports those whose bits meet its byte lanes (register-dsl.md "Register methods").
    #[test]
    fn a_view_s_warnings_are_reported_for_the_lanes_they_lie_in() {
        let w = |name| crate::Warning::Model { model: "M", name };
        let view = |fx: &mut Effects<'_>, raised: &mut FieldBits<'_>| {
            fx.warn(w("low"));
            raised.field(fx, 0xF);
            raised.field(fx, 0x10);
            fx.warn(w("high"));
            fx.warn(w("high2"));
            raised.field(fx, 0xF00);
            fx.warn(w("register"));
            Some(Ok(0))
        };
        let read = |lanes| {
            let mut warnings = vec![w("before")];
            let fx = &mut Effects::new(&mut warnings);
            assert_eq!(
                ReadMemos::off().warning_view((0, lanes, fx), view),
                Some(Ok(0))
            );
            warnings
        };
        assert_eq!(read(0xFF), [w("before"), w("low"), w("register")], "lane 0");
        assert_eq!(
            read(0xFF00),
            [w("before"), w("high"), w("high2"), w("register")],
            "lane 1"
        );
        assert_eq!(
            read(u32::MAX),
            [w("before"), w("low"), w("high"), w("high2"), w("register")],
            "a word read reports all, in order"
        );
    }
}
