//! The machine's side of the chains: the parts of a chain are the machine's slots and its guest memory, and the
//! machine answers the chains' targets itself, with its host.
//!
//! ```text
//!  a chain's step on part p ─► MachineParts::run ─► the step's slot, typed by its middleware's model at build
//!                                                   (InstanceOf::step): a handler of that slot, booked
//!  a chain's target t       ─► MachineParts::answer ─► Targeted::Memory: the writers' catch-up, then guest memory
//!                                                   └► Targeted::Window: the writers' catch-up, the
//!                                                      register-policy layer (it refuses a lent slot), the
//!                                                      slot; a timed answer as a timed reply
//! ```
//!
//! The interconnect refuses an access to a window whose slot is out of the table (its own handler runs, `slot-lent`):
//! the window's register-policy layer refuses it.
//! Every target runs the Reconcile step first: a deferred writer that covers the accessed bytes catches up before the
//! target answers. A grant covers only a window whose part's description accepts deferred writes, a routed test
//! memory's, never a `#[model]` model's (`MachineHost::reconcile`), so for every other window the step is one test
//! of whether any writer covers bytes.
//!
//! A window's access rules run in the walk, in front of its fields (`MachineParts::rules`, `Instance::rules`): the
//! place keeps their verdict per attribute value and the cells they read, and a window access whose verdict hides
//! bits runs no rule again. The place of the CPU's word access to a
//! window teaches the word's image kind ([`learn_place_kind`]) where it read no attribute.

use std::any::Any;

use sim_engine::RegionKind;
use sim_periph::access::{BusError, Kind, MasterPort, Neutral, Request};
use sim_periph::describe::PartId;
use sim_periph::model::{Effects, ModelDef, Reply};
use sim_periph::regs::Access;
use sim_periph::{
    Attrs, EntryIndex, GreenFormula, GreenView, Instance, Learn, MasterId, PolicyLayer, Size,
    route_walk,
};
use sim_types::Instant;
use sim_types::image::FormulaRecord;
use sim_types::track::Read;

use super::{Chains, Fill, Leads, Resolve, Stage};
use crate::cache::{ImageEntries, Tried};
use crate::host::{MachineEnv, MachineHost, MachineHosts, slot_in, slot_in_mut};
use crate::machine::PartSlots;
use crate::system::{Shared, register_walk};
use crate::target::{Span, TargetId, Window};

/// A target of the machine's chains: a memory from its guest address (writable unless flash), or the register window
/// of a model's slot with its register-policy layer and whether its part's description accepts
/// deferred writes (`Description::DEFERRED_WRITES`: a routed test memory's; a deferred writer's grant may cover its
/// bytes).
#[derive(Clone, Copy)]
pub(crate) enum Targeted {
    Memory {
        base: u32,
        writable: bool,
    },
    Window {
        window: Window,
        policy: PolicyLayer,
        deferred: bool,
    },
}

impl Targeted {
    /// The target as a deferred writer's grants name it.
    pub(crate) const fn id(self) -> TargetId {
        match self {
            Self::Memory { base, .. } => TargetId::Memory(base),
            Self::Window { window, .. } => TargetId::Window(window.slot),
        }
    }
}

/// How a step runs on its slot: the slot's instance typed by the step's middleware model
/// (`dyn Instance::step::<M>`).
type StepRun = fn(
    &mut dyn Instance<MachineHosts>,
    &mut dyn FnMut(&mut dyn Any, &mut Effects<'_>),
    &mut MachineEnv<'_, '_>,
);

/// The part of a chain's step: the slot of a `#[model]` model and how a step runs on it.
#[derive(Clone, Copy)]
pub(crate) struct Stepped {
    slot: usize,
    run: StepRun,
}

/// The part of the slot `slot` of the `#[model]` model `M`, a step of whose middleware runs on it.
pub(crate) fn stepped<M: ModelDef>(slot: usize) -> Stepped {
    Stepped {
        slot,
        run: |instance, step, env| instance.step::<M>(step, env),
    }
}

/// What the machine's chains run on beside its host: the parts their steps are on and their targets, by index.
#[derive(Default)]
pub(crate) struct ChainParts {
    steps: Vec<Stepped>,
    targets: Vec<Targeted>,
    /// Where each master port leads, which a master reaches while a walk has the chains.
    pub(crate) leads: Leads,
}

impl ChainParts {
    /// The target numbered `target`.
    pub(crate) fn target(&self, target: usize) -> Targeted {
        self.targets[target]
    }

    /// The slot of the step part numbered `part`.
    pub(crate) fn step_slot(&self, part: usize) -> usize {
        self.steps[part].slot
    }
}

/// The machine's chains' targets and step parts by the part each is, and the slot of every `#[model]` part: what the
/// build resolves the interconnects' lists by.
pub(crate) struct Resolved {
    pub(crate) slots: PartSlots,
    pub(crate) steps: Vec<(PartId, Stepped)>,
    pub(crate) targets: Vec<(PartId, Targeted)>,
    /// The step parts whose model implements `Selector`.
    pub(crate) selectors: Vec<PartId>,
}

impl Resolved {
    /// The slot of part `part`.
    fn slot(&self, part: PartId) -> u32 {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model the build resolves each master port to the slot of \
                      its part's `#[model]` model (a master port is a `MasterPorts` model's)"
        )]
        let (_, slot) = (self.slots.iter().find(|(p, _)| *p == part)).expect("a part with a slot");
        *slot
    }

    /// The step parts and the targets, by the indices this resolution gave.
    pub(crate) fn into_parts(self, leads: Leads) -> ChainParts {
        ChainParts {
            steps: self.steps.into_iter().map(|(_, s)| s).collect(),
            targets: self.targets.into_iter().map(|(_, t)| t).collect(),
            leads,
        }
    }
}

impl Resolve for Resolved {
    fn part(&self, part: PartId) -> usize {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model the build resolves each middleware step's part to \
                      the slot of its middleware's model (a middleware is a `#[model]` model)"
        )]
        (self.steps.iter().position(|(p, _)| *p == part)).expect("a step on a model's part")
    }

    fn port(&self, part: PartId, index: usize) -> MasterPort {
        MasterPort::from_parts(self.slot(part), index)
    }

    fn target(&self, part: PartId) -> Option<usize> {
        self.targets.iter().position(|(p, _)| *p == part)
    }

    fn selects(&self, part: PartId) -> bool {
        self.selectors.contains(&part)
    }
}

/// The parts of the machine's chains for one access at `now`: its slots and guest memory through `host`, and the
/// step parts and targets of `parts`.
pub(crate) struct MachineParts<'a, 'h> {
    pub(crate) host: &'a mut MachineHost<'h>,
    pub(crate) parts: &'a ChainParts,
    pub(crate) now: Instant,
}

impl MachineParts<'_, '_> {
    /// `req` (rebased to its target) on the old access types, at `now`.
    fn old(&self, req: &Request<Neutral>) -> sim_periph::Request {
        let attrs = Attrs::from_neutral(*req.attrs(), req.master().into());
        let data = (req.kind() == Kind::Write).then_some(req.data());
        sim_periph::Request::new(req.addr(), req.size(), data, self.now, attrs)
    }
}

impl sim_periph::__private::Parts<Neutral> for MachineParts<'_, '_> {
    /// The step `run` as a handler of its part's slot at `now`; a slot out of the table (its own handler runs)
    /// answers [`BusError::Denied`] for this access.
    fn run<R>(
        &mut self,
        part: usize,
        run: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, BusError> {
        let Stepped { slot, run: step } = self.parts.steps[part];
        if slot_in(self.host.cx.core.as_deref(), &self.host.sh.slots, slot).is_none() {
            return Err(BusError::Denied);
        }
        let (mut run, mut out) = (Some(run), None);
        self.host.run((slot, self.now), &mut |instance, env| {
            step(
                instance,
                &mut |model, fx| out = run.take().map(|run| run(model, fx)),
                env,
            );
            true
        });
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model the step's slot holds its middleware's model, whose \
                      `InstanceOf::step` lends it to the step once"
        )]
        Ok(out.expect("the step ran on its model"))
    }

    /// The verdict of the access rules of a window target's model on the register `req` addresses
    /// ([`Instance::rules`]), which the walk keeps with its place; a verdict that hides bits reaches the window with
    /// the access, which runs no rule again (`sim_periph::__private::access_hiding`). `None` for a memory, for a model
    /// without rules, for an offset without a register, and while the window's slot is out of the table (its
    /// register-policy layer then refuses the access); a place without a verdict hides nothing, so the window's rules
    /// run at each access it serves. The window decides in this order: the model's access check, then
    /// the rules; so where the check refuses, the walk keeps no verdict, and the window answers by the check.
    fn rules(&mut self, target: usize, req: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        let Targeted::Window { window, policy, .. } = self.parts.targets[target] else {
            return None;
        };
        let at = policy.route(req.addr(), req.size())?;
        let core = self.host.cx.core.as_deref();
        let instance = slot_in(core, &self.host.sh.slots, window.slot)?;
        instance.rules(at, req)
    }

    fn answer(
        &mut self,
        target: usize,
        req: &Request<Neutral>,
        hidden: u32,
    ) -> Reply<u32, BusError> {
        answer(
            self.host,
            self.parts.targets[target],
            (&self.old(req), hidden),
        )
    }

    /// The reads of a step that answered timed replace the hold buffer's, as a window's attempt does.
    fn attempt_reads(&mut self, reads: &[Read]) {
        self.host.sh.state.scratch.hold(reads);
    }
}

/// The target of a memory of `kind` at `base`.
pub(crate) const fn memory(base: u32, kind: RegionKind) -> Targeted {
    Targeted::Memory {
        base,
        writable: matches!(kind, RegionKind::Ram),
    }
}

/// The target of the window of slot `slot` behind `policy`.
pub(crate) const fn window(slot: usize, policy: PolicyLayer, deferred: bool) -> Targeted {
    Targeted::Window {
        window: Window { slot },
        policy,
        deferred,
    }
}

/// The answer of `targeted` to `req` (on the old access types, rebased to the target) with the bits `hidden` hidden,
/// through `host`: the target's Reconcile step, then guest memory, or the window with its register-policy
/// layer (which refuses an access while the window's slot is out of the table, `slot-lent`), whose timed answer
/// becomes a timed reply.
pub(crate) fn answer(
    host: &mut MachineHost<'_>,
    targeted: Targeted,
    (old, hidden): (&sim_periph::Request, u32),
) -> Reply<u32, BusError> {
    match targeted {
        Targeted::Memory { base, writable } => {
            host.reconcile(TargetId::Memory(base), old);
            host.memory(base, old, writable).into()
        }
        Targeted::Window { window, policy, .. } => {
            host.reconcile(TargetId::Window(window.slot), old);
            let response = host.window_end(window, (policy, hidden), old);
            let (answer, timing) = sim_periph::__private::completion(response);
            sim_periph::__private::timed_reply(answer, timing)
        }
    }
}

/// Where [`learn_place_kind`] finds the place that served the CPU's access in the chains.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PlaceOf {
    /// The place the access kept or was served from ([`Chains::holding`]): the full path's.
    Held,
    /// The place a hit of the place index names ([`Chains::place_by_id`]).
    Id(sim_periph::__private::PlaceId),
}

/// The image kind the place that served the CPU's access `req` at `now` on the list of its core's master port `on`
/// teaches (mmio.md "Register image"), which `of` finds in `chains`
/// ([`PlaceOf`]): the place the access kept or was served from, or the one a hit of the place index names. An
/// aligned word access to a window's register gets a kind: a load the word's load kind,
/// or the view of the register's `&self` read method, or the formula of its counter, while their memo is green and
/// settled (`Instance::view_green`,
/// `Instance::formula_green`, which list the entry as a reader of the memo's cells); a store its store kind where the
/// model lets the image take the word's stores inline (`Instance::store_ok`). The place must serve every access of
/// the word alike at the word its target sees at the same guest address
/// ([`Place::forward_shift`](sim_periph::__private::Place::forward_shift)): it hides nothing and keeps the forward,
/// with no expiry, so its serve-time check never needs to run, and it read no attribute (`DV4-attr-place-no-kind`:
/// the engine's kind byte holds for every privilege and security state). The window's own steps
/// must pass too ([`window_walk`]). The cells the place's walk read and those the window's steps
/// read then list the word's entry, so a change of one clears the kind at once. A word whose entry has a kind learns
/// nothing again, and a failed try waits: 1, 3, 7, ... accesses of the word before the next
/// ([`ImageEntries::due`](crate::cache::ImageEntries::due)). A direct memo stops the tries: a read
/// method's memo turns direct where it read the access, the time, or a cell outside its row, and stays direct until its
/// table goes all red, a restore, which starts every try again
/// ([`ImageEntries::clear_all`](crate::cache::ImageEntries::clear_all)). A hit of the place index whose word's wait
/// is over tries here too, after its call, from its entry's place ([`Chains::place_by_id`]): a wait at its end counts
/// nothing more ([`crate::system::System::cpu_access`]).
/// The entry lists none of the cells the selectors on the port's paths read ([`Chains::unselected`]), and a place
/// teaches only while the engine's view is the one of the CPU's table key its place is in (after a selector's switch
/// inside a run, the engine's view follows at the run's end).
pub(crate) fn learn_place_kind(
    host: &mut MachineHost<'_>,
    (chains, of): (&Chains, PlaceOf),
    on: MasterPort,
    (req, now): (&Request<Neutral>, Instant),
) {
    let store = match req.kind() {
        Kind::Read => false,
        Kind::Write => true,
        Kind::Fetch => return,
    };
    if host.sh.state.book.cache.view() != chains.cpu_view() {
        return;
    }
    let addr = req.addr();
    let Some(lead) = host.topo.chains.leads.lead_of(on, addr) else {
        return;
    };
    let target = host.topo.chains.target(lead.target);
    let Targeted::Window {
        window,
        policy,
        deferred: false,
    } = target
    else {
        return;
    };
    let word = req.size() == Size::Word && addr.trailing_zeros() >= 2;
    let place = match of {
        PlaceOf::Held => chains.holding(on, req),
        PlaceOf::Id(id) => chains.place_by_id(id),
    };
    let Some(place) = place.filter(|_| word) else {
        return;
    };
    let Some(shift) = place.forward_shift() else {
        return;
    };
    let offset = addr.wrapping_add(shift).wrapping_sub(lead.base);
    let slot = crate::slot_id(window.slot).index();
    let images = &host.sh.state.book.cache.images;
    let id = image_of(images, req, (slot, offset));
    let Some(id) = id.filter(|&id| images.kinds(id) == 0) else {
        return;
    };
    if host.sh.state.book.cache.images.due(id) {
        let by = (MasterId::from(on), store);
        let place = (place.reads(), chains, (on, addr));
        let tried = teach_kind(host, (window, policy), by, (offset, id, now), place);
        host.sh.state.book.cache.images.tried(id, tried);
    }
}

/// The place that served the CPU's access `req` on the list of its core's master port `on` serves the later accesses
/// like it by one call of the window's model through the place index (mmio.md "The routed path"): where its target is
/// a model's window that accepts no deferred writes, it serves every access of its range with its attribute value
/// alike ([`Place::keyed_shift`](sim_periph::__private::Place::keyed_shift): no hidden bit, no expiry, no change of
/// size, no acting step, no latency; the entry compares the attribute bits of a place kept for an attribute value,
/// [`crate::route::Key::place_mask`]), and the window's own steps pass ([`steps_pass`] for the access's
/// width: in the table, and the register-policy layer reaches a register). No entry fills while a tap is armed: a
/// tap's arming empties the index ([`Chains::tap_armed`]), so the hit tests no Watch. Those steps read no cell: a
/// change of a cell the place read drops it, and its entries with it. A place's first access keeps it, its second
/// leaves a candidate, and its third arms the entry: a place that goes sooner costs no window walk. An entry armed
/// for the place stays as it is: only an access that doesn't look the index up meets one (the replay of the CPU's
/// stopped instruction, [`System::replay_access`](crate::system::System::replay_access)).
pub(crate) fn learn_shortcut(
    host: &mut MachineHost<'_>,
    chains: &mut Chains,
    on: MasterPort,
    req: &Request<Neutral>,
) {
    if host.sh.state.watch.armed() {
        return;
    }
    // A data access of a run: a load or a store, never a fetch (`MachineHost::cpu_run_issued`).
    let store = req.kind() == Kind::Write;
    let addr = req.addr();
    let Some(lead) = host.topo.chains.leads.lead_of(on, addr) else {
        return;
    };
    let Targeted::Window {
        window,
        policy,
        deferred: false,
    } = host.topo.chains.target(lead.target)
    else {
        return;
    };
    // The access's walk answered (its place is new, or it kept none): no entry.
    let Some(id) = chains.served() else {
        return;
    };
    // A place that served it is one by its id; one that isn't of a keyed shift gets no entry.
    let keyed_shift = |place: &sim_periph::__private::Place<Neutral>| {
        (place.keyed_shift()).map(|(shift, attrs)| (shift, attrs.copied()))
    };
    let Some((shift, attrs)) = chains.place_by_id(id).and_then(keyed_shift) else {
        return;
    };
    // A deferred writer's slot takes the full path while it covers bytes (`routed`): no entry until it covers none.
    if host.sh.state.grants.defers(window.slot) {
        return;
    }
    chains.settle();
    let (key, mask) = index_key(req, store, attrs.as_ref());
    match chains.indexed(key, id) {
        None => chains.keep_shortcut(key, mask, id, Fill::Candidate),
        Some(Stage::Candidate) => {
            let offset = addr.wrapping_add(shift).wrapping_sub(lead.base);
            let keyed = attrs.is_some();
            if let Some(target) = short_target(host, (window, policy), (on, req, offset), keyed) {
                chains.keep_shortcut(key, mask, id, Fill::Armed(target));
            }
        }
        Some(Stage::Armed) => {}
    }
}

/// The key of the CPU's access `req` (a store if `store`) in the place index and the bits its entry compares: a place
/// kept for an attribute value (`attrs`) serves only the accesses with its value, so its entry compares their bits.
fn index_key(
    req: &Request<Neutral>,
    store: bool,
    attrs: Option<&sim_periph::access::NeutralAttrs>,
) -> ((u64, u8), u64) {
    let (privileged, kind) = attrs.map_or((false, sim_periph::AccessKind::Data), |a| {
        (a.is_privileged(), a.kind)
    });
    let key = crate::route::Key::new(req.addr(), req.size(), store, privileged, kind);
    (
        key.place_key(),
        crate::route::Key::place_mask(attrs.is_some()),
    )
}

/// The resolved target of the CPU's access `req` on its master port `on` at `offset` of `window`, a place kept for
/// an attribute value if `keyed`: the window's register access, if the window's own steps pass ([`steps_pass`]), with
/// the word's image entry.
fn short_target(
    host: &MachineHost<'_>,
    (window, policy): (Window, PolicyLayer),
    (on, req, offset): (MasterPort, &Request<Neutral>, u32),
    keyed: bool,
) -> Option<super::ShortTarget> {
    let sh = &*host.sh;
    let core = host.cx.core.as_deref();
    let at = steps_pass(sh, core, (window, policy), (offset, req.size()))?;
    let slot = crate::slot_id(window.slot).index();
    // A word under a rule that reads the attributes has no image kind to try (mmio.md "Register image").
    let image = image_of(&sh.state.book.cache.images, req, (slot, offset)).filter(|_| !keyed);
    Some(super::ShortTarget {
        slot,
        access: sim_periph::RouteAccess { offset, at },
        on,
        image,
    })
}

/// The image entry of the word `req` accesses at `offset` of the window of `slot`, if an aligned
/// word access in a direction with an entry.
fn image_of(
    images: &ImageEntries,
    req: &Request<Neutral>,
    (slot, offset): (u32, u32),
) -> Option<u32> {
    let addr = req.addr();
    if req.size() != Size::Word || addr.trailing_zeros() < 2 {
        return None;
    }
    if req.kind() == Kind::Write {
        images.store(slot, addr, offset)
    } else {
        images.view(slot, addr, offset)
    }
}

/// [`window_walk`] without the Watch for an access of `size` at `offset` of the window: a hit of the
/// place index needs a Watch with no tap instead ([`crate::system::System::cpu_access`]).
fn steps_pass(
    sh: &Shared,
    core: Option<&dyn Instance<MachineHosts>>,
    (window, policy): (Window, PolicyLayer),
    (offset, size): (u32, Size),
) -> Option<Access> {
    let instance = slot_in(core, &sh.slots, window.slot);
    policy.route(offset, size).filter(|_| instance.is_some())
}

/// What a try of an image entry from a place gives ([`teach_kind`]).
enum Learned {
    /// Nothing now: a window step held it back, the model has a reader of the word, or the memo is red or not
    /// settled.
    Nothing,
    /// Nothing until a restore: the memo is direct.
    Direct,
    /// The word's store kind.
    Store,
    /// The word's load kind.
    Load,
    /// A view of the value until the expiry, if one.
    View(u32, Option<Instant>),
    /// A counter's formula.
    Formula(FormulaRecord),
}

/// Tries image entry `id`, of the word at `offset` of the window `window` behind `policy`, for a word access of
/// `master` (a store if `store`) at `now`, whose place in the chains `chains` of the master port `on` read
/// `place_reads` (less the cells of the port's selectors, [`Chains::unselected`]): where the window's own steps pass
/// ([`window_walk`]) and the model gives it ([`learned`]), the cells the place and the steps read list the entry,
/// then the entry gets its kind. Every one of them can list it: the chains keep only a place whose cells can
/// ([`crate::system::access_chains`]), and the steps read the Watch's machine cell;
/// a memo lists the entry itself on the cells it read, and a memo that read a cell no reader can be listed on is
/// direct, which gives nothing. What the try gave: a direct memo stops the tries.
fn teach_kind(
    host: &mut MachineHost<'_>,
    (window, policy): (Window, PolicyLayer),
    (master, store): (MasterId, bool),
    (offset, id, now): (u32, u32, Instant),
    (place_reads, chains, (on, addr)): (&[Read], &Chains, (MasterPort, u32)),
) -> Tried {
    let sh = &mut *host.sh;
    let mut walked = std::mem::take(&mut sh.state.scratch.walked);
    walked.clear();
    let core = host.cx.core.as_deref();
    let at = route_walk(&mut walked, || {
        window_walk(sh, core, (window, policy), (master, store), offset)
    });
    walked.extend_from_slice(place_reads);
    let mut reads = std::mem::take(&mut sh.state.scratch.reads);
    reads.clear();
    sh.state.rows.close(&walked, &mut reads);
    chains.unselected(on, addr, &mut reads);
    sh.state.scratch.walked = walked;
    let instance = slot_in_mut(&mut host.cx.core, &mut sh.slots, window.slot);
    let images = &sh.state.book.cache.images;
    let learned = at.zip(instance).map_or(Learned::Nothing, |(at, instance)| {
        learned(instance, images, store, (at.index(), id, now))
    });
    let tried = match learned {
        Learned::Nothing => Tried::Failed,
        Learned::Direct => Tried::Never,
        Learned::Store | Learned::Load | Learned::View(..) | Learned::Formula(_) => Tried::Made,
    };
    if tried == Tried::Made {
        register_walk(sh, &mut host.cx, &reads, EntryIndex::Image(id));
    }
    let mem = &mut *host.cx.mem;
    let cache = &mut sh.state.book.cache;
    match learned {
        Learned::Nothing | Learned::Direct => {}
        Learned::Store => cache.set_store_kind(id, mem),
        Learned::Load => cache.set_load_kind(id, mem),
        Learned::View(value, expiry) => cache.set_view(id, (value, expiry), mem),
        Learned::Formula(record) => cache.set_formula(id, &record, mem),
    }
    sh.state.scratch.reads = reads;
    tried
}

/// What the model in `instance` gives image entry `id` of `images`, of register `index`, at `now`: for a store, its
/// store kind where no one reads the word's cell; for a load, a formula of a counter register or a view of a
/// register with a `&self` read method while its memo is green and settled (the memo lists the entry), else the load
/// kind.
fn learned(
    instance: &mut dyn Instance<MachineHosts>,
    images: &ImageEntries,
    store: bool,
    (index, id, now): (usize, u32, Instant),
) -> Learned {
    let entry = EntryIndex::Image(id);
    if store {
        return if instance.store_ok(index, id) {
            Learned::Store
        } else {
            Learned::Nothing
        };
    }
    if images.formula(id) {
        return match instance.formula_green(index, entry, now) {
            GreenFormula::Formula(record) => Learned::Formula(record),
            GreenFormula::Direct => Learned::Direct,
            GreenFormula::NotYet => Learned::Nothing,
        };
    }
    if images.allows_view(id) {
        return match instance.view_green(index, entry, now) {
            GreenView::View { value, expiry } => Learned::View(value, expiry),
            GreenView::Direct => Learned::Direct,
            GreenView::NotYet => Learned::Nothing,
        };
    }
    Learned::Load
}

/// The steps of the window `window` behind its register-policy layer `policy` for a word access of `master` (a
/// store if `store`) at `offset` of the window, as a place's walk learns them: its slot is in the table, no tap wants
/// the access (the Watch), and the layer reaches a register there. The register access, if all pass.
fn window_walk(
    sh: &Shared,
    core: Option<&dyn Instance<MachineHosts>>,
    (window, policy): (Window, PolicyLayer),
    (master, store): (MasterId, bool),
    offset: u32,
) -> Option<Access> {
    let instance = slot_in(core, &sh.slots, window.slot);
    let span = Span {
        target: TargetId::Window(window.slot),
        offsets: u64::from(offset)..u64::from(offset) + 4,
    };
    let watched = sh
        .state
        .watch
        .answer(master, store, &span, &mut Learn::new());
    policy
        .route(offset, Size::Word)
        .filter(|_| instance.is_some() && !watched)
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
