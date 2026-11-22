//! Pin nets (machine-description.md "Describe", "Taps", ports.md "Concepts", instants.md;
//! docs/reference/interfaces/pin.md "Definition", "Decisions (human, implementation of the pin types)"): multi-party
//! state nets over a port kind with a resolution ([`Resolve`]; the machine knows no concrete kind).
//!
//! The builder collects the pin ports (an optional drive output and an optional level input), the host pins and
//! the explicit nets ([`PinSet`]), joins them into nets as connected components and checks them. At run time a
//! drive output in a net has a drive step among its routes: the commit phase copies the committed drive into the
//! net's party and marks the net dirty; a host pin's drive ([`Pins::set_at`]) does the same when the machine's
//! host agenda entry fires at its time. After the commit phase's deliveries every dirty net resolves over all its
//! drives at once, hands a change of its level or drives to its taps ([`PinObserver`]) and delivers its level to
//! every level input only when it changed ([`settle`]), so two drivers changing in one commit phase give one
//! resolution and no glitch. Every net starts dirty: a pull applies in the start instant.
//!
//! Every pin element of a `#[model]` part is a pin port, whether or not a handle of it was taken, with one node per
//! port. A port alone in its net is a lone pin (pin.md "Connect pins"): no net state, its drive's commit makes it
//! dirty, and [`settle`] resolves its drive alone after the last resolution its input half keeps, as a one-party net
//! does. A lone pin has its port's path as its name, so [`Pins::level`] and [`Pins::add_tap`] reach it as they reach a
//! net; its settle hands a change to its taps only while it has one.
//!
//! A lone pin whose input half is polled and that has no tap is lazy (pin.md "Connect pins"): its drive isn't consumed,
//! so a change of it costs nothing, and the pin is resolved only where its level is read: before a register read of
//! its part ([`resolve_lazy`]), at a tap's addition ([`tapping`]), at the start, and at its model's reset. A
//! floating lazy pin reads the level of its last resolution ([`LonePin`]). A sampled or tapped lone pin is eager, as
//! above.

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

use serde::{Deserialize, Serialize};
use sim_periph::describe::{DriveStep, Laziness, Lent, LevelStep};
use sim_periph::model::PinDrive;
use sim_periph::state::{self, StateError};
use sim_periph::{Arrival, Env, Instant, Resolve, Resolved};

use crate::error::{BuildError, PinError};
use crate::host::MachineHost;
use crate::input_log::HostCall;
use crate::machine::Machine;
use crate::wire::End;

// ------------------------------------------------------------------------------------------------ observation

/// One change of a pin net of kind `K`, or of a lone pin's own drive, as its taps see it.
#[derive(Debug)]
pub struct PinChange<'a, K: Resolve> {
    /// The instant of the change.
    pub at: Instant,
    /// The resolved level.
    pub level: &'a K::Level,
    /// Whether the level changed (else only a drive did).
    pub edge: bool,
    /// Every contribution: the pulls first, then the host pins, then the drive outputs in slot and port order (a
    /// lone pin's: its own drive).
    pub drives: &'a [K],
}

/// A pin tap (machine-description.md "Taps"; pin.md "Decisions (human, implementation of the pin types)"): called at
/// each change of its net.
///
/// A change is one of the net's level or drives, or of its lone pin's own drive; the tap is called in the commit
/// phase of the change, and it changes nothing of the machine.
pub trait PinObserver<K: Resolve>: Any + Send {
    /// The net changed.
    fn change(&mut self, change: &PinChange<'_, K>);
}

/// The standard pin tap for tests: records the edges of its net or lone pin (the time and the level of each level
/// change).
pub struct PinRecorder<K: Resolve> {
    edges: Vec<(Instant, K::Level)>,
}

impl<K: Resolve> PinRecorder<K> {
    /// A recorder without edges.
    #[must_use]
    pub const fn new() -> Self {
        Self { edges: Vec::new() }
    }

    /// The edges so far, in time order.
    #[must_use]
    pub fn edges(&self) -> &[(Instant, K::Level)] {
        &self.edges
    }
}

impl<K: Resolve> Default for PinRecorder<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Resolve> fmt::Debug for PinRecorder<K> {
    /// Its edges.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinRecorder")
            .field("edges", &self.edges)
            .finish()
    }
}

impl<K: Resolve> PinObserver<K> for PinRecorder<K> {
    fn change(&mut self, change: &PinChange<'_, K>) {
        if change.edge {
            self.edges.push((change.at, change.level.clone()));
        }
    }
}

/// A pin tap of the machine ([`Machine::add_pin_tap`](crate::Machine::add_pin_tap)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinTapId(u64);

/// A host input (pin.md "Decisions (human, implementation of the pin types)": logged with its simulated time for exact
/// replay): host pin `pin` drives `drive` from `time` on ([`Machine::pin_set_at`](crate::Machine::pin_set_at)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostInput<K> {
    /// When the drive takes effect.
    pub time: Instant,
    /// The host pin.
    pub pin: String,
    /// What it drives.
    pub drive: K,
}

impl<K: Resolve> crate::input_log::sealed::Sealed for HostInput<K> {}

impl<K: Resolve> HostCall for HostInput<K> {
    fn replay(&self, machine: &mut Machine) -> Result<(), PinError> {
        machine.pin_set_at(&self.pin, self.time, self.drive.clone())
    }

    fn boxed_clone(&self) -> Box<dyn HostCall> {
        Box::new(self.clone())
    }
}

// ------------------------------------------------------------------------------------------------ run time

/// The agenda order of the host inputs: after every other source due at the same time (their effects meet in
/// the commit phase of the instant anyway), independent of when they were set.
const HOST_ORDER: u64 = u64::MAX;

/// The pin nets of a machine, the ones the current commit phase made dirty (in the order it did), their names, host
/// pins and taps, the host input log, and the lone pins (`#[model]` pins in no net, pin.md "Connect pins") with the
/// ones a drive change made dirty.
#[derive(Default)]
pub(crate) struct Pins {
    nets: Vec<Box<dyn Resolving>>,
    dirty: Vec<usize>,
    /// Every name of a net (an explicit net, a host pin, the path of a drive output or level input in it) and of a
    /// lone pin (the path of its level input), and what it names.
    names: Vec<(String, Entry)>,
    /// The host pins: name, net and the party in the net's drives.
    hosts: Vec<(String, usize, usize)>,
    /// The id of the next tap.
    next_tap: u64,
    /// The lone pins, each with whether it's among `lone_dirty`.
    lone: Vec<(bool, Box<dyn Lone>)>,
    lone_dirty: Vec<usize>,
    /// By slot: the part's lazy lone pins (indices into `lone`), which a register read of it resolves (pin.md
    /// "Connect pins"), so the read visits only its own.
    lazy: Vec<Vec<usize>>,
}

impl Pins {
    /// The machine's nets and lone pins, all dirty (resolved in the start instant), with the nets' names and host
    /// pins.
    fn new(built: Assembled, names: Vec<(String, Entry)>) -> Self {
        let mut pins = Self {
            dirty: (0..built.nets.len()).collect(),
            nets: built.nets,
            names,
            hosts: built.hosts,
            lone_dirty: (0..built.lone.len()).collect(),
            lone: (built.lone.into_iter()).map(|lone| (true, lone)).collect(),
            ..Self::default()
        };
        pins.find_lazy();
        pins
    }

    /// The lazy lone pins of every slot, found again.
    fn find_lazy(&mut self) {
        let lazy: Vec<(usize, usize)> = (self.lone.iter().enumerate())
            .filter_map(|(l, (_, lone))| Some((lone.lazy_slot()?, l)))
            .collect();
        let slots = lazy.iter().map(|&(s, _)| s + 1).max().unwrap_or(0);
        self.lazy = vec![Vec::new(); slots];
        for (s, l) in lazy {
            self.lazy[s].push(l);
        }
    }

    /// The lazy lone pins of the part in slot `s`, as indices of the lone pins.
    #[inline]
    pub(crate) fn lazy_of(&self, s: usize) -> &[usize] {
        of_slot(&self.lazy, s)
    }

    /// Whether the part in slot `s` has a lazy lone pin, which a register read of it resolves first
    /// ([`resolve_lazy`]).
    #[inline]
    pub(crate) fn has_lazy(&self, s: usize) -> bool {
        !self.lazy_of(s).is_empty()
    }

    /// The resolutions of the lazy lone pins of the part in slot `s` at `now` by the flat port of their drive, their
    /// drives walked after their last resolutions in the part `from` without resolving them ([`Pins::level`]'s
    /// walk): what a tool's peek of the part reads them as (`Instance::peek`).
    pub(crate) fn walked(
        &self,
        (s, from): (usize, &dyn Any),
        now: Instant,
    ) -> Vec<(usize, Resolved)> {
        (self.lazy_of(s).iter())
            .map(|&l| self.lone[l].1.walked(from, now))
            .collect()
    }

    /// Party `party` of net `net` drives `drive`; the net is dirty.
    fn drive(&mut self, net: usize, party: usize, drive: &dyn Any) {
        if self.nets[net].drive(party, drive) {
            self.dirty.push(net);
        }
    }

    /// The drive of lone pin `lone` changed; the pin is dirty.
    fn mark(&mut self, lone: usize) {
        let (dirty, _) = &mut self.lone[lone];
        if !std::mem::replace(dirty, true) {
            self.lone_dirty.push(lone);
        }
    }

    /// Whether a net or a lone pin is dirty: the commit phase settles them ([`settle`]).
    pub(crate) fn is_dirty(&self) -> bool {
        !self.dirty.is_empty() || !self.lone_dirty.is_empty()
    }

    /// Whether the machine has host pins (then the agenda has a source for them).
    pub(crate) fn has_hosts(&self) -> bool {
        !self.hosts.is_empty()
    }

    /// The agenda key of the earliest pending host input.
    pub(crate) fn host_key(&self) -> Option<(Instant, u64)> {
        let next = self
            .hosts
            .iter()
            .filter_map(|&(_, net, _)| self.nets[net].next_host());
        next.min().map(|at| (at, HOST_ORDER))
    }

    /// The host inputs due by `now` drive their pins; their nets are dirty.
    pub(crate) fn fire_hosts(&mut self, now: Instant) {
        for &(_, net, _) in &self.hosts {
            if self.nets[net].fire_host(now) {
                self.dirty.push(net);
            }
        }
    }

    /// The net or lone pin named `name`.
    fn find(&self, name: &str) -> Result<Entry, PinError> {
        let entry = self
            .names
            .iter()
            .find(|(n, _)| n == name)
            .map(|&(_, entry)| entry);
        entry.ok_or_else(|| PinError::Unknown(name.to_owned()))
    }

    /// Lone pin `lone` as a lone pin of kind `K` (`name`: its name, for the error).
    fn lone<K: Resolve>(&self, lone: usize, name: &str) -> Result<&LonePin<K>, PinError> {
        let (_, lone) = &self.lone[lone];
        let lone: &dyn Any = &**lone;
        lone.downcast_ref()
            .ok_or_else(|| PinError::Kind(name.to_owned()))
    }

    /// The taps of the net or lone pin named `name`, of kind `K`.
    fn taps<K: Resolve>(&mut self, name: &str) -> Result<&mut Taps<K>, PinError> {
        match self.find(name)? {
            Entry::Net(net) => Ok(&mut self.typed::<K>(net, name)?.taps),
            Entry::Lone(lone) => {
                let (_, lone) = &mut self.lone[lone];
                let lone: &mut dyn Any = &mut **lone;
                let lone = lone.downcast_mut::<LonePin<K>>();
                lone.map(|lone| &mut lone.taps)
                    .ok_or_else(|| PinError::Kind(name.to_owned()))
            }
        }
    }

    /// Whether a tap of kind `K` can come to the net or lone pin named `name` ([`Pins::add_tap`]'s errors).
    pub(crate) fn check_tap<K: Resolve>(&mut self, name: &str) -> Result<(), PinError> {
        self.taps::<K>(name).map(|_| ())
    }

    /// Net `net` as a net of kind `K` (`name`: its name, for the error).
    fn typed<K: Resolve>(&mut self, net: usize, name: &str) -> Result<&mut Net<K>, PinError> {
        let net: &mut dyn Any = &mut *self.nets[net];
        net.downcast_mut()
            .ok_or_else(|| PinError::Kind(name.to_owned()))
    }

    /// Host pin `pin` drives `drive` from `at` on (later than `now`); `seq`: the position of the call in the
    /// input log. The new agenda key of the host inputs.
    pub(crate) fn set_at<K: Resolve>(
        &mut self,
        pin: &str,
        (at, now): (Instant, Instant),
        (seq, drive): (u64, K),
    ) -> Result<Option<(Instant, u64)>, PinError> {
        let host = self.host(pin)?;
        if at <= now {
            return Err(PinError::Past { at, now });
        }
        self.schedule(pin, host, (at, seq, drive))
    }

    /// Host pin `pin` drives `drive` from `now` on (the machine takes it at its next step); `seq` as for
    /// [`Pins::set_at`]. The new agenda key of the host inputs.
    pub(crate) fn set_now<K: Resolve>(
        &mut self,
        pin: &str,
        now: Instant,
        (seq, drive): (u64, K),
    ) -> Result<Option<(Instant, u64)>, PinError> {
        let host = self.host(pin)?;
        self.schedule(pin, host, (now, seq, drive))
    }

    /// The net and party of host pin `pin`.
    fn host(&self, pin: &str) -> Result<(usize, usize), PinError> {
        let host = self.hosts.iter().find(|(n, _, _)| n == pin);
        host.map(|&(_, net, party)| (net, party))
            .ok_or_else(|| PinError::NotHost(pin.to_owned()))
    }

    /// The host pin `pin` at (net, party) drives `drive` from `at` on; the new agenda key of the host inputs.
    fn schedule<K: Resolve>(
        &mut self,
        pin: &str,
        (net, party): (usize, usize),
        (at, seq, drive): (Instant, u64, K),
    ) -> Result<Option<(Instant, u64)>, PinError> {
        self.typed::<K>(net, pin)?.push_host(HostSet {
            at,
            seq,
            party,
            drive,
        });
        Ok(self.host_key())
    }

    /// The number of nets (a part of the description's fingerprint).
    pub(crate) fn len(&self) -> usize {
        self.nets.len()
    }

    /// Whether a snapshot of `nets` net states and `resolutions` lone pin resolutions has one of each for these pins
    /// ([`Pins::save`], [`Pins::resolutions`]), so that [`Pins::restore`] gives every net and every lone pin its own.
    pub(crate) const fn fits(&self, nets: usize, resolutions: usize) -> bool {
        nets == self.nets.len() && resolutions == self.lone.len()
    }

    /// The state of every net in the snapshot format ([`NetState`]), at a snapshot point.
    pub(crate) fn save(&self) -> Vec<Vec<u8>> {
        self.nets.iter().map(|net| net.save()).collect()
    }

    /// The net states `parts` hold ([`Pins::save`] of the same nets, one per net: [`Pins::fits`]), for
    /// [`Pins::restore`]; decoding changes nothing.
    ///
    /// # Errors
    /// [`StateError`] if a part does not read back as its net's state.
    pub(crate) fn decode(&self, parts: &[Vec<u8>]) -> Result<Vec<Box<dyn Any + Send>>, StateError> {
        self.nets
            .iter()
            .zip(parts)
            .map(|(net, bytes)| net.decode(bytes))
            .collect()
    }

    /// The instant of each lone pin's last resolution, in the snapshot format's order: where a lazy pin's next walk
    /// starts (pin.md "Connect pins").
    pub(crate) fn resolutions(&self) -> Vec<Instant> {
        self.lone.iter().map(|(_, lone)| lone.since()).collect()
    }

    /// Restore in place: every net takes its decoded state ([`Pins::decode`]: drives, level and pending host
    /// inputs); none is dirty, and no lone pin (its level is its model's cells, which the restore set). Each lone pin
    /// takes the instant of its last resolution from `resolutions` ([`Pins::resolutions`], one per lone pin:
    /// [`Pins::fits`]): a lazy pin stays unresolved, its drive's memo is red, and its next resolution walks the drive
    /// from there, as in the run the snapshot came from. Taps, names and the host input log are the host's and stay.
    pub(crate) fn restore(
        &mut self,
        (states, resolutions): (Vec<Box<dyn Any + Send>>, &[Instant]),
    ) {
        for (net, state) in self.nets.iter_mut().zip(states) {
            net.restore(state);
        }
        self.dirty.clear();
        self.lone_dirty.clear();
        for ((dirty, lone), &since) in self.lone.iter_mut().zip(resolutions) {
            *dirty = false;
            lone.restored(since);
        }
    }

    /// The level of the net named `name`, or the resolution of the lone pin named `name` at `now`, read in its part's
    /// slot (`slot(s)`: slot `s` of the machine): a lazy pin's drive evaluated after its last resolution, which
    /// stays as it is (a host's read changes nothing).
    pub(crate) fn level<'s, K: Resolve>(
        &self,
        name: &str,
        (slot, now): (impl FnOnce(usize) -> &'s dyn Any, Instant),
    ) -> Result<K::Level, PinError> {
        match self.find(name)? {
            Entry::Net(net) => {
                let net: &dyn Any = &*self.nets[net];
                let net = net.downcast_ref::<Net<K>>();
                Ok(net
                    .ok_or_else(|| PinError::Kind(name.to_owned()))?
                    .state
                    .level
                    .clone())
            }
            Entry::Lone(lone) => (self.lone::<K>(lone, name))
                .map(|lone| (lone.read)(lone, slot(lone.level.slot), now)),
        }
    }

    /// Adds `tap` to the net or lone pin named `name`.
    pub(crate) fn add_tap<K: Resolve>(
        &mut self,
        name: &str,
        tap: Box<dyn PinObserver<K>>,
    ) -> Result<PinTapId, PinError> {
        let id = self.next_tap;
        self.next_tap += 1;
        self.taps::<K>(name).map(|taps| {
            taps.0.push((id, tap));
            PinTapId(id)
        })
    }

    /// Removes tap `id`; whether there was one.
    pub(crate) fn remove_tap(&mut self, id: PinTapId) -> bool {
        self.nets.iter_mut().any(|net| net.remove_tap(id.0))
            || self.lone.iter_mut().any(|(_, lone)| lone.remove_tap(id.0))
    }

    /// Tap `id`, if it is an `O`.
    pub(crate) fn tap<O: Any>(&self, id: PinTapId) -> Option<&O> {
        let nets = self.nets.iter().map(|net| net.tap(id.0));
        let lone = self.lone.iter().map(|(_, lone)| lone.tap(id.0));
        nets.chain(lone).find_map(|tap| tap?.downcast_ref())
    }
}

/// What a name of the pins names: a net, or a lone pin.
#[derive(Clone, Copy)]
enum Entry {
    Net(usize),
    Lone(usize),
}

/// The taps of a net or a lone pin of kind `K`, with their ids.
struct Taps<K: Resolve>(Vec<(u64, Box<dyn PinObserver<K>>)>);

impl<K: Resolve> Taps<K> {
    /// Hands `change` to every tap.
    fn hand(&mut self, change: &PinChange<'_, K>) {
        for (_, tap) in &mut self.0 {
            tap.change(change);
        }
    }

    /// Removes tap `id`; whether it had it.
    fn remove(&mut self, id: u64) -> bool {
        let before = self.0.len();
        self.0.retain(|&(tap, _)| tap != id);
        self.0.len() != before
    }

    /// Tap `id`.
    fn get(&self, id: u64) -> Option<&dyn Any> {
        let (_, tap) = self.0.iter().find(|&&(tap, _)| tap == id)?;
        Some(&**tap as &dyn Any)
    }
}

/// Resolves every dirty net and hands the changed levels to the level inputs (after a commit phase stored its
/// committed values, at `now`): they store them as `arrival` says (a watched one keeps the level for its sampling).
/// Then each dirty lone pin resolves its own drive alone and stores a changed resolution in its input half, as a
/// one-party net does. How many level inputs were handed a level (the deliveries; any is commit progress).
pub(crate) fn settle(host: &mut MachineHost<'_>, now: Instant, arrival: Arrival) -> u64 {
    // A delivery runs handlers of the level inputs only; drives reach the nets in the commit phase alone.
    let mut pins = std::mem::take(&mut host.sh.pins);
    let mut delivered = 0;
    for &n in &pins.dirty {
        delivered += pins.nets[n].settle(host, now, arrival);
    }
    pins.dirty.clear();
    for &l in &pins.lone_dirty {
        let (dirty, lone) = &mut pins.lone[l];
        *dirty = false;
        delivered += lone.settle(host, now, arrival);
    }
    pins.lone_dirty.clear();
    host.sh.pins = pins;
    delivered
}

/// Tells each lone pin's part whether the pin is lazy (pin.md "Connect pins"), at the start (`now`) before the parts
/// start: a lazy pin's drive is not consumed.
pub(crate) fn mark_lazy(host: &mut MachineHost<'_>, now: Instant) {
    let pins = std::mem::take(&mut host.sh.pins);
    for (_, lone) in &pins.lone {
        lone.mark(host, now);
    }
    host.sh.pins = pins;
}

/// Before a register read of the part in slot `s` at `now`: each of its lazy lone pins whose drive is stale is
/// resolved and stores a changed resolution in its input half, as a commit's delivery does (pin.md "Connect pins").
pub(crate) fn resolve_lazy(host: &mut MachineHost<'_>, s: usize, now: Instant) {
    let mut pins = std::mem::take(&mut host.sh.pins);
    for &l in of_slot(&pins.lazy, s) {
        pins.lone[l].1.settle(host, now, Arrival::Change);
    }
    host.sh.pins = pins;
}

/// The list of slot `s` in `by_slot`; none past its end. Inlined: every register read asks it ([`Pins::has_lazy`]).
#[inline]
fn of_slot(by_slot: &[Vec<usize>], s: usize) -> &[usize] {
    by_slot.get(s).map_or(&[], Vec::as_slice)
}

/// Before a tap comes to the pin named `name` at `now`: a lazy lone pin of that name is resolved and consumes its
/// drive from then on, so its tap sees each change after it.
pub(crate) fn tapping(host: &mut MachineHost<'_>, name: &str, now: Instant) {
    if let Ok(Entry::Lone(index)) = host.sh.pins.find(name) {
        relax(host, now, (index..index + 1, Laziness::Eager));
    }
}

/// After a tap went at `now`: each lone pin with no tap left whose input half is polled is lazy again.
pub(crate) fn untapped(host: &mut MachineHost<'_>, now: Instant) {
    let all = 0..host.sh.pins.lone.len();
    relax(host, now, (all, Laziness::Lazy));
}

/// The lone pins `lones` are lazy from `now` on if `wanted` is lazy and they can be ([`Lone::relax`]); the agenda
/// takes the timer queue of each part whose pin changed.
fn relax(host: &mut MachineHost<'_>, now: Instant, (lones, wanted): (Range<usize>, Laziness)) {
    let mut pins = std::mem::take(&mut host.sh.pins);
    for (_, lone) in &mut pins.lone[lones] {
        if lone.relax(host, now, wanted) {
            let s = lone.slot();
            let key = host.slot(s).next_timer();
            host.sh.state.book.agenda.set(s, key);
        }
    }
    pins.find_lazy();
    host.sh.pins = pins;
}

/// The state of a pin net: the contribution of every party (the pulls first, then the host pins, then the drivers
/// in party order), the last result and the pending host inputs (by time, then call order). Snapshot state; no
/// model's, so a model reset (of the chip, too) leaves it alone.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound = "")]
pub(crate) struct NetState<K: Resolve> {
    drives: Vec<K>,
    level: K::Level,
    pending: Vec<HostSet<K>>,
}

/// A pending host input: party `party` drives `drive` from `at` on (`seq`: the call order).
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound = "")]
struct HostSet<K: Resolve> {
    at: Instant,
    seq: u64,
    party: usize,
    drive: K,
}

/// A pin net at run time, over its port kind.
trait Resolving: Any + Send {
    /// Driver `party` drives `drive` (a value of the net's kind); whether the net became dirty by it.
    fn drive(&mut self, party: usize, drive: &dyn Any) -> bool;
    /// Resolves the net, hands a change to its taps and a changed level to its level inputs at `now`, which store it
    /// as `arrival` says; how many it handed it to (deliveries).
    fn settle(&mut self, host: &mut MachineHost<'_>, now: Instant, arrival: Arrival) -> u64;
    /// The time of its earliest pending host input.
    fn next_host(&self) -> Option<Instant>;
    /// Its host inputs due by `now` take effect; whether the net became dirty by them.
    fn fire_host(&mut self, now: Instant) -> bool;
    /// Removes tap `id`; whether it had it.
    fn remove_tap(&mut self, id: u64) -> bool;
    /// Its tap `id`.
    fn tap(&self, id: u64) -> Option<&dyn Any>;
    /// Its state in the snapshot format.
    fn save(&self) -> Vec<u8>;
    /// The state `bytes` hold, for [`Resolving::restore`].
    ///
    /// # Errors
    /// [`StateError`] if they do not read back as a state of the net's kind.
    fn decode(&self, bytes: &[u8]) -> Result<Box<dyn Any + Send>, StateError>;
    /// Takes the state [`Resolving::decode`] gave; not dirty.
    fn restore(&mut self, state: Box<dyn Any + Send>);
    /// The ends of its level inputs (the cycle check's edges of a drive).
    fn readers(&self, out: &mut dyn FnMut(End));
    /// Its level inputs learn their cells before the start's joins.
    fn note_readers(&self, host: &mut MachineHost<'_>, now: Instant);
}

/// A pin net of kind `K`.
struct Net<K: Resolve> {
    state: NetState<K>,
    /// The index of the first driver in the drives (after the pulls and the host pins).
    first: usize,
    readers: Vec<Box<dyn LevelIn<K::Level>>>,
    dirty: bool,
    /// A drive changed since the last resolution.
    moved: bool,
    taps: Taps<K>,
}

impl<K: Resolve> Net<K> {
    /// Contribution `i` is `drive`; whether the net became dirty by it.
    fn set(&mut self, i: usize, drive: K) -> bool {
        self.moved |= self.state.drives[i] != drive;
        self.state.drives[i] = drive;
        !std::mem::replace(&mut self.dirty, true)
    }

    /// Queues `set` behind the pending inputs of its time and before the later ones.
    fn push_host(&mut self, set: HostSet<K>) {
        let at = self.state.pending.partition_point(|p| p.at <= set.at);
        self.state.pending.insert(at, set);
    }
}

impl<K: Resolve> Resolving for Net<K> {
    fn drive(&mut self, party: usize, drive: &dyn Any) -> bool {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: pin-net-kind (a net's drive steps are built for its kind, \
                      `build_net`)"
        )]
        let drive = drive
            .downcast_ref::<K>()
            .expect("a drive of the net's kind");
        self.set(self.first + party, drive.clone())
    }

    fn settle(&mut self, host: &mut MachineHost<'_>, now: Instant, arrival: Arrival) -> u64 {
        self.dirty = false;
        let level = K::resolve(&self.state.drives, &self.state.level);
        let edge = level != self.state.level;
        self.state.level = level;
        if std::mem::take(&mut self.moved) || edge {
            let change = PinChange {
                at: now,
                level: &self.state.level,
                edge,
                drives: &self.state.drives,
            };
            self.taps.hand(&change);
        }
        if !edge {
            return 0;
        }
        for reader in &self.readers {
            reader.store(&self.state.level, (arrival, host), now);
        }
        self.readers.len() as u64
    }

    fn next_host(&self) -> Option<Instant> {
        self.state.pending.first().map(|set| set.at)
    }

    fn fire_host(&mut self, now: Instant) -> bool {
        let due = self.state.pending.partition_point(|set| set.at <= now);
        let due: Vec<HostSet<K>> = self.state.pending.drain(..due).collect();
        let mut dirty = false;
        for set in due {
            dirty |= self.set(set.party, set.drive);
        }
        dirty
    }

    fn remove_tap(&mut self, id: u64) -> bool {
        self.taps.remove(id)
    }

    fn tap(&self, id: u64) -> Option<&dyn Any> {
        self.taps.get(id)
    }

    fn save(&self) -> Vec<u8> {
        state::encode(&self.state)
    }

    fn decode(&self, bytes: &[u8]) -> Result<Box<dyn Any + Send>, StateError> {
        let state = state::decode::<NetState<K>>(bytes);
        state.map(|state| Box::new(state) as Box<dyn Any + Send>)
    }

    fn restore(&mut self, state: Box<dyn Any + Send>) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: snapshot-part-own (the machine restores the state this net decoded)"
        )]
        let state = state
            .downcast::<NetState<K>>()
            .expect("a state of the net's kind");
        self.state = *state;
        self.dirty = false;
        self.moved = false;
    }

    fn readers(&self, out: &mut dyn FnMut(End)) {
        for reader in &self.readers {
            out(reader.end());
        }
    }

    fn note_readers(&self, host: &mut MachineHost<'_>, now: Instant) {
        for reader in &self.readers {
            reader.note(host, now);
        }
    }
}

/// Party `party` of net `net`, where the drive of a `#[model]` pin party goes ([`DriveOf`]).
struct Party {
    net: usize,
    party: usize,
}

/// A level input of a pin net, handed the net's level ([`settle`]).
trait LevelIn<L>: Send {
    /// The input stores `level` at `now` as `arrival` says (no handler runs).
    fn store(&self, level: &L, arrival: (Arrival, &mut MachineHost<'_>), now: Instant);
    /// The input's slot and flat input port.
    fn end(&self) -> End;
    /// The input learns its cell before the start's joins.
    fn note(&self, host: &mut MachineHost<'_>, now: Instant);
}

/// The drive of a `#[model]` pin party: after its part's commit (and at the start), the drive its part committed
/// goes to its party of the wire, which takes it whatever the arrival and resolves at the end of the commit phase
/// ([`settle`]).
pub(crate) trait ModelDrive: Send {
    /// Hands the part's committed drive to the wire.
    fn hand(&self, host: &mut MachineHost<'_>);
    /// The level inputs the drive reaches through its wire or lone pin (the cycle check's edges).
    fn readers(&self, pins: &Pins, out: &mut dyn FnMut(End));
    /// The wire or lone pin the drive goes to.
    fn target(&self) -> PinItem;
    /// Hands the drive the part's last evaluation gave to its wire or lone pin (the start's join).
    fn join_hand(&self, host: &mut MachineHost<'_>);
}

/// A pin wire or a lone pin, by index: an item the start joins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PinItem {
    Net(usize),
    Lone(usize),
}

/// The drive step `step` of the `#[model]` part in slot `slot`, to party `.to` of its wire.
struct DriveOf<K> {
    slot: usize,
    step: Box<dyn DriveStep<K>>,
    to: Party,
}

impl<K: PinDrive> ModelDrive for DriveOf<K> {
    fn hand(&self, host: &mut MachineHost<'_>) {
        let from = host.slot(self.slot) as &dyn Any;
        let drive = self.step.drive(from).clone();
        host.sh.pins.drive(self.to.net, self.to.party, &drive);
    }

    fn readers(&self, pins: &Pins, out: &mut dyn FnMut(End)) {
        pins.nets[self.to.net].readers(out);
    }

    fn target(&self) -> PinItem {
        PinItem::Net(self.to.net)
    }

    fn join_hand(&self, host: &mut MachineHost<'_>) {
        let from = host.slot(self.slot) as &dyn Any;
        let drive = self.step.current(from).clone();
        host.sh.pins.drive(self.to.net, self.to.party, &drive);
    }
}

/// A level input of a `#[model]` part on a pin's wire (a party's input half or an observer), handed the wire's
/// resolution through the step its handle built: an observer takes its level, a party's input half also the
/// resolution.
struct ModelLevelOf {
    slot: usize,
    step: Box<dyn LevelStep>,
}

impl LevelIn<sim_periph::Resolved> for ModelLevelOf {
    fn end(&self) -> End {
        (self.slot, self.step.port())
    }

    fn note(&self, host: &mut MachineHost<'_>, now: Instant) {
        let slot = host.slot(self.slot) as &mut dyn Any;
        self.step.note(slot, now);
    }

    fn store(
        &self,
        resolved: &sim_periph::Resolved,
        (arrival, host): (Arrival, &mut MachineHost<'_>),
        now: Instant,
    ) {
        let (to, resolved) = ((self.slot, now), *resolved);
        match arrival {
            Arrival::Change => {
                let _changed: bool = host.store(to, |slot, flips| {
                    self.step
                        .store(slot as &mut dyn Any, (resolved, now), flips)
                });
            }
            Arrival::Join => host.handle(to, |slot, env| {
                let env = &mut Env {
                    now: env.now,
                    host: &mut Lent(&mut *env.host),
                };
                self.step.join(slot as &mut dyn Any, resolved, env);
            }),
        }
    }
}

/// A lone pin (pin.md "Connect pins"): a `#[model]` pin party alone in its net, which resolves its own drive as a
/// one-party net does, after the last resolution its input half keeps (no net state: its level is its model's cells).
trait Lone: Any + Send {
    /// Resolves the drive the part committed (a change of it: only a committed change or the start makes the pin
    /// dirty), after the input half's last resolution; hands the change to the taps, if it has any, and a changed
    /// resolution to the input half at `now`, which stores it as `arrival` says; how many it handed it to (0 or 1).
    fn settle(&mut self, host: &mut MachineHost<'_>, now: Instant, arrival: Arrival) -> u64;
    /// As [`Lone::settle`] with a join, of the drive the part's last evaluation gave (the start).
    fn join_settle(&mut self, host: &mut MachineHost<'_>, now: Instant) -> u64;
    /// The slot of the pin's part.
    fn slot(&self) -> usize;
    /// Its input half's end.
    fn reader(&self) -> End;
    /// Its input half learns its cell before the start's joins.
    fn note(&self, host: &mut MachineHost<'_>, now: Instant);
    /// The slot of the pin's part while the pin is lazy (pin.md "Connect pins").
    fn lazy_slot(&self) -> Option<usize>;
    /// The flat port of its drive and its resolution at `now` as a host reads it in its part `from`
    /// ([`LonePin::peek`]).
    fn walked(&self, from: &dyn Any, now: Instant) -> (usize, Resolved);
    /// Tells the pin's part at `now` whether the pin is lazy: its drive isn't consumed while it is.
    fn mark(&self, host: &mut MachineHost<'_>, now: Instant);
    /// The pin is lazy from `now` on if `wanted` is lazy and its input half is polled and it has no tap, else it
    /// consumes its drive (resolved first if it was lazy, so the consumption starts from its level at `now`); whether
    /// that changed.
    fn relax(&mut self, host: &mut MachineHost<'_>, now: Instant, wanted: Laziness) -> bool;
    /// The instant of its last resolution, where a lazy pin's next walk starts (snapshot state).
    fn since(&self) -> Instant;
    /// After a restore: its last resolution was at `since`, which the snapshot kept ([`Lone::since`]).
    fn restored(&mut self, since: Instant);
    /// Removes tap `id`; whether it had it.
    fn remove_tap(&mut self, id: u64) -> bool;
    /// Its tap `id`.
    fn tap(&self, id: u64) -> Option<&dyn Any>;
}

/// The lone pin of drive `K` with the drive step `drive` and the input half `level`, both of the part in
/// `level.slot`, and its taps; `read` is its level as a host reads it ([`LonePin::peek`]), as the level of `K`.
///
/// A lazy pin (pin.md "Connect pins": its input half is polled and it has no tap) doesn't consume its drive: a change
/// of the drive costs nothing, and the pin is resolved only where its level is read (a register read of its part,
/// a tap's addition, the start; the model's reset resolves it itself). Its drive is stale while the drive's memo is
/// red; a resolution walks the drive from the last resolution to its instant (its value there and at each change of
/// its timeline between) and resolves each in turn, as a one-party net does at each change. So a floating lazy pin
/// (driven, then released with no pull) reads the last clean level among the drives the walk sees, and a pin whose
/// drive the model changed more than once since its last resolution sees only the last of them: the level of its
/// last resolution where that drive is released. A driven or pulled pin reads as a one-party net does. A host's
/// read of its level ([`Pins::level`]) walks the drive the same way without resolving the pin.
struct LonePin<K: Resolve> {
    drive: Box<dyn DriveStep<K>>,
    level: ModelLevelOf,
    taps: Taps<K>,
    read: fn(&Self, &dyn Any, Instant) -> K::Level,
    laziness: Laziness,
    /// The instant of the pin's last resolution, where a lazy pin's next walk starts: snapshot state
    /// ([`Pins::resolutions`]), so a restored lazy pin walks what the run without the restore walks.
    since: Instant,
    /// The drives of the walk (capacity kept).
    walked: Vec<K>,
}

/// Which drive of a lone pin's part a resolution reads: [`DriveStep::drive`] or [`DriveStep::current`].
type ReadDrive<K> = for<'a> fn(&dyn DriveStep<K>, &'a dyn Any) -> &'a K;

impl<K: PinDrive> LonePin<K> {
    /// The drives to resolve at `now` into `self.walked`: the one `read` reads in the part (its committed drive, or
    /// the drive its last evaluation gave), or, for a lazy pin with a stale drive, its walk; `false` where the last
    /// resolution holds.
    fn current(&mut self, host: &mut MachineHost<'_>, now: Instant, read: ReadDrive<K>) -> bool {
        let slot = host.slot(self.level.slot) as &mut dyn Any;
        let since = self.since;
        self.since = now;
        self.walked.clear();
        match self.laziness {
            Laziness::Eager => {
                self.walked.push(read(&*self.drive, slot).clone());
                true
            }
            Laziness::Lazy => (self.drive).walk_stale(slot, (since, now), &mut self.walked),
        }
    }

    /// The resolution of the pin as a host reads it at `now` in its part `from`: a lazy pin's drive walked apart
    /// from its memo, after the last resolution; nothing changes.
    fn peek(&self, from: &dyn Any, now: Instant) -> Resolved {
        let last = self.level.step.resolved(from);
        if self.laziness == Laziness::Eager {
            return last;
        }
        let mut walked = Vec::new();
        self.drive.peek(from, (self.since, now), &mut walked);
        walked.iter().fold(last, |last, drive| {
            K::resolve(std::slice::from_ref(drive), &last)
        })
    }
}

impl<K: PinDrive> Lone for LonePin<K> {
    fn settle(&mut self, host: &mut MachineHost<'_>, now: Instant, arrival: Arrival) -> u64 {
        if !self.current(host, now, |step, slot| step.drive(slot)) {
            return 0;
        }
        self.resolve_walked(host, now, arrival)
    }

    fn join_settle(&mut self, host: &mut MachineHost<'_>, now: Instant) -> u64 {
        if !self.current(host, now, |step, slot| step.current(slot)) {
            return 0;
        }
        self.resolve_walked(host, now, Arrival::Join)
    }

    fn note(&self, host: &mut MachineHost<'_>, now: Instant) {
        self.level.note(host, now);
    }

    fn slot(&self) -> usize {
        self.level.slot
    }

    fn reader(&self) -> End {
        self.level.end()
    }

    fn lazy_slot(&self) -> Option<usize> {
        (self.laziness == Laziness::Lazy).then_some(self.level.slot)
    }

    fn walked(&self, from: &dyn Any, now: Instant) -> (usize, Resolved) {
        (self.drive.port(), self.peek(from, now))
    }

    fn mark(&self, host: &mut MachineHost<'_>, now: Instant) {
        let slot = host.slot(self.level.slot) as &mut dyn Any;
        (self.level.step).set_lazy(slot, self.drive.port(), self.laziness, now);
    }

    fn relax(&mut self, host: &mut MachineHost<'_>, now: Instant, wanted: Laziness) -> bool {
        let can = self.level.step.polled() && self.taps.0.is_empty();
        let laziness = if can { wanted } else { Laziness::Eager };
        if laziness == self.laziness {
            return false;
        }
        if self.laziness == Laziness::Lazy {
            self.settle(host, now, Arrival::Change);
        }
        (self.laziness, self.since) = (laziness, now);
        self.mark(host, now);
        true
    }

    fn since(&self) -> Instant {
        self.since
    }

    fn restored(&mut self, since: Instant) {
        self.since = since;
    }

    fn remove_tap(&mut self, id: u64) -> bool {
        self.taps.remove(id)
    }

    fn tap(&self, id: u64) -> Option<&dyn Any> {
        self.taps.get(id)
    }
}

impl<K: PinDrive> LonePin<K> {
    /// The resolution of the drives `walked` after the input half's last one, handed as `arrival` says.
    fn resolve_walked(
        &mut self,
        host: &mut MachineHost<'_>,
        now: Instant,
        arrival: Arrival,
    ) -> u64 {
        let last = self
            .level
            .step
            .resolved(host.slot(self.level.slot) as &dyn Any);
        let level = (self.walked.iter()).fold(last, |last, drive| {
            K::resolve(std::slice::from_ref(drive), &last)
        });
        let drives = self
            .walked
            .last()
            .map(std::slice::from_ref)
            .unwrap_or_default();
        let edge = level != last;
        if !self.taps.0.is_empty() {
            self.taps.hand(&PinChange {
                at: now,
                level: &level,
                edge,
                drives,
            });
        }
        if !edge {
            return 0;
        }
        self.level.store(&level, (arrival, host), now);
        1
    }
}

/// The drive of lone pin `.0`: a committed drive change makes the pin dirty, and the commit phase's [`settle`]
/// reads the drive.
struct LoneDrive(usize);

impl ModelDrive for LoneDrive {
    fn hand(&self, host: &mut MachineHost<'_>) {
        host.sh.pins.mark(self.0);
    }

    fn readers(&self, pins: &Pins, out: &mut dyn FnMut(End)) {
        out(pins.lone[self.0].1.reader());
    }

    fn target(&self) -> PinItem {
        PinItem::Lone(self.0)
    }

    /// As [`ModelDrive::hand`]: the pin is dirty, and its join ([`join_item`]) reads the drive the part's last
    /// evaluation gave.
    fn join_hand(&self, host: &mut MachineHost<'_>) {
        self.hand(host);
    }
}

// ------------------------------------------------------------------------------------------------ start

impl Pins {
    /// The number of pin wires and of lone pins.
    pub(crate) fn counts(&self) -> (usize, usize) {
        (self.nets.len(), self.lone.len())
    }

    /// The ends of the level inputs of `item`.
    pub(crate) fn item_readers(&self, item: PinItem, out: &mut dyn FnMut(End)) {
        match item {
            PinItem::Net(n) => self.nets[n].readers(out),
            PinItem::Lone(l) => out(self.lone[l].1.reader()),
        }
    }
}

/// Every `#[model]` level input of a pin wire or lone pin learns its cell before the start's joins.
pub(crate) fn note_readers(host: &mut MachineHost<'_>, now: Instant) {
    let pins = std::mem::take(&mut host.sh.pins);
    for net in &pins.nets {
        net.note_readers(host, now);
    }
    for (_, lone) in &pins.lone {
        lone.note(host, now);
    }
    host.sh.pins = pins;
}

/// Pin wire or lone pin `item` resolves the drives its parties' last evaluations gave (handed before by
/// [`ModelDrive::join_hand`]) and its level inputs join the resolution at `now`; how many it handed it to.
pub(crate) fn join_item(host: &mut MachineHost<'_>, item: PinItem, now: Instant) -> u64 {
    let mut pins = std::mem::take(&mut host.sh.pins);
    let delivered = match item {
        PinItem::Net(n) => {
            pins.dirty.retain(|&d| d != n);
            pins.nets[n].settle(host, now, Arrival::Join)
        }
        PinItem::Lone(l) => {
            pins.lone[l].0 = false;
            pins.lone_dirty.retain(|&d| d != l);
            pins.lone[l].1.join_settle(host, now)
        }
    };
    host.sh.pins = pins;
    delivered
}

// ------------------------------------------------------------------------------------------------ build

/// What a pin's wire hands the routes of a driver's output: the `#[model]` part's drive.
pub(crate) type Route = Box<dyn ModelDrive>;

/// The ends of a `#[model]` pin port on a wire of drive `K`: a party's drive step (`None` for an observer) and its
/// level input's step.
pub(crate) type ModelPinEnds<K> = (Option<Box<dyn DriveStep<K>>>, Box<dyn LevelStep>);

/// Builds the drive step of the driver: (net, party).
type MakeStep = Box<dyn FnOnce(usize, usize) -> Route>;

/// A level input of a pin net and where it is.
type Reader<L> = (End, Box<dyn LevelIn<L>>);

/// What a member of a net of kind `K` brings: a `#[model]` observer's level input, a `#[model]` pin party, a host
/// pin (its name), or an explicit net's pulls.
enum Member<K: Resolve> {
    Observer(Reader<K::Level>),
    Party(Box<dyn PartyEnds<K>>),
    Host(String),
    Net(Vec<K>),
}

/// The ends of a `#[model]` pin party on a wire of drive `K`, as the build makes them: a party of a net, or, alone in
/// its net, a lone pin.
trait PartyEnds<K: Resolve> {
    /// A party of a net: its drive output's end with the maker of its drive step, and its level input.
    fn party(self: Box<Self>) -> ((End, MakeStep), Reader<K::Level>);
    /// Alone in its net: lone pin `lone`, with its drive output's end and the route of its drive.
    fn lone(self: Box<Self>, lone: usize) -> (Box<dyn Lone>, (End, Route));
}

/// A pin party of the `#[model]` part in slot `slot`: its drive step and its level input's step.
struct ModelParty<K> {
    slot: usize,
    drive: Box<dyn DriveStep<K>>,
    level: Box<dyn LevelStep>,
}

impl<K: PinDrive> PartyEnds<K> for ModelParty<K> {
    fn party(self: Box<Self>) -> ((End, MakeStep), Reader<K::Level>) {
        let Self { slot, drive, level } = *self;
        let (end, level_end) = ((slot, drive.port()), (slot, level.port()));
        let make: MakeStep = Box::new(move |net, party| {
            Box::new(DriveOf {
                slot,
                step: drive,
                to: Party { net, party },
            }) as Route
        });
        let reader: Box<dyn LevelIn<K::Level>> = Box::new(ModelLevelOf { slot, step: level });
        ((end, make), (level_end, reader))
    }

    fn lone(self: Box<Self>, lone: usize) -> (Box<dyn Lone>, (End, Route)) {
        let Self { slot, drive, level } = *self;
        let end = (slot, drive.port());
        let laziness = if level.polled() {
            Laziness::Lazy
        } else {
            Laziness::Eager
        };
        let pin = LonePin {
            drive,
            level: ModelLevelOf { slot, step: level },
            taps: Taps(Vec::new()),
            read: |pin, from, now| pin.peek(from, now),
            laziness,
            since: Instant::ZERO,
            walked: Vec::new(),
        };
        (Box::new(pin), (end, Box::new(LoneDrive(lone))))
    }
}

/// The nets, their host pins (name, net, party), and the lone pins the build made.
#[derive(Default)]
struct Assembled {
    nets: Vec<Box<dyn Resolving>>,
    hosts: Vec<(String, usize, usize)>,
    lone: Vec<Box<dyn Lone>>,
}

/// Builds the net of the members (all of kind `K`) into the assembly, its drive steps handed to the route by drive
/// output; the net or the lone pin it is.
type BuildNet = fn(Vec<Box<dyn Any>>, &mut Assembled, &mut dyn FnMut(End, Route)) -> Entry;

/// A `#[model]` pin port, a host pin or an explicit net, as the builder collects it.
struct Node {
    /// A pin port's path within its slot (its level input's).
    path: Option<(usize, String)>,
    /// An explicit net's name.
    name: Option<String>,
    /// Its [`Member`].
    member: Box<dyn Any>,
    build: BuildNet,
}

/// The pin ports, host pins and explicit nets of a description and how they are joined (union-find: each node's
/// parent; a root is the lowest index of its net).
#[derive(Default)]
pub(crate) struct PinSet {
    nodes: Vec<Node>,
    parent: Vec<usize>,
    /// The node of each `#[model]` pin port, by its level input (slot, flat port): one node per port, however many
    /// joins reach it.
    model_ports: BTreeMap<End, usize>,
}

impl PinSet {
    fn push(&mut self, node: Node) -> usize {
        self.parent.push(self.nodes.len());
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// A pin port of a `#[model]` part in slot `slot` on a wire of drive `K`: a party's drive step and level
    /// input, or an observer's level input alone; its node, named by the level input's path in its part
    /// (`<part>.<field>[n]`). A port that has a node keeps it (the ends given again are dropped).
    pub(crate) fn model_port<K: PinDrive>(
        &mut self,
        slot: usize,
        (drive, level): ModelPinEnds<K>,
    ) -> usize {
        let level_end = (slot, level.port());
        if let Some(&node) = self.model_ports.get(&level_end) {
            return node;
        }
        let path = Some((slot, level.path()));
        let member = match drive {
            Some(drive) => Member::<K>::Party(Box::new(ModelParty { slot, drive, level })),
            None => Member::Observer((level_end, Box::new(ModelLevelOf { slot, step: level }))),
        };
        let node = self.push(Node {
            path,
            name: None,
            member: Box::new(member),
            build: build_net::<K>,
        });
        self.model_ports.insert(level_end, node);
        node
    }

    /// A host pin `name` of kind `K`; its node.
    pub(crate) fn host<K: Resolve>(&mut self, name: &str) -> usize {
        self.push(Node {
            path: None,
            name: None,
            member: Box::new(Member::<K>::Host(name.to_owned())),
            build: build_net::<K>,
        })
    }

    /// An explicit net `name` with its pulls; its node.
    pub(crate) fn net<K: Resolve>(&mut self, name: &str, pulls: Vec<K>) -> usize {
        self.push(Node {
            path: None,
            name: Some(name.to_owned()),
            member: Box::new(Member::<K>::Net(pulls)),
            build: build_net::<K>,
        })
    }

    fn root(&self, mut node: usize) -> usize {
        while self.parent[node] != node {
            node = self.parent[node];
        }
        node
    }

    /// Nodes `a` and `b` are in the same net.
    pub(crate) fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.parent[a.max(b)] = a.min(b);
    }

    /// The first problem of the nets: two explicit nets joined.
    pub(crate) fn check(&self) -> Result<(), BuildError> {
        let nets: Vec<(usize, &str)> = (self.nodes.iter().enumerate())
            .filter_map(|(i, n)| n.name.as_deref().map(|name| (self.root(i), name)))
            .collect();
        for (i, &(root, a)) in nets.iter().enumerate() {
            if let Some(&(_, b)) = nets[i + 1..].iter().find(|(r, _)| *r == root) {
                return Err(BuildError::PinTwoNets(a.to_owned(), b.to_owned()));
            }
        }
        Ok(())
    }

    /// The nets (by their lowest node) and the lone pins (a net of one `#[model]` pin party and nothing else), their
    /// drive steps handed to `route` by drive output; `names`: the slot names, for the port paths of the nets and of
    /// the lone pins.
    pub(crate) fn build(self, names: &[String], route: &mut dyn FnMut(End, Route)) -> Pins {
        let roots: Vec<usize> = (0..self.nodes.len()).map(|i| self.root(i)).collect();
        let mut groups: Vec<(BuildNet, Vec<Box<dyn Any>>)> = Vec::new();
        let mut group_of = vec![usize::MAX; self.nodes.len()];
        let mut paths = Vec::new();
        for (i, node) in self.nodes.into_iter().enumerate() {
            if roots[i] == i {
                group_of[i] = groups.len();
                groups.push((node.build, Vec::new()));
            }
            let group = group_of[roots[i]];
            groups[group].1.push(node.member);
            paths.extend(node.name.map(|name| (name, group)));
            paths.extend((node.path).map(|(s, port)| (format!("{}.{port}", names[s]), group)));
        }
        let mut built = Assembled::default();
        let entry_of: Vec<Entry> = (groups.into_iter())
            .map(|(build, members)| build(members, &mut built, route))
            .collect();
        let mut paths: Vec<(String, Entry)> = (paths.into_iter())
            .map(|(name, group)| (name, entry_of[group]))
            .collect();
        let hosts = built.hosts.iter();
        paths.extend(hosts.map(|(name, net, _)| (name.clone(), Entry::Net(*net))));
        Pins::new(built, paths)
    }
}

/// Builds the members (all of kind `K`) into `at`: one `#[model]` pin party alone is a lone pin, its drive's route
/// handed to `route`, else a net ([`build_net_of`]); the net or the lone pin.
fn build_net<K: Resolve>(
    members: Vec<Box<dyn Any>>,
    at: &mut Assembled,
    route: &mut dyn FnMut(End, Route),
) -> Entry {
    let members: Vec<Member<K>> = members.into_iter().map(member).collect();
    match <[Member<K>; 1]>::try_from(members) {
        Ok([Member::Party(party)]) => {
            let index = at.lone.len();
            let (lone, (end, drive)) = party.lone(index);
            at.lone.push(lone);
            route(end, drive);
            Entry::Lone(index)
        }
        members => {
            let members = members.map_or_else(std::convert::identity, Vec::from);
            Entry::Net(build_net_of(members, at, route))
        }
    }
}

/// `member` as a member of a net of kind `K`.
fn member<K: Resolve>(member: Box<dyn Any>) -> Member<K> {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: pin-net-kind (only pins, host pins and nets of one kind are joined: \
                  `HostPin::join`, the `Peer` impls of `PinNet` and `HostPin`)"
    )]
    *member
        .downcast::<Member<K>>()
        .expect("a member of the net's kind")
}

/// Builds the next net of `at` of kind `K` from its members: the host pins in description order, the drivers by
/// drive output and the level inputs by input (deterministic, independent of the order of the wiring), each driver's
/// step handed to `route`; its index.
fn build_net_of<K: Resolve>(
    members: Vec<Member<K>>,
    at: &mut Assembled,
    route: &mut dyn FnMut(End, Route),
) -> usize {
    let net = at.nets.len();
    let mut contributions = Vec::new();
    let (mut hosts, mut drivers, mut readers) = (Vec::new(), Vec::new(), Vec::new());
    for member in members {
        match member {
            Member::Net(pulls) => contributions.extend(pulls),
            Member::Host(name) => hosts.push(name),
            Member::Observer(level) => readers.push(level),
            Member::Party(party) => {
                let (drive, level) = party.party();
                drivers.push(drive);
                readers.push(level);
            }
        }
    }
    drivers.sort_by_key(|&(end, _)| end);
    readers.sort_by_key(|&(end, _)| end);
    let pulls = contributions.len();
    let first = pulls + hosts.len();
    contributions.resize_with(first + drivers.len(), K::default);
    for (party, (end, step)) in drivers.into_iter().enumerate() {
        route(end, step(net, party));
    }
    let built = Net {
        state: NetState {
            drives: contributions,
            level: K::Level::default(),
            pending: Vec::new(),
        },
        first,
        readers: readers.into_iter().map(|(_, reader)| reader).collect(),
        dirty: true,
        moved: false,
        taps: Taps(Vec::new()),
    };
    at.nets.push(Box::new(built));
    let hosts = (hosts.into_iter().enumerate()).map(|(i, name)| (name, net, pulls + i));
    at.hosts.extend(hosts);
    net
}

#[cfg(test)]
#[path = "pins_tests.rs"]
mod tests;
