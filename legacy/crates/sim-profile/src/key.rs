//! The recorder's key and values (profiling.md "Concepts") and their aggregate.

use crate::clock::Calibration;
use crate::counts::Counter;
use crate::memory::MemoryUse;
use crate::profile::{Frame, Label, LabelValue, Profile, Stack};

/// Root of a pseudo-stack (profiling.md "Roots"): what the host time is charged to.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Root {
    /// A guest PC, kept raw (a block start or a slow-path PC); folded to functions only when shown.
    Pc(u32),
    /// Time-driven work (`guest:(time)`): an instant and its timers, not the stopped core's PC.
    Time,
    /// A halted core or a wait for host input.
    Idle,
}

/// The framework component below the root (profiling.md "The pprof file").
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Component {
    /// Translated code (incl. dispatch and chaining).
    Jit,
    /// The interpreter.
    Interp,
    /// The MMIO and slow memory path.
    Mmio,
    /// A helper call out of guest code.
    Helper,
    /// Translation and installation of blocks.
    Translate,
    /// Exception entry and return.
    Nvic,
    /// The timer agenda and its callbacks.
    Timers,
    /// Reconcile rounds of an instant.
    Reconcile,
    /// A model's register handler on the MMIO path, below the `mmio` frame of its register.
    Model,
    /// Memory accesses counted, not timed (profiling.md "Code hooks"): the key's `extra` is the access's kind and
    /// class ([`StackKey::access_extra`]), its root the PC of the block that made the fast accesses or of the
    /// instruction that made the slow one.
    Access,
    /// A model's handler other than a register's: a timer entry (profiling.md "Models, timers, and reconcile"). The
    /// key's `slot` is the model, its `extra` 0; below the frame of what ran it (`timers`).
    Handler,
    /// Counted events of the settle loop of an instant, not timed ([`Settled`] is the key's `extra`).
    Settle,
    /// A run counter of the recorder, counted, not timed: the key's `extra` is the [`crate::Counter`]'s index, its root
    /// [`Root::Time`]; its pseudo-stack is `framework ◄ engine ◄ <name>`, without the root.
    Counter,
    /// A figure of the host memory at a collect, a gauge (profiling.md "Memory figures"): the key's `extra` is the
    /// [`crate::MemoryUse`], its `slot` the model of a model's state, its root [`Root::Time`]; its pseudo-stack is
    /// `memory ◄ <category>` (`memory ◄ model state ◄ model:<name>`), without the root, with `bytes`.
    Memory,
}

impl Component {
    /// Every component, at the index of its discriminant (what [`StackKey::pack`] stores).
    const ALL: [Component; 14] = [
        Component::Jit,
        Component::Interp,
        Component::Mmio,
        Component::Helper,
        Component::Translate,
        Component::Nvic,
        Component::Timers,
        Component::Reconcile,
        Component::Model,
        Component::Access,
        Component::Handler,
        Component::Settle,
        Component::Counter,
        Component::Memory,
    ];

    /// The frame name in the pprof pseudo-stack.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Component::Jit => "jit",
            Component::Interp => "interp",
            Component::Mmio => "mmio",
            Component::Helper => "helper",
            Component::Translate => "translate",
            Component::Nvic => "nvic",
            Component::Timers => "timers",
            Component::Reconcile => "reconcile",
            Component::Model => "model",
            Component::Access => "access",
            Component::Handler => "handler",
            Component::Settle => "settle",
            Component::Counter => "counter",
            Component::Memory => "memory",
        }
    }
}

/// What a `timers` key stands for (its `extra`): firing the earliest source due, or planning the next step of the run
/// loop.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimerWork {
    /// `System::fire_next`, one call per agenda entry fired (the `timers` counter).
    Fire,
    /// `System::plan`, one call per slice.
    Plan,
}

impl TimerWork {
    /// The `extra` of a `timers` key.
    #[must_use]
    pub const fn extra(self) -> u16 {
        self as u16
    }
}

/// What a `settle` key counts (its `extra`): instants settled, rounds of their loops, and commits of a state output
/// (profiling.md "Models, timers, and reconcile").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Settled {
    /// An instant that had work to settle.
    Instant,
    /// A round of the settle loop that made progress.
    Round,
    /// A commit of output `port` of the key's model: an output that keeps changing shows here.
    Commit {
        /// The output's port index.
        port: u16,
    },
}

impl Settled {
    /// The `extra` of a `settle` key.
    #[must_use]
    pub const fn extra(self) -> u16 {
        match self {
            Settled::Instant => 0,
            Settled::Round => 1,
            Settled::Commit { port } => port.saturating_add(2),
        }
    }

    /// The count an `extra` stands for.
    fn of(extra: u16) -> Settled {
        match extra {
            0 => Settled::Instant,
            1 => Settled::Round,
            n => Settled::Commit { port: n - 2 },
        }
    }
}

/// How the machine served a counted access (an `access` key's `extra`, with the kind, [`StackKey::access_extra`]).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum AccessClass {
    /// On the fast path of translated code or of the interpreter: a host memory access with no call.
    Fast,
    /// Served by the engine's slow path itself: the access crosses a page into a page that needs the slow path or into
    /// another region (profiling.md "MMIO and slow-path reasons").
    Crossing,
    /// Served by the engine's slow path itself: a store to a page holding translated code.
    Code,
    /// A model's register window (also a window of a deferred writer).
    Mmio,
    /// Nothing is placed at the address.
    Unmapped,
    /// A store to host memory the answer does not write (flash).
    Readonly,
    /// A tap of the Watch wants the access.
    Tap,
    /// Another master's deferred writer covers the bytes (the access makes it catch up first).
    Grant,
    /// Any other element of the memory stack keeps the page slow.
    Stack,
}

impl AccessClass {
    /// The classes, at the index of their discriminant (what a key's `extra` stores above the kind bit).
    const ALL: [AccessClass; 9] = [
        AccessClass::Fast,
        AccessClass::Crossing,
        AccessClass::Code,
        AccessClass::Mmio,
        AccessClass::Unmapped,
        AccessClass::Readonly,
        AccessClass::Tap,
        AccessClass::Grant,
        AccessClass::Stack,
    ];

    /// The name in the pseudo-stack and in the `reason` label.
    fn name(self) -> &'static str {
        match self {
            AccessClass::Fast => "fast",
            AccessClass::Crossing => "crossing",
            AccessClass::Code => "code",
            AccessClass::Mmio => "mmio",
            AccessClass::Unmapped => "unmapped",
            AccessClass::Readonly => "readonly",
            AccessClass::Tap => "tap",
            AccessClass::Grant => "grant",
            AccessClass::Stack => "stack",
        }
    }
}

/// What an `nvic` frame stands for (its `extra`, profiling.md "Roots").
///
/// A core event that changed no exception, or the
/// entry of the exception in the key's `exception`, the return from it, or a tail-chain (the return of one
/// exception and the entry of the next in one event, the time going to the entry).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Transition {
    /// A core event that entered or left no exception.
    Event,
    /// Exception entry.
    Entry,
    /// Exception return.
    Return,
    /// Return and entry in one event.
    Tailchain,
}

impl Transition {
    /// The transitions, at the index of their discriminant (what a key's `extra` stores).
    const ALL: [Transition; 4] = [
        Transition::Event,
        Transition::Entry,
        Transition::Return,
        Transition::Tailchain,
    ];

    /// The `extra` of an `nvic` key.
    #[must_use]
    pub fn extra(self) -> u16 {
        self as u16
    }

    /// The frame name in the pprof pseudo-stack, `None` for [`Transition::Event`].
    fn name(self) -> Option<&'static str> {
        match self {
            Transition::Event => None,
            Transition::Entry => Some("entry"),
            Transition::Return => Some("return"),
            Transition::Tailchain => Some("tailchain"),
        }
    }
}

/// One pseudo-stack of the recorder (profiling.md "Concepts"), compact so that adding to the aggregate is cheap. A
/// field the component does not use is 0.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct StackKey {
    /// What the time is charged to.
    pub root: Root,
    /// The exception active at the probe (0 = thread mode), the `exception` label.
    pub exception: u16,
    /// The framework component.
    pub component: Component,
    /// The model's slot (index into the machine's slot names).
    pub slot: u16,
    /// Which timer of the model a `handler` key's callback ran: its trigger's index plus one (0: none, the
    /// framework's).
    pub handler: u16,
    /// Register index, IRQ number, slow-path reason, access kind or helper id, by component.
    pub extra: u16,
}

/// The values of one key: `[host_ticks, calls, est_ticks, bytes, alloc_calls, alloc_bytes]` (profiling.md "Concepts").
/// Ticks become nanoseconds when the profile is written.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Values {
    /// Host clock ticks, measured and estimated.
    pub host_ticks: u64,
    /// Number of calls (closed frames) or counted events.
    pub calls: u64,
    /// The estimated part of `host_ticks`.
    pub est_ticks: u64,
    /// Bytes (memory figures).
    pub bytes: u64,
    /// Heap allocation calls made while the key was the innermost frame.
    pub alloc_calls: u64,
    /// Heap bytes those calls requested.
    pub alloc_bytes: u64,
}

impl Values {
    /// Adds `other` field by field (saturating).
    pub fn add(&mut self, other: Values) {
        self.host_ticks = self.host_ticks.saturating_add(other.host_ticks);
        self.calls = self.calls.saturating_add(other.calls);
        self.est_ticks = self.est_ticks.saturating_add(other.est_ticks);
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.alloc_calls = self.alloc_calls.saturating_add(other.alloc_calls);
        self.alloc_bytes = self.alloc_bytes.saturating_add(other.alloc_bytes);
    }
}

/// A [`StackKey`] in one integer, so that the aggregate compares and hashes one `u128` instead of the key's fields. The
/// most significant field first, one byte for each of the small enums and the root's tag: the fields take 14 of the
/// 16 bytes (bytes 2 and 15 are 0), the packing is injective, and the integers order like the keys.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) struct PackedKey(u128);

/// Byte offsets of the fields in a [`PackedKey`], counted from the least significant byte.
mod at {
    pub(super) const ROOT_TAG: usize = 14;
    pub(super) const PC: usize = 10;
    pub(super) const EXCEPTION: usize = 8;
    pub(super) const COMPONENT: usize = 7;
    pub(super) const SLOT: usize = 5;
    pub(super) const HANDLER: usize = 3;
    pub(super) const EXTRA: usize = 0;
}

/// The root tags, in the order of [`Root`]'s variants.
const TAG_PC: u8 = 0;
const TAG_TIME: u8 = 1;
const TAG_IDLE: u8 = 2;

impl StackKey {
    /// The key as one integer; [`PackedKey::unpack`] is its inverse.
    #[must_use]
    #[inline]
    pub(crate) fn pack(self) -> PackedKey {
        let (tag, pc) = match self.root {
            Root::Pc(pc) => (TAG_PC, pc),
            Root::Time => (TAG_TIME, 0),
            Root::Idle => (TAG_IDLE, 0),
        };
        let field = |value: u128, at: usize| value << (8 * at);
        PackedKey(
            field(u128::from(tag), at::ROOT_TAG)
                | field(u128::from(pc), at::PC)
                | field(u128::from(self.exception), at::EXCEPTION)
                | field(self.component as u128, at::COMPONENT)
                | field(u128::from(self.slot), at::SLOT)
                | field(u128::from(self.handler), at::HANDLER)
                | field(u128::from(self.extra), at::EXTRA),
        )
    }
}

impl PackedKey {
    /// The key this was packed from.
    #[must_use]
    pub(crate) fn unpack(self) -> StackKey {
        let b = self.0.to_le_bytes();
        let word = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let root = match b[at::ROOT_TAG] {
            TAG_PC => Root::Pc(u32::from_le_bytes([
                b[at::PC],
                b[at::PC + 1],
                b[at::PC + 2],
                b[at::PC + 3],
            ])),
            TAG_TIME => Root::Time,
            _ => Root::Idle,
        };
        StackKey {
            root,
            exception: word(at::EXCEPTION),
            component: Component::ALL[usize::from(b[at::COMPONENT])],
            slot: word(at::SLOT),
            handler: word(at::HANDLER),
            extra: word(at::EXTRA),
        }
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "foldhash at its fixed seed (profiling.md, \"Details and edge cases\"; determinism.md); looked up by \
              key only, never iterated: the output order comes from the slot vector, sorted by `Aggregate::entries`"
)]
type SlotMap = std::collections::HashMap<PackedKey, usize, foldhash::fast::FixedState>;

/// Bits of a key's place in the slot table of an [`Aggregate`].
const TABLE_BITS: u32 = 8;
/// Places in the slot table.
const TABLE_LEN: usize = 1 << TABLE_BITS;

impl PackedKey {
    /// The key's place in the slot table: the top bits of its two halves, folded and multiplied by an odd constant
    /// (2^64 over the golden ratio), so that every field of the key moves it.
    #[inline]
    fn place(self) -> usize {
        const MIX: u64 = 0x9e37_79b9_7f4a_7c15;
        let half = |bits: u128| u64::try_from(bits & u128::from(u64::MAX)).unwrap_or_default();
        let folded = half(self.0) ^ half(self.0 >> 64);
        usize::try_from(folded.wrapping_mul(MIX) >> (64 - TABLE_BITS)).unwrap_or_default()
    }
}

/// The recorder's aggregate: values per key (profiling.md "Concepts").
///
/// The values sit in a vector in first-seen order. The
/// hot keys of a run are few and come again and again (a loop of blocks, one probe pair after the other), so a
/// flat table of slot numbers, indexed by [`PackedKey::place`], finds them with no hashing; the table remembers the
/// slot of the key last added at each place, and the map behind it finds the slot of every other key.
#[derive(Clone, Debug)]
pub struct Aggregate {
    slots: Vec<(PackedKey, Values)>,
    index: SlotMap,
    /// Per place the slot of the key last added there; right only if the slot holds the key being looked up (a
    /// place no key was added at names slot 0, which may not exist yet).
    table: Box<[usize; TABLE_LEN]>,
}

impl Default for Aggregate {
    fn default() -> Aggregate {
        Aggregate {
            slots: Vec::new(),
            index: SlotMap::default(),
            table: Box::new([0; TABLE_LEN]),
        }
    }
}

impl Aggregate {
    /// Adds `values` to the key's values.
    pub fn add(&mut self, key: StackKey, values: Values) {
        self.add_packed(key.pack(), values);
    }

    #[inline]
    pub(crate) fn add_packed(&mut self, key: PackedKey, values: Values) {
        let place = key.place();
        if let Some((slot_key, total)) = self.slots.get_mut(self.table[place])
            && *slot_key == key
        {
            total.add(values);
            return;
        }
        let slot = self.slot_of(key);
        self.table[place] = slot;
        self.slots[slot].1.add(values);
    }

    /// The slot of `key`, made if it has none.
    fn slot_of(&mut self, key: PackedKey) -> usize {
        *self.index.entry(key).or_insert_with(|| {
            self.slots.push((key, Values::default()));
            self.slots.len() - 1
        })
    }

    /// Adds every key's values of `other` (several start/stop windows of one machine).
    pub fn merge(&mut self, other: &Aggregate) {
        for &(key, values) in &other.slots {
            self.add_packed(key, values);
        }
    }

    /// The values of `key`, if it was added.
    #[must_use]
    pub fn get(&self, key: &StackKey) -> Option<Values> {
        let &slot = self.index.get(&key.pack())?;
        Some(self.slots[slot].1)
    }

    /// All keys with their values, sorted by key.
    #[must_use]
    pub fn entries(&self) -> Vec<(StackKey, Values)> {
        let mut entries = self.slots.clone();
        entries.sort_unstable_by_key(|&(k, _)| k);
        entries.into_iter().map(|(k, v)| (k.unpack(), v)).collect()
    }

    /// The aggregate as a profile without context: every key as its pseudo-stack ([`StackKey::stack`], its models and
    /// registers named by `names`), ticks converted with `rate`.
    #[must_use]
    pub fn to_profile(&self, rate: Calibration, names: &dyn Names) -> Profile {
        let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        let mut profile = Profile::new();
        for (key, v) in self.entries() {
            let columns = [
                count(rate.nanos(v.host_ticks)),
                count(v.calls),
                count(rate.nanos(v.est_ticks)),
                count(v.bytes),
                count(v.alloc_calls),
                count(v.alloc_bytes),
            ];
            profile.insert(key.stack(names), &columns);
        }
        profile
    }
}

/// What the pseudo-stacks of a profile call the machine's parts (profiling.md "The pprof file").
pub trait Names {
    /// The name of the model in `slot`.
    fn slot(&self, slot: u16) -> String;
    /// The name of register `index` of the model in `slot`.
    fn register(&self, slot: u16, index: u16) -> String;
    /// The name of output port `port` of the model in `slot`; empty if it has none.
    fn output(&self, slot: u16, port: u16) -> String;
}

impl StackKey {
    /// The `extra` of an MMIO key: register `index` and the direction (the index is stored plus one, so that 0
    /// means no register).
    #[must_use]
    pub fn register_extra(index: u16, write: bool) -> u16 {
        index.saturating_add(1).saturating_mul(2) | u16::from(write)
    }

    /// The `extra` of an `access` key: the kind (a store, else a load) in bit 0 and the class above it.
    #[must_use]
    pub fn access_extra(store: bool, class: AccessClass) -> u16 {
        ((class as u16) << 1) | u16::from(store)
    }

    /// The frame below `access` of an `access` key (the kind and class) and its `kind` and `reason` labels.
    fn access_frame(&self) -> Option<(Frame, [Label; 2])> {
        let (store, class) = self
            .access()
            .filter(|_| self.component == Component::Access)?;
        let kind = if store { "store" } else { "load" };
        let label = |key: &str, value: &str| Label {
            key: key.to_owned(),
            value: LabelValue::Str(value.to_owned()),
        };
        let labels = [label("kind", kind), label("reason", class.name())];
        Some((Frame::named(format!("{kind} {}", class.name())), labels))
    }

    /// The kind and class of an `access` key's `extra` ([`StackKey::access_extra`]), `None` for an unknown class.
    fn access(&self) -> Option<(bool, AccessClass)> {
        let class = AccessClass::ALL.get(usize::from(self.extra >> 1))?;
        Some((self.extra & 1 == 1, *class))
    }

    /// The register and direction of an MMIO key's `extra` ([`StackKey::register_extra`]), `None` without one.
    fn register(&self) -> Option<(u16, bool)> {
        if !matches!(self.component, Component::Mmio | Component::Model) {
            return None;
        }
        let index = (self.extra >> 1).checked_sub(1)?;
        Some((index, self.extra & 1 == 1))
    }

    /// The frame of a `handler`, `timers` or `settle` key below its component: the model's handler, the planning of
    /// the run loop, or what the settle loop counted. `None` for the other components.
    fn work_frame(&self, names: &dyn Names) -> Option<Frame> {
        let name = match self.component {
            Component::Handler => {
                let timer = self.handler.checked_sub(1);
                let timer = timer.map_or_else(String::new, |i| format!("#{i}"));
                format!("model:{}::timer{timer}", names.slot(self.slot))
            }
            Component::Timers if self.extra == TimerWork::Plan.extra() => "plan".to_owned(),
            Component::Settle => match Settled::of(self.extra) {
                Settled::Instant => "instant".to_owned(),
                Settled::Round => "round".to_owned(),
                Settled::Commit { port } => {
                    let output = match names.output(self.slot, port) {
                        name if name.is_empty() => format!("#{port}"),
                        name => name,
                    };
                    format!("commit {}.{output}", names.slot(self.slot))
                }
            },
            _ => return None,
        };
        Some(Frame::named(name))
    }

    /// The pseudo-stack of a [`Component::Counter`] key: `framework ◄ engine ◄ <name>`.
    fn counter_stack(&self) -> Stack {
        let name = Counter::ALL
            .get(usize::from(self.extra))
            .map_or_else(|| format!("#{}", self.extra), |c| c.name().to_owned());
        Stack {
            frames: vec![
                Frame::named("framework"),
                Frame::named("engine"),
                Frame::named(name),
            ],
            labels: Vec::new(),
        }
    }

    /// The pseudo-stack of a [`Component::Memory`] key: `memory ◄ <category>`, and `model:<name>` below `model state`.
    fn memory_stack(&self, names: &dyn Names) -> Stack {
        let of = MemoryUse::ALL.get(usize::from(self.extra));
        let category = of.map_or_else(|| format!("#{}", self.extra), |of| of.name().to_owned());
        let mut frames = vec![Frame::named("memory"), Frame::named(category)];
        if of == Some(&MemoryUse::ModelState) {
            frames.push(Frame::named(format!("model:{}", names.slot(self.slot))));
        }
        Stack {
            frames,
            labels: Vec::new(),
        }
    }

    /// The pseudo-stack of the key, guest first (profiling.md "The pprof file"): the root (a PC raw, as `guest:0x…` at
    /// its address), then the component; MMIO keys continue with the register (`reg:<model>.<register> <r|w>`), the
    /// model frame with the handler that served it, an `nvic` key with its transition. A non-zero `exception` is the
    /// sample's `exception` label. A `handler`, `timers` or `settle` key continues with its work frame, and an
    /// `access` key with the frame of the access and its `kind` and `reason` labels.
    #[must_use]
    pub fn stack(&self, names: &dyn Names) -> Stack {
        match self.component {
            Component::Counter => return self.counter_stack(),
            Component::Memory => return self.memory_stack(names),
            _ => {}
        }
        let root = match self.root {
            Root::Pc(pc) => Frame::at(format!("guest:{pc:#010x}"), u64::from(pc)),
            Root::Time => Frame::named("guest:(time)"),
            Root::Idle => Frame::named("idle"),
        };
        let component = match self.component {
            Component::Helper => format!("helper#{}", self.extra),
            Component::Model => Component::Mmio.name().to_owned(),
            Component::Handler => Component::Timers.name().to_owned(),
            other => other.name().to_owned(),
        };
        let mut frames = vec![root, Frame::named(component)];
        if let Some((index, write)) = self.register() {
            let slot = names.slot(self.slot);
            let register = match names.register(self.slot, index) {
                name if name.is_empty() => format!("#{index}"),
                name => name,
            };
            let (direction, handler) = if write { ('w', "write") } else { ('r', "read") };
            frames.push(Frame::named(format!("reg:{slot}.{register} {direction}")));
            let model = format!("model:{slot}::{handler} {register} (incl. gate, booking)");
            frames.extend((self.component == Component::Model).then(|| Frame::named(model)));
        }
        if self.component == Component::Nvic {
            let transition = Transition::ALL.get(usize::from(self.extra));
            frames.extend(transition.and_then(|t| t.name()).map(Frame::named));
        }
        frames.extend(self.work_frame(names));
        let access = self.access_frame();
        frames.extend(access.as_ref().map(|(frame, _)| frame.clone()));
        let exception = (self.exception != 0).then(|| Label {
            key: "exception".to_owned(),
            value: LabelValue::Num(i64::from(self.exception)),
        });
        Stack {
            frames,
            labels: access
                .into_iter()
                .flat_map(|(_, labels)| labels)
                .chain(exception)
                .collect(),
        }
    }
}

/// The names of the tests of every view: models `m<slot>` with registers `R0`, `R1` and an unnamed third, and an
/// output `irq` and an unnamed second.
#[cfg(test)]
pub(crate) struct Plain;

#[cfg(test)]
impl Names for Plain {
    fn slot(&self, slot: u16) -> String {
        format!("m{slot}")
    }

    fn register(&self, _: u16, index: u16) -> String {
        ["R0", "R1", ""][usize::from(index)].into()
    }

    fn output(&self, _: u16, port: u16) -> String {
        ["irq", ""][usize::from(port)].into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names_of(stack: &Stack) -> Vec<&str> {
        stack.frames.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn mmio_keys_name_their_register_and_model_frame() {
        let mmio = |component, write| StackKey {
            slot: 2,
            extra: StackKey::register_extra(1, write),
            ..key(Root::Pc(0x40), component)
        };
        assert_eq!(
            names_of(&mmio(Component::Mmio, false).stack(&Plain)),
            ["guest:0x00000040", "mmio", "reg:m2.R1 r"]
        );
        assert_eq!(
            names_of(&mmio(Component::Model, true).stack(&Plain)),
            [
                "guest:0x00000040",
                "mmio",
                "reg:m2.R1 w",
                "model:m2::write R1 (incl. gate, booking)"
            ]
        );
        // Register 0 is a register: the index is stored plus one.
        let first = StackKey {
            extra: StackKey::register_extra(0, false),
            ..key(Root::Time, Component::Model)
        };
        assert_eq!(
            names_of(&first.stack(&Plain)),
            [
                "guest:(time)",
                "mmio",
                "reg:m0.R0 r",
                "model:m0::read R0 (incl. gate, booking)"
            ]
        );
        // A register without a name is shown by its index.
        let unnamed = StackKey {
            extra: StackKey::register_extra(2, false),
            ..key(Root::Time, Component::Mmio)
        };
        assert_eq!(
            names_of(&unnamed.stack(&Plain)),
            ["guest:(time)", "mmio", "reg:m0.#2 r"]
        );
        // No register, no register frames.
        assert_eq!(
            names_of(&key(Root::Idle, Component::Mmio).stack(&Plain)),
            ["idle", "mmio"]
        );
    }

    #[test]
    fn helper_keys_name_the_helper_not_a_register() {
        let helper = StackKey {
            extra: 7,
            ..key(Root::Pc(4), Component::Helper)
        };
        assert_eq!(
            names_of(&helper.stack(&Plain)),
            ["guest:0x00000004", "helper#7"]
        );
    }

    fn key(root: Root, component: Component) -> StackKey {
        StackKey {
            root,
            exception: 0,
            component,
            slot: 0,
            handler: 0,
            extra: 0,
        }
    }

    fn values(host_ticks: u64, calls: u64) -> Values {
        Values {
            host_ticks,
            calls,
            est_ticks: host_ticks / 2,
            ..Values::default()
        }
    }

    #[test]
    fn values_add_field_by_field_and_saturate() {
        let mut v = Values {
            host_ticks: 1,
            calls: 2,
            est_ticks: 3,
            bytes: 4,
            alloc_calls: 5,
            alloc_bytes: 6,
        };
        v.add(Values {
            host_ticks: 10,
            calls: 20,
            est_ticks: 30,
            bytes: u64::MAX,
            alloc_calls: 50,
            alloc_bytes: u64::MAX,
        });
        assert_eq!(
            v,
            Values {
                host_ticks: 11,
                calls: 22,
                est_ticks: 33,
                bytes: u64::MAX,
                alloc_calls: 55,
                alloc_bytes: u64::MAX,
            }
        );
    }

    #[test]
    fn the_aggregate_adds_per_key_and_merges_windows() {
        let jit = key(Root::Pc(0x0800_0400), Component::Jit);
        let time = key(Root::Time, Component::Timers);
        let mut a = Aggregate::default();
        a.add(jit, values(10, 1));
        a.add(jit, values(4, 1));
        let mut b = Aggregate::default();
        b.add(jit, values(6, 2));
        b.add(time, values(8, 1));
        a.merge(&b);
        assert_eq!(a.get(&jit), Some(values(20, 4)));
        assert_eq!(a.get(&time), Some(values(8, 1)));
        assert_eq!(a.get(&key(Root::Idle, Component::Jit)), None);
    }

    /// Keys that differ in one field each, the extremes of every field, and every component.
    fn sample_keys() -> Vec<StackKey> {
        let roots = [
            Root::Pc(0),
            Root::Pc(1),
            Root::Pc(u32::MAX),
            Root::Time,
            Root::Idle,
        ];
        let mut keys = Vec::new();
        for root in roots {
            for component in Component::ALL {
                keys.push(StackKey {
                    root,
                    exception: u16::MAX,
                    component,
                    slot: 0x1234,
                    handler: 0xfedc,
                    extra: 0x8001,
                });
            }
        }
        for field in 0..4 {
            let mut k = key(Root::Pc(7), Component::Mmio);
            match field {
                0 => k.exception = u16::MAX,
                1 => k.slot = u16::MAX,
                2 => k.handler = u16::MAX,
                _ => k.extra = u16::MAX,
            }
            keys.push(k);
        }
        keys
    }

    #[test]
    fn a_key_packs_losslessly_into_an_integer_ordered_like_the_key() {
        let keys = sample_keys();
        for k in &keys {
            assert_eq!(k.pack().unpack(), *k);
        }
        let mut packed: Vec<_> = keys.iter().map(|k| k.pack()).collect();
        packed.sort_unstable();
        packed.dedup();
        assert_eq!(packed.len(), keys.len(), "packing is injective");
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        let unpacked: Vec<_> = packed.iter().map(|p| p.unpack()).collect();
        assert_eq!(unpacked, sorted);
        for (i, c) in Component::ALL.iter().enumerate() {
            assert_eq!(*c as usize, i);
        }
    }

    /// Every component names its own frame in the pprof pseudo-stack, also the two whose keys render without it
    /// (`counter`, `memory`).
    #[test]
    fn every_component_names_a_frame_of_its_own() {
        let names = Component::ALL.map(Component::name);
        assert_eq!(
            names,
            [
                "jit",
                "interp",
                "mmio",
                "helper",
                "translate",
                "nvic",
                "timers",
                "reconcile",
                "model",
                "access",
                "handler",
                "settle",
                "counter",
                "memory"
            ]
        );
    }

    /// A key other than `a` at the same place of the slot table.
    fn collider(a: StackKey) -> StackKey {
        (0u32..100_000)
            .map(|pc| key(Root::Pc(pc), a.component))
            .find(|k| *k != a && k.pack().place() == a.pack().place())
            .unwrap()
    }

    #[test]
    fn the_slot_table_follows_adds_collisions_merges_and_clones() {
        let jit = key(Root::Pc(4), Component::Jit);
        let time = key(Root::Time, Component::Timers);
        let idle = key(Root::Idle, Component::Nvic);
        let mut agg = Aggregate::default();
        // The first add finds an empty slot vector and a table naming slot 0.
        agg.add(jit, values(1, 1));
        agg.add(jit, values(2, 1));
        // The table names slot 0 at the place of `time` too, where it holds another key.
        agg.add(time, values(4, 1));
        agg.add(jit, values(8, 1));
        agg.add(jit, values(16, 1));
        // A merge adds like any other adds.
        let mut other = Aggregate::default();
        other.add(idle, values(32, 1));
        other.add(time, values(64, 1));
        agg.merge(&other);
        let mut copy = agg.clone();
        agg.add(time, values(128, 1));
        agg.add(jit, values(256, 1));
        assert_eq!(agg.get(&jit), Some(values(1 + 2 + 8 + 16 + 256, 5)));
        assert_eq!(agg.get(&time), Some(values(4 + 64 + 128, 3)));
        assert_eq!(agg.get(&idle), Some(values(32, 1)));
        // The clone has the table of the moment it was made and is independent of the original.
        copy.add(time, values(1000, 1));
        assert_eq!(copy.get(&time), Some(values(4 + 64 + 1000, 3)));
        assert_eq!(copy.get(&jit), Some(values(1 + 2 + 8 + 16, 4)));
        assert_eq!(agg.entries().len(), 3);
    }

    #[test]
    fn keys_at_one_place_of_the_slot_table_evict_each_other_and_keep_their_totals() {
        let jit = key(Root::Pc(4), Component::Jit);
        let other_jit = collider(jit);
        let mut clash = Aggregate::default();
        for (i, k) in [jit, other_jit, jit, other_jit, other_jit]
            .into_iter()
            .enumerate()
        {
            clash.add(k, values(1 << i, 1));
        }
        assert_eq!(clash.get(&jit), Some(values(1 + 4, 2)));
        assert_eq!(clash.get(&other_jit), Some(values(2 + 8 + 16, 3)));
        assert_eq!(clash.entries().len(), 2);
    }

    #[test]
    fn entries_are_sorted_by_key_whatever_the_insertion_order() {
        let keys = [
            key(Root::Idle, Component::Nvic),
            key(Root::Pc(8), Component::Mmio),
            key(Root::Time, Component::Reconcile),
            key(Root::Pc(4), Component::Interp),
        ];
        let mut a = Aggregate::default();
        for (i, k) in keys.iter().enumerate() {
            a.add(*k, values(i as u64, 1));
        }
        let got: Vec<StackKey> = a.entries().into_iter().map(|(k, _)| k).collect();
        assert_eq!(got, [keys[3], keys[1], keys[2], keys[0]]);
        assert!(format!("{a:?}").contains("Aggregate"));
    }

    #[test]
    fn an_aggregate_becomes_a_profile_of_guest_first_stacks_in_nanoseconds() {
        let jit = key(Root::Pc(0x0800_0400), Component::Jit);
        let mut a = Aggregate::default();
        let v = Values {
            host_ticks: 2_000,
            calls: 5,
            est_ticks: 1_000,
            bytes: 9,
            alloc_calls: 7,
            alloc_bytes: 512,
        };
        a.add(jit, v);
        a.add(key(Root::Time, Component::Reconcile), v);
        a.add(
            key(Root::Idle, Component::Nvic),
            Values {
                host_ticks: u64::MAX,
                ..v
            },
        );
        let p = a.to_profile(Calibration::measured(2, 1), &Plain);
        let stacks: Vec<_> = p
            .samples()
            .map(|(s, v)| {
                (
                    s.frames.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
                    v[0],
                )
            })
            .collect();
        let expected: [(&[&str], i64); 3] = [
            (&["guest:(time)", "reconcile"], 1_000),
            (&["guest:0x08000400", "jit"], 1_000),
            (&["idle", "nvic"], i64::MAX),
        ];
        assert_eq!(stacks.len(), 3);
        for (want, got) in expected.iter().zip(&stacks) {
            assert_eq!((want.0, want.1), (got.0.as_slice(), got.1));
        }
        assert_eq!(
            p.values(&jit.stack(&Plain)),
            Some(&[1_000, 5, 500, 9, 7, 512][..])
        );
        assert_eq!(jit.stack(&Plain).frames[0].address, Some(0x0800_0400));
        let huge = Values {
            calls: u64::MAX,
            ..v
        };
        let mut b = Aggregate::default();
        b.add(jit, huge);
        let calls = b
            .to_profile(Calibration::NANOSECONDS, &Plain)
            .values(&jit.stack(&Plain))
            .unwrap()[1];
        assert_eq!(calls, i64::MAX);
    }

    #[test]
    fn an_nvic_key_names_its_transition_and_a_non_zero_exception_is_a_label() {
        let nvic = |exception, extra| StackKey {
            exception,
            extra,
            ..key(Root::Pc(0x0800_0200), Component::Nvic)
        };
        let tail = |exception, transition: Transition| {
            let stack = nvic(exception, transition.extra()).stack(&Plain);
            let below: Vec<String> = stack.frames[2..].iter().map(|f| f.name.clone()).collect();
            (below, stack.labels)
        };
        let label = |n| {
            vec![Label {
                key: "exception".to_owned(),
                value: LabelValue::Num(n),
            }]
        };
        assert_eq!(tail(0, Transition::Event), (vec![], vec![]));
        assert_eq!(
            tail(61, Transition::Entry),
            (vec!["entry".to_owned()], label(61))
        );
        assert_eq!(
            tail(61, Transition::Return),
            (vec!["return".to_owned()], label(61))
        );
        assert_eq!(
            tail(3, Transition::Tailchain),
            (vec!["tailchain".to_owned()], label(3))
        );
        let stack = nvic(0, 99).stack(&Plain);
        assert_eq!(
            names_of(&stack),
            ["guest:0x08000200", "nvic"],
            "no such transition"
        );
        for (i, t) in Transition::ALL.iter().enumerate() {
            assert_eq!(usize::from(t.extra()), i);
        }
    }

    /// An `access` key is a counted event of kind and class: `guest:<pc> <- access <- <kind> <class>`, labeled with
    /// both; an unknown class names no frame below `access`.
    #[test]
    fn an_access_key_names_its_kind_and_class() {
        let access = |extra| StackKey {
            extra,
            ..key(Root::Pc(0x0800_0200), Component::Access)
        };
        for (store, kind) in [(false, "load"), (true, "store")] {
            let stack = access(StackKey::access_extra(store, AccessClass::Fast)).stack(&Plain);
            assert_eq!(
                names_of(&stack),
                ["guest:0x08000200", "access", &format!("{kind} fast")]
            );
            let label = |key: &str, value: &str| Label {
                key: key.to_owned(),
                value: LabelValue::Str(value.to_owned()),
            };
            assert_eq!(stack.labels, [label("kind", kind), label("reason", "fast")]);
        }
        let stack = access(StackKey::access_extra(false, AccessClass::Fast) | 0xf0).stack(&Plain);
        assert_eq!(names_of(&stack), ["guest:0x08000200", "access"]);
        assert_eq!(stack.labels, []);
        for (i, c) in AccessClass::ALL.iter().enumerate() {
            assert_eq!(usize::from(StackKey::access_extra(false, *c) >> 1), i);
        }
        let names = AccessClass::ALL.map(AccessClass::name);
        assert_eq!(
            names,
            [
                "fast", "crossing", "code", "mmio", "unmapped", "readonly", "tap", "grant", "stack"
            ]
        );
    }

    #[test]
    fn frame_names_are_the_pprof_mapping() {
        let names: Vec<_> = [
            Component::Jit,
            Component::Interp,
            Component::Mmio,
            Component::Helper,
            Component::Translate,
            Component::Nvic,
            Component::Timers,
            Component::Reconcile,
            Component::Model,
            Component::Access,
            Component::Handler,
            Component::Settle,
        ]
        .map(Component::name)
        .into();
        assert_eq!(
            names,
            [
                "jit",
                "interp",
                "mmio",
                "helper",
                "translate",
                "nvic",
                "timers",
                "reconcile",
                "model",
                "access",
                "handler",
                "settle"
            ]
        );
    }

    /// A handler key, a model's timer entry, is `guest:(time) <- timers <- model:<slot>::timer`, with the index of
    /// the trigger that ran.
    #[test]
    fn a_handler_key_names_its_model_and_what_ran_it() {
        let handler = StackKey {
            slot: 1,
            ..key(Root::Time, Component::Handler)
        };
        assert_eq!(
            names_of(&handler.stack(&Plain)).join(" "),
            "guest:(time) timers model:m1::timer"
        );
        let trigger = StackKey {
            handler: 3,
            ..handler
        };
        assert_eq!(
            names_of(&trigger.stack(&Plain)).join(" "),
            "guest:(time) timers model:m1::timer#2"
        );
    }

    /// The agenda's plan is a frame of its own below `timers`, the firing of an entry is `timers` itself.
    #[test]
    fn the_plan_of_the_run_loop_is_told_from_the_firing_of_an_entry() {
        let timers = |work: TimerWork| StackKey {
            extra: work.extra(),
            ..key(Root::Time, Component::Timers)
        };
        assert_eq!(
            names_of(&timers(TimerWork::Fire).stack(&Plain)),
            ["guest:(time)", "timers"]
        );
        assert_eq!(
            names_of(&timers(TimerWork::Plan).stack(&Plain)),
            ["guest:(time)", "timers", "plan"]
        );
    }

    /// A settle key counts instants, rounds, and the commits of one output (named, else by its port).
    #[test]
    fn a_settle_key_names_what_it_counts() {
        let settle = |count: Settled| StackKey {
            slot: 2,
            extra: count.extra(),
            ..key(Root::Time, Component::Settle)
        };
        let named = |count| names_of(&settle(count).stack(&Plain)).join(" ");
        assert_eq!(named(Settled::Instant), "guest:(time) settle instant");
        assert_eq!(named(Settled::Round), "guest:(time) settle round");
        assert_eq!(
            named(Settled::Commit { port: 0 }),
            "guest:(time) settle commit m2.irq"
        );
        assert_eq!(
            named(Settled::Commit { port: 1 }),
            "guest:(time) settle commit m2.#1"
        );
        for count in [
            Settled::Instant,
            Settled::Round,
            Settled::Commit { port: 7 },
        ] {
            assert_eq!(Settled::of(count.extra()), count);
        }
        assert_eq!(Settled::Commit { port: u16::MAX }.extra(), u16::MAX);
    }
}
