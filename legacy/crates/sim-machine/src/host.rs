//! The host object the machine lends a handler (`sim_periph::BusHost`, engine.md "Details and edge cases"): one object
//! for guest memory, the slot table and the order counter ([`MachineHost`], lent to a slot as [`MachineBusHost`]), so
//! that an access of a bus master (a model's `Bus`, the core's stacking and vector fetches) into a peripheral window
//! takes the target slot out of the table, runs its handler with a host reborrowed from the same object at the access
//! time and puts it back. The handler-time operations without the bus (order counter, deferral grants and the booking
//! of a handler: `touch` before it, `after` with its effects) have one copy, [`MachineRegisterHost`] (mmio.md
//! "Concepts"), which the lent bus host builds per call; the instance books every handler itself through it (a CPU
//! access through the place index gets it directly, `System::cpu_access`, mmio.md "The routed path"). Every other
//! access takes the chains of the master port it is issued on (machine-description.md "Access path"), the CPU's
//! and the debugger's by the core's port rule ([`MachineHost::cpu_issued`]); a target is memory,
//! [`MachineHost::memory`], or a model's window, [`MachineHost::window_end`]; taps ([`crate::watch`]) only while
//! there are any. Deferred writers (machine-description.md
//! "Deferred writers", [`crate::grants`]): the host grants their ranges ([`MachineRegisterHost`]) and catches a writer
//! up before each of its handlers and in the Reconcile step of another master's access to the bytes it covers
//! ([`MachineHost::reconcile`]). Also here: the handler-time state shared by all slots ([`Timing`]) and the agenda of
//! the global event queue ([`Agenda`]).

use std::any::Any;
use std::hash::Hash;

use sim_engine::{BusCx, Engine, MappingId, PAGE_BITS, PageBits, TableKey};
use sim_periph::access::MasterPort;
use sim_periph::describe::{Lent, WireStep};
use sim_periph::model::Reply;
use sim_periph::regs::Access;
use sim_periph::{
    Anchored, Attrs, Bus, BusError, BusHost, Clock, Covered, Delivered, EntryReaders, EntrySink,
    Env, HandlerEffects, Host, Instance, Learn, MasterAccess, MasterId, Mmio, PolicyLayer,
    PolicyNext, RegisterHost, Request, Response, SlotId, Warning, route_walk,
};
use sim_profile::Counter;
use sim_types::image::FormulaRecord;
use sim_types::mem::NeutralAttrs;
use sim_types::track::{self, Completion};
use sim_types::{AccessKind, Addr, BusFault, CoreAccess, CoreBus, Instant, Size, Ticks};

use crate::cache::{Cache, Flips, MasterPage, Mastered};
use crate::cells::MachineCell;
use crate::cpu_clock::CpuClock;
use crate::held::{CpuPause, Issued};
use crate::path::{self, Chains, MachineParts, Targeted};
use crate::system::{
    Book, Cx, Scratch, Shared, State, Topology, Walked, Warned, access_chains_on, is_cpu,
    learn_place_page, memory_walk, register_walk, tap_chained, walk_through,
};
use crate::target::{Span, TargetId, Window};

/// Guest memory (RAM and flash) as the machine reaches it: the JIT's own outside a run, the memory lent to a
/// slow path during one. Writes invalidate translated code.
pub(crate) trait GuestMem {
    /// Reads host-backed memory; `false` if any byte has none.
    fn read(&self, addr: u32, buf: &mut [u8]) -> bool;
    /// Writes host-backed memory; `false` (nothing written) if any byte has none.
    fn write(&mut self, addr: u32, data: &[u8]) -> bool;
    /// Sets the machine bits of the JIT page holding `page` (machine-description.md "JIT view"); during a run the
    /// running block ends. Memory without a code cache has none.
    fn set_page_bits(&mut self, page: u32, bits: PageBits) {
        let _ = (page, bits);
    }
    /// A port of the CPU lost a key that the tuple of port keys of the view the engine names `key` holds: the JIT's
    /// view goes with its blocks (`sim_engine::Engine::evict_table`); during a run, when the run ends, after its
    /// switch. Memory without a code cache has no views.
    fn evict_table(&mut self, key: TableKey) {
        let _ = key;
    }
    /// The CPU's table key changed to the one the engine names `key`: the JIT switches to its view of the key
    /// (`sim_engine::Engine::switch_table`); during a run, when the run ends. Memory without a code cache has no views.
    fn switch_table(&mut self, key: TableKey) {
        let _ = key;
    }
    /// Whether a switch or an eviction of a view waits for the run to end (during a run); between runs the engine
    /// makes it at once, and memory without a code cache has no views to wait for.
    fn defers_views(&self) -> bool {
        false
    }
    /// Whether a JIT page holding one of the `len` bytes at `addr` holds translated code (memory without a
    /// code cache holds none).
    fn has_code(&self, addr: u32, len: u32) -> bool {
        let _ = (addr, len);
        false
    }
    /// The direct memory path's load (machine-description.md "Access path"): the value of the `size`
    /// bytes at `addr` if the page test of generated code lets a load through; `None` (a miss) otherwise.
    /// Memory without a page table always misses.
    fn fast_load(&self, addr: u32, size: Size) -> Option<u32> {
        let _ = (addr, size);
        None
    }
    /// The direct memory path's store of the low `size` bytes of `value` at `addr` if the page test of generated
    /// code lets a store through (not on pages with translated code); `false` (a miss, nothing written)
    /// otherwise. Memory without a page table always misses.
    fn fast_store(&mut self, addr: u32, size: Size, value: u32) -> bool {
        let _ = (addr, size, value);
        false
    }
    /// Sets the kind byte of slot `slot` of the engine's image mapping `mapping` to `kind`
    /// (`sim_engine::Engine::set_word_kind`, which never sets `KIND_FORMULA`: [`GuestMem::set_formula`] does, with
    /// its record): generated code tests it at each access, so the next access takes the new kind and no block
    /// ends. Memory without image mappings has none.
    fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        let _ = (mapping, slot, kind);
    }
    /// Sets the word of slot `slot` of the engine's image mapping `mapping` to `value`
    /// (`sim_engine::Engine::set_image_word`): a view slot's value, before its kind is set. Memory without image
    /// mappings has none.
    fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        let _ = (mapping, slot, value);
    }
    /// Sets the counter formula record of the register whose view slot is `slot` in the engine's image mapping
    /// `mapping` to `record`, then the slot's `KIND_FORMULA`, in one call (`sim_engine::Engine::set_formula`).
    /// Memory without image mappings has none.
    fn set_formula(&mut self, mapping: MappingId, slot: u16, record: &FormulaRecord) {
        let _ = (mapping, slot, record);
    }
}

impl<F: Clone, C: Copy + Eq, E: Copy + Eq + Hash + Default, S> GuestMem for Engine<F, C, E, S> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> bool {
        self.memory().read(addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> bool {
        self.write_memory(addr, data)
    }

    #[inline]
    fn fast_load(&self, addr: u32, size: Size) -> Option<u32> {
        self.memory().fast_load(addr, size)
    }

    #[inline]
    fn fast_store(&mut self, addr: u32, size: Size, value: u32) -> bool {
        Self::fast_store(self, addr, size, value)
    }

    fn set_page_bits(&mut self, page: u32, bits: PageBits) {
        Self::set_page_bits(self, page, bits);
    }

    fn evict_table(&mut self, key: TableKey) {
        Self::evict_table(self, key);
    }

    fn switch_table(&mut self, key: TableKey) {
        Self::switch_table(self, key);
    }

    fn has_code(&self, addr: u32, len: u32) -> bool {
        self.memory().has_code(addr, len)
    }

    fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        Self::set_word_kind(self, mapping, slot, kind);
    }

    fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        Self::set_image_word(self, mapping, slot, value);
    }

    fn set_formula(&mut self, mapping: MappingId, slot: u16, record: &FormulaRecord) {
        Self::set_formula(self, mapping, slot, record);
    }
}

impl GuestMem for BusCx<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> bool {
        self.memory().read(addr, buf)
    }

    fn defers_views(&self) -> bool {
        true
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> bool {
        self.write_memory(addr, data)
    }

    fn set_page_bits(&mut self, page: u32, bits: PageBits) {
        Self::set_page_bits(self, page, bits);
    }

    fn evict_table(&mut self, key: TableKey) {
        Self::evict_table(self, key);
    }

    fn switch_table(&mut self, key: TableKey) {
        Self::switch_table(self, key);
    }

    fn has_code(&self, addr: u32, len: u32) -> bool {
        self.memory().has_code(addr, len)
    }

    fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        Self::set_word_kind(self, mapping, slot, kind);
    }

    fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        Self::set_image_word(self, mapping, slot, value);
    }

    fn set_formula(&mut self, mapping: MappingId, slot: u16, record: &FormulaRecord) {
        Self::set_formula(self, mapping, slot, record);
    }

    #[inline]
    fn fast_store(&mut self, addr: u32, size: Size, value: u32) -> bool {
        Self::fast_store(self, addr, size, value)
    }
}

/// Hands `mem` the machine bits the engine cache's page view (memory-access.md "Three views of the one cache") has
/// for the JIT pages numbered `pages`: the pages a learn flipped, each a page of a [`crate::cache::PageRun`].
pub(crate) fn page_bits(cache: &Cache, mem: &mut dyn GuestMem, pages: &[u32]) {
    for &page in pages {
        mem.set_page_bits(page << PAGE_BITS, cache.bits(page));
    }
}

/// The answer of guest memory in `mem` to an access of `size` at `addr` (a store of `data`, if any; it writes only
/// if `writable`).
///
/// # Errors
/// [`BusError::Unmapped`] for a load of bytes without host memory, [`BusError::Denied`] for a store that writes
/// nothing.
pub(crate) fn memory(
    mem: &mut dyn GuestMem,
    addr: u32,
    (size, data): (Size, Option<u32>),
    writable: bool,
) -> Response {
    let n = size.bytes() as usize;
    match data {
        None => {
            let mut b = [0; 4];
            let read = mem.read(addr, &mut b[..n]);
            read.then(|| u32::from_le_bytes(b))
                .ok_or(BusError::Unmapped)
        }
        Some(v) => {
            let written = writable && mem.write(addr, &v.to_le_bytes()[..n]);
            written.then_some(0).ok_or(BusError::Denied)
        }
    }
}

/// Takes peripheral slot `s` (from 1) out of the slots of `sh`; `None` if it is out (its handler runs).
pub(crate) fn take_slot(sh: &mut Shared, s: usize) -> Option<Box<dyn Instance<MachineHosts>>> {
    sh.slots[s - 1].take()
}

/// The handler-time state shared by all slots: the current time, the order counter and the processor clock.
pub(crate) struct Timing {
    pub(crate) now: Instant,
    pub(crate) order: u64,
    /// The processor clock: the clock the core's input holds and its cycle times.
    pub(crate) cpu: CpuClock,
}

impl Timing {
    /// The processor clock.
    pub(crate) const fn cpu_clock(&self) -> Option<&Anchored<Clock>> {
        self.cpu.clock()
    }

    /// The start of cycle `ticks` from the cached cycle times of the processor clock (`None`: see
    /// [`CpuClock::time_at`]).
    #[inline]
    pub(crate) fn cached_cpu_time(&self, ticks: Ticks) -> Option<Instant> {
        self.cpu.time_at(ticks)
    }

    /// Makes the cached cycle times those of the processor clock from cycle `first` on.
    pub(crate) fn renew_cpu_times(&mut self, first: Ticks) {
        self.cpu.renew(first);
    }

    /// A run of `budget` cycles starts at cycle `start`: its run clock (`cpu_clock::RunClock`) from the cached cycle
    /// times, made anew from `start` where those do not reach the run's bound (none if neither does).
    pub(crate) fn start_run(&mut self, start: Ticks, budget: u64) {
        if !self.cpu.start_run(start, budget) {
            self.cpu.renew(start);
            self.cpu.start_run(start, budget);
        }
    }
}

/// Slot `s` of the table (the core in `core`, peripheral `s` in `slots[s - 1]`), outside every handler of it: between
/// handlers, or a slot whose code ran in the walk that just ended (`crate::system::register_walk`).
#[inline]
pub(crate) fn slot_of<'s>(
    core: &'s mut Option<&mut dyn Instance<MachineHosts>>,
    slots: &'s mut [Option<Box<dyn Instance<MachineHosts>>>],
    s: usize,
) -> &'s mut dyn Instance<MachineHosts> {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-lent (a slot is out of the table only while its handler runs, and \
                  the machine reaches slots this way only between handlers or as a slot whose code ran in the walk \
                  that just ended)"
    )]
    slot_in_mut(core, slots, s).expect("a slot outside every handler")
}

/// Slot `s` of the table to change it in place (the core in `core`, peripheral `s` in `slots[s - 1]`), `None`
/// while it is out (its handler runs).
#[inline]
pub(crate) fn slot_in_mut<'s>(
    core: &'s mut Option<&mut dyn Instance<MachineHosts>>,
    slots: &'s mut [Option<Box<dyn Instance<MachineHosts>>>],
    s: usize,
) -> Option<&'s mut dyn Instance<MachineHosts>> {
    match s.checked_sub(1) {
        None => core.as_deref_mut(),
        Some(i) => slots[i].as_deref_mut(),
    }
}

/// Slot `s` of the table (the core in `core`, peripheral `s` in `slots[s - 1]`), `None` while it is out (its
/// handler runs): the lookup of an access path, which may meet a slot out (mmio.md "The generic path").
pub(crate) fn slot_in<'s>(
    core: Option<&'s dyn Instance<MachineHosts>>,
    slots: &'s [Option<Box<dyn Instance<MachineHosts>>>],
    s: usize,
) -> Option<&'s dyn Instance<MachineHosts>> {
    match s.checked_sub(1) {
        None => core,
        Some(i) => slots[i].as_deref(),
    }
}

/// A slot out of the table while its handler runs.
enum Out<'a> {
    Core(&'a mut dyn Instance<MachineHosts>),
    Peripheral(Box<dyn Instance<MachineHosts>>),
}

impl Out<'_> {
    fn slot(&mut self) -> &mut dyn Instance<MachineHosts> {
        match self {
            Out::Core(core) => &mut **core,
            Out::Peripheral(slot) => &mut **slot,
        }
    }
}

/// The machine's host family (`sim_periph::Host`): a register access gets the slot's [`MachineRegisterHost`], a
/// handler that may master the bus its [`MachineBusHost`]. The slot table holds `dyn Instance<MachineHosts>`.
pub(crate) struct MachineHosts;

impl Host for MachineHosts {
    type Register<'a> = MachineRegisterHost<'a>;
    type Bus<'a> = MachineBusHost<'a>;
}

/// The machine's host object: the bus topology, the shared state with the slot table, the core and guest
/// memory (a reborrow of the caller's, so a slot taken out here is out for every host made from this one, and
/// back in the caller's once this one ends). Slots whose handler runs are out of the table.
pub(crate) struct MachineHost<'h> {
    pub(crate) topo: &'h Topology,
    pub(crate) sh: &'h mut Shared,
    pub(crate) cx: Cx<'h>,
    /// The chains of the interconnects, which a master's access through its attached port walks; `None` while a walk
    /// has them, inside its steps and targets ([`MachineBusHost::access`]), and in the host of a pin store before a
    /// register read (`resolve_lazy`): in both only catch-ups master the bus (`catch-up-granted`).
    pub(crate) chains: Option<&'h mut Chains>,
}

impl<'h> MachineHost<'h> {
    /// The same host for a shorter time.
    fn reborrow(&mut self) -> MachineHost<'_> {
        MachineHost {
            topo: self.topo,
            sh: &mut *self.sh,
            cx: self.cx.reborrow(),
            chains: self.chains.as_deref_mut(),
        }
    }

    /// Slot `s`, between handlers.
    pub(crate) fn slot(&mut self, s: usize) -> &mut dyn Instance<MachineHosts> {
        slot_of(&mut self.cx.core, &mut self.sh.slots, s)
    }

    /// Takes slot `s` out of the table; `None` if it is out (its handler runs).
    fn take(&mut self, s: usize) -> Option<Out<'h>> {
        if s > 0 {
            return take_slot(self.sh, s).map(Out::Peripheral);
        }
        self.cx.core.take().map(Out::Core)
    }

    /// Puts slot `s` back into the table.
    #[expect(
        clippy::inline_always,
        reason = "s2_const_mmio callgrind: +477 k host instructions per iteration (+3 %) when LLVM keeps it out of \
                  `run` (it does since `run` has the cold catch-up call of deferred writers)"
    )]
    #[inline(always)]
    fn put(&mut self, s: usize, out: Out<'h>) {
        match out {
            Out::Core(core) => self.cx.core = Some(core),
            Out::Peripheral(slot) => self.sh.slots[s - 1] = Some(slot),
        }
    }

    /// Runs `f` as a handler of slot `s` at `t`, the slot taken out of the table meanwhile (the instance books
    /// the handler itself through the lent host: `touch` before it, `after` with its effects unless it was a pure
    /// read); a deferred writer catches up first. `f` says whether the handler could change the model (not a pure
    /// read): for the core that sets `Book::changed`. Only for a slot in the table: the machine starts handlers
    /// between handlers, and an access path refuses a slot that is out before (the window's register-policy
    /// layer, mmio.md "The generic path"). Not generic, so it is one code path for every caller.
    pub(crate) fn run(
        &mut self,
        (s, t): (usize, Instant),
        f: &mut dyn FnMut(&mut dyn Instance<MachineHosts>, &mut MachineEnv<'_, '_>) -> bool,
    ) {
        let mut out = self.lend((s, t));
        let handled = self.with_env((s, t), |env| f(out.slot(), env));
        self.give_back(s, out, handled);
    }

    /// Takes slot `s` out of the table for a handler at `t` ([`MachineHost::run`]); a deferred writer catches up
    /// first.
    #[inline]
    fn lend(&mut self, (s, t): (usize, Instant)) -> Out<'h> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-lent (handlers start between handlers, and an access refuses a \
                      slot that is out before)"
        )]
        let mut out = self.take(s).expect("a slot outside every handler");
        if self.sh.state.grants.defers(s) {
            self.catch_up_before(out.slot(), s, t);
        }
        out
    }

    /// Puts slot `s` back after its handler ([`MachineHost::lend`]); `handled`: the handler could change the model.
    #[inline]
    fn give_back(&mut self, s: usize, out: Out<'h>, handled: bool) {
        self.sh.state.book.changed |= handled && s == 0;
        self.put(s, out);
    }

    /// Before a handler at `t` of the deferred writer `slot` (slot `s`, taken out): it catches up to `t`
    /// (machine-description.md "Deferred writers"). Off the handler path of every other slot.
    #[cold]
    #[inline(never)]
    fn catch_up_before(&mut self, slot: &mut dyn Instance<MachineHosts>, s: usize, t: Instant) {
        self.catch_up_with(slot, (s, t), false);
    }

    /// Catches the deferred writer in slot `s` up to `at` (machine-description.md "Deferred writers") without a
    /// handler: it changes only memory and its private state, so nothing is booked.
    pub(crate) fn catch_up(&mut self, s: usize, at: Instant) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-lent (a writer catches up outside its own handlers: an access of \
                      its own beats does not reach its layer, and no handler of another slot runs inside one of it)"
        )]
        let mut out = self.take(s).expect("a writer outside its own handler");
        self.catch_up_with(out.slot(), (s, at), false);
        self.put(s, out);
    }

    /// The exact catch-up of the deferred writer in slot `s` at `t`, a handler of the slot (an instruction fetch of
    /// bytes it writes, or a tap on its bytes; machine-description.md "Deferred writers"): it uncovers its ranges, and
    /// its bus accesses are its beats into the bytes it was granted (`catch-up-granted`).
    pub(crate) fn exact_catch_up(&mut self, (s, t): (usize, Instant)) {
        let mut out = self.lend((s, t));
        self.catch_up_with(out.slot(), (s, t), true);
        self.give_back(s, out, true);
    }

    /// The catch-up of the deferred writer `slot` (slot `s`, taken out) to `t`, `exact` or light (`light-catch-up`):
    /// its bus accesses are its beats into its granted bytes (`catch-up-granted`).
    fn catch_up_with(
        &mut self,
        slot: &mut dyn Instance<MachineHosts>,
        (s, t): (usize, Instant),
        exact: bool,
    ) {
        let mut lent = MachineBusHost {
            host: self.reborrow(),
            slot: s,
            now: t,
            catching_up: true,
        };
        slot.catch_up(
            exact,
            &mut Env {
                now: t,
                host: &mut lent,
            },
        );
    }

    /// The handler-time host of slot `s` without the bus ([`MachineRegisterHost`]).
    #[inline]
    pub(crate) fn register(&mut self, s: usize) -> MachineRegisterHost<'_> {
        MachineRegisterHost {
            state: &mut self.sh.state,
            topo: self.topo,
            mem: &mut *self.cx.mem,
            slot: s,
        }
    }

    /// Runs `f` as a handler of slot `s` at `t`, between handlers (every slot is in the table).
    pub(crate) fn handle<R>(
        &mut self,
        st: (usize, Instant),
        f: impl FnOnce(&mut dyn Instance<MachineHosts>, &mut MachineEnv<'_, '_>) -> R,
    ) -> R {
        let mut out = self.lend(st);
        let r = self.with_env(st, |env| f(out.slot(), env));
        self.give_back(st.0, out, true);
        r
    }

    /// Runs `f` on slot `s` to store an input value at `t`, taken out as [`MachineHost::run`] takes it for a
    /// handler (a deferred writer catches up to `t` first, with the inputs it had); no handler of the model runs,
    /// and `f` hands its flips to the sink it gets. What `f` stored books itself: a changed field touches the slot
    /// (the commit of clocks of the instant takes it, and what reads the input goes red; one of the core asks for its
    /// `on_event` too, and touches the core only where it left clock work, `MachineHost::booked`), and an asked
    /// sampling renews its agenda entry. Whether the field changed.
    pub(crate) fn store(
        &mut self,
        st: (usize, Instant),
        mut f: impl FnMut(&mut dyn Instance<MachineHosts>, &mut dyn EntrySink) -> Delivered,
    ) -> bool {
        let mut stored = None;
        self.run(st, &mut |slot, env| {
            let d = f(slot, &mut *env.host);
            stored = Some((d, Left::after(st.0, slot, d)));
            false
        });
        stored.is_some_and(|(d, left)| self.booked(st.0, d, left))
    }

    /// Books what a store into slot `s` did (`left`: what the store left in the slot, [`Left::after`]): the agenda
    /// entry renewed after a sampling, a changed field touches the slot, an overflow wake counted. A changed field of
    /// the core (slot 0) sets `Book::changed`, so the core's `on_event` takes it at the core's position and joins the
    /// instant there (its lending touches the core). It touches the core too where the store left clock work: a
    /// changed clock reddens the core's `#[continuous]` anchors or its triggers, and the commit of clocks of the
    /// delivery instant continues them (timelines.md "One source per clock"), also where no `on_event` follows (a
    /// clock that changes while the core sleeps); a noted line leaves none, so it touches nothing. Whether the field
    /// changed.
    fn booked(&mut self, s: usize, delivered: Delivered, left: Left) -> bool {
        let book = &mut self.sh.state.book;
        if delivered.timer {
            book.agenda.set(s, left.key);
        }
        book.overflow_wakes += u64::from(delivered.woke);
        if delivered.changed && s == 0 {
            book.changed = true;
        }
        if delivered.changed && (s != 0 || left.clock_work) {
            book.touched.insert(s);
        }
        delivered.changed
    }

    /// Takes the source slot `from` of a wire out of the table beside the receiver, which is out already; `None`
    /// for a wire that ends at its own source.
    fn source(&mut self, from: usize, to: usize) -> Option<Out<'h>> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-lent (a wire delivers between handlers, so its source is in the \
                      table)"
        )]
        (from != to).then(|| {
            self.take(from)
                .expect("a wire's source outside every handler")
        })
    }

    /// Runs `f` with the `Env` of slot `s` at `t` (the machine books nothing; the instance's handler entries book
    /// themselves through it).
    #[expect(
        clippy::inline_always,
        reason = "callgrind, gate profile: -1.2 % Ir on s3_timer (1 984 928 to 1 960 933) and \
                  s3_multitimer (3 199 396 to 3 162 550) against LLVM's choice, which kept one out-of-line \
                  instance per closure type"
    )]
    #[inline(always)]
    pub(crate) fn with_env<R>(
        &mut self,
        (s, t): (usize, Instant),
        f: impl FnOnce(&mut MachineEnv<'_, '_>) -> R,
    ) -> R {
        let mut lent = MachineBusHost {
            host: self.reborrow(),
            slot: s,
            now: t,
            catching_up: false,
        };
        f(&mut Env {
            now: t,
            host: &mut lent,
        })
    }

    /// The access `req` (on the old access types) of the master port `on` an interconnect attaches, through a kept
    /// `bus` parameter, with the attributes `attrs`: a deferred writer's own beat into its granted bytes answers at
    /// the target ([`MachineHost::own_beat`]); every other access walks the chains of `on`, a step's latency adding
    /// none and a stall answering the bus error (`DV4-kept-bus-timing`); the taps see it behind its place or call. A
    /// catch-up (`catching_up`) makes only its own beats (`catch-up-granted`), and where the chains are out (`None`:
    /// inside a walk, or in the host of a pin store) only a catch-up masters the bus. Out of line: inlined, its frame
    /// costs every access of the CPU, which never takes it.
    #[inline(never)]
    fn issued(
        &mut self,
        on: MasterPort,
        (req, attrs): (&Request, NeutralAttrs),
        catching_up: bool,
    ) -> Response {
        let own = self.own_beat(on, req);
        if catching_up || own.is_some() {
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: catch-up-granted (a catch-up accesses only its granted bytes)"
            )]
            return own
                .expect("catch-up-granted: a catch-up accessed bytes its grants don't cover");
        }
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: catch-up-granted (where the chains are out, inside a walk or a pin \
                      store, only a catch-up masters the bus, and it makes only its own beats)"
        )]
        let chains = self.chains.take().expect(
            "catch-up-granted: an access where the chains are out that is no catch-up's own beat",
        );
        let (addr, size) = (req.addr(), req.size());
        let issued = sim_periph::access::Request::new(attrs.kind, addr, size, req.data, attrs);
        let issued = issued.issued_by(on);
        let walked = self.walk_on(chains, on, (&issued, req.at));
        self.chains = Some(chains);
        let response = kept_reply(walked.reply);
        tap_chained(self.topo, self.sh, (on, req), response);
        response
    }

    /// `issued`, an access at `at`, on the list of the master port `on` through `chains`, which this host lends to no
    /// one meanwhile, to its end at once ([`walk_through`]), on the parts of this host.
    fn walk_on(
        &mut self,
        chains: &mut Chains,
        on: MasterPort,
        (issued, at): (
            &sim_periph::access::Request<sim_periph::access::Neutral>,
            Instant,
        ),
    ) -> Walked {
        let topo = self.topo;
        let mut parts = MachineParts {
            host: self,
            parts: &topo.chains,
            now: at,
        };
        walk_through(chains, &mut parts, (on, issued))
    }

    /// The access `req` of the CPU on its core's master port `on`, which an interconnect attaches
    /// ([`Topology::core_port`]), through `chains`, which this host doesn't hold meanwhile: a walk of the port's chain
    /// with the core's attributes, to its end at once ([`walk_through`]: the fetch and the core's own sequences take
    /// no latency), with the timed answer of the latest latency's end. The place that served it teaches the CPU's
    /// page view ([`learn_place_page`]) and the image kind of a window's word ([`path::learn_place_kind`]), and the
    /// taps see the access behind it. Out of line: an access the place index serves never comes here.
    #[cold]
    #[inline(never)]
    pub(crate) fn cpu_issued(
        &mut self,
        chains: &mut Chains,
        on: MasterPort,
        req: &Request,
    ) -> Response {
        let issued = Issued::of(on, req);
        let neutral = issued.neutral();
        let walked = self.walk_on(chains, on, (&neutral, req.at));
        learn_place_page(self, chains, on, &neutral);
        let held = (&*chains, path::PlaceOf::Held);
        path::learn_place_kind(self, held, on, (&neutral, req.at));
        self.cpu_answered(&issued, &walked)
    }

    /// [`MachineHost::cpu_issued`] for a data access of a run: a step's latency pauses its walk, which the CPU
    /// keeps (`held.rs`).
    ///
    /// # Errors
    /// The paused walk, with the access as the CPU issued it.
    #[cold]
    #[inline(never)]
    pub(crate) fn cpu_run_issued(
        &mut self,
        chains: &mut Chains,
        on: MasterPort,
        req: &Request,
    ) -> Result<Response, CpuPause> {
        let issued = Issued::of(on, req);
        let neutral = issued.neutral();
        let topo = self.topo;
        let mut parts = MachineParts {
            host: self,
            parts: &topo.chains,
            now: req.at,
        };
        let went = access_chains_on(chains, &mut parts, on, &neutral);
        learn_place_page(self, chains, on, &neutral);
        let held = (&*chains, path::PlaceOf::Held);
        path::learn_place_kind(self, held, on, (&neutral, req.at));
        path::learn_shortcut(self, chains, on, &neutral);
        match went.into_reply() {
            Ok(reply) => Ok(self.cpu_answered(
                &issued,
                &Walked {
                    reply,
                    paused: None,
                },
            )),
            Err(walk) => Err(CpuPause { walk, issued }),
        }
    }

    /// The answer of the CPU's access `issued` that `walked`, which the taps see: its response, a timed answer with
    /// its completion.
    fn cpu_answered(&mut self, issued: &Issued, walked: &Walked) -> Response {
        let mut timing = None;
        let answer = sim_periph::__private::answer_reply(walked.reply, &mut timing);
        tap_chained(self.topo, self.sh, (issued.on, &issued.request()), answer);
        match walked.completion(timing) {
            Some(completion) => Err(track::put_timed(answer, completion)),
            None => answer,
        }
    }

    /// The answer to `req`, an access of the master port `on`, at its target, if it is a beat of a deferred writer
    /// into its own granted bytes (machine-description.md "Deferred writers"): every attached port of the writer
    /// leads them to the target through a list with no step, so the walk is the target's answer after its Reconcile
    /// step, which a writer's own beat passes. It needs no chains, so a catch-up inside a walk makes its beats.
    fn own_beat(&mut self, on: MasterPort, req: &Request) -> Option<Response> {
        if !self.sh.state.grants.writing() {
            return None;
        }
        let (topo, len) = (self.topo, req.size().bytes());
        let slot = MasterId::from(on).index();
        let lead = topo.chains.leads.plain_of(slot, req.addr(), len)?;
        let targeted = topo.chains.target(lead.target);
        let offset = req.addr().wrapping_sub(lead.base);
        let (owner, _) = self.sh.state.grants.writer_at(targeted.id(), offset, len)?;
        (owner.index() == slot)
            .then(|| kept_reply(path::answer(self, targeted, (&req.rebased(offset), 0))))
    }

    /// An access of the core's own bus (stacking, vectors): the places of the port the core's port rule names, its
    /// private port's for the core's private part ([`MachineHost::cpu_issued`]).
    ///
    /// # Errors
    /// The answer of the port's chain or the default slave's; [`BusError::Unmapped`] on a port no interconnect
    /// attaches.
    #[cold]
    #[inline(never)]
    fn core_bus_access(&mut self, req: &Request) -> Response {
        let on = self.topo.core_port(req.addr());
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: cpu-between-walks (the core runs a handler with its own bus only between \
                      walks: it is no part or target of a chain, so the host that lends it holds the chains)"
        )]
        let chains = (self.chains.take())
            .expect("cpu-between-walks: the core's own bus where the chains are out");
        let response = self.cpu_issued(chains, on, req);
        self.chains = Some(chains);
        response
    }

    /// The page test of the direct memory path (machine-description.md "Access path") for an access
    /// `req` of the core's own bus (stacking, vectors; memory-access.md "Three views of the one cache": the CPU page
    /// tables): its answer from the host bytes if generated code would make it on its fast path (`None`: a miss, the
    /// access takes the generic path). On a hit the generic path would answer the same: memory ignores attributes and
    /// time, and everything that answers differently or must see the access sets page bits.
    #[inline]
    fn fast(&mut self, (addr, size): (u32, Size), data: Option<u32>) -> Option<Response> {
        let mem = &mut *self.cx.mem;
        match data {
            None => mem.fast_load(addr, size).map(Ok),
            Some(v) => mem.fast_store(addr, size, v).then_some(Ok(0)),
        }
    }

    /// The per-master view for the access `req` of a bus master other than the CPU: guest memory answers it from
    /// the host bytes where the master keeps a guest-memory entry for the JIT page of its address (`None`: a miss,
    /// the generic path; also on a generic-path entry). On a hit the generic path would answer the same: the entry
    /// is the walk's `Host` answer for the whole page, held while no cell its walk read changed (a deferred
    /// writer's grant change flips it; the writer's own grants are not pending for its own beats), and memory
    /// ignores attributes and time.
    #[inline]
    fn mastered(
        &mut self,
        master: MasterId,
        (addr, size): (u32, Size),
        data: Option<u32>,
    ) -> Option<Response> {
        let page = addr >> PAGE_BITS;
        let last = addr.wrapping_add(size.bytes() - 1) >> PAGE_BITS;
        if last != page {
            return None;
        }
        let MasterPage::Host(e) = self.sh.state.book.cache.mastered(master, page) else {
            return None;
        };
        let addr = addr.wrapping_add(e.delta);
        Some(memory(&mut *self.cx.mem, addr, (size, data), e.writable))
    }

    /// Whether the per-master view knows nothing about the JIT page of `addr` of `master` (an access there learns
    /// its entry).
    #[inline]
    fn unknown(&self, master: MasterId, addr: u32) -> bool {
        let cache = &self.sh.state.book.cache;
        cache.mastered(master, addr >> PAGE_BITS) == MasterPage::Nothing
    }

    /// Learns the per-master entry for the JIT page of the address of `req` (after a miss of
    /// [`MachineHost::mastered`] where the view knows nothing about the page): a walk of a load and one of a store
    /// for the whole page (the entry answers both), through where the master's ports lead ([`chained_host`]); guest
    /// memory where both answer the same `Host`, otherwise the generic path ([`Cache::learned_mastered`]).
    #[cold]
    #[inline(never)]
    fn learn_mastered(&mut self, req: &Request) {
        let (master, page) = (req.attrs().master, req.addr() >> PAGE_BITS);
        let at = |data| Request::new(page << PAGE_BITS, Size::Word, data, req.at, req.attrs());
        let mut learn = Learn::new();
        let mut walked = std::mem::take(&mut self.sh.state.scratch.walked);
        let mut reads = std::mem::take(&mut self.sh.state.scratch.reads);
        walked.clear();
        reads.clear();
        let topo = self.topo;
        let mut walk = |data| chained_host(topo, self.sh, (&at(data), 1 << PAGE_BITS), &mut learn);
        let (load, store) = route_walk(&mut walked, || (walk(None), walk(Some(0))));
        self.sh.state.rows.close(&walked, &mut reads);
        self.sh.state.scratch.walked = walked;
        let host = load.filter(|_| store == load);
        // The walk reads the machine's own cells only (a lead without a step, [`chained_host`]: the grants and the
        // Watch), each of which lists readers, so the entry is kept wherever the walk lets it be.
        let cache = &mut self.sh.state.book.cache;
        if let Some(entry) = cache.learned_mastered((master, page), host, &learn) {
            register_walk(self.sh, &mut self.cx, &reads, entry);
        }
        self.sh.state.scratch.reads = reads;
    }

    /// The guest memory of the per-master entry of `master` for JIT page `page`, learned now if the view knows
    /// nothing about the page yet; `None` where the page takes the generic path (no walk on a generic-path entry).
    fn mastered_page(&mut self, master: MasterId, page: u32, at: Instant) -> Option<Mastered> {
        if self.unknown(master, page << PAGE_BITS) {
            let attrs = Attrs {
                master,
                ..Attrs::PRIVILEGED
            };
            let req = Request::new(page << PAGE_BITS, Size::Word, None, at, attrs);
            self.learn_mastered(&req);
        }
        match self.sh.state.book.cache.mastered(master, page) {
            MasterPage::Host(e) => Some(e),
            MasterPage::Generic | MasterPage::Nothing => None,
        }
    }

    /// The bulk copy of `len` bytes from `src` to `dst` (master addresses) as the accesses of bus master `master`
    /// (`Bus::copy`; dma-batch.md "Memory side"): made if the per-master view holds a guest-memory entry for every
    /// JIT page of both spans (the destination writable: no tap, no other deferred writer, no element on the
    /// path wants the accesses) and the bytes they reach do not overlap; `false` (nothing done) otherwise.
    /// Memory ignores attributes and time, so the bytes equal those of the accesses made one by one in any order.
    /// The destination is written through [`GuestMem::write`] per chunk: translated code over it is
    /// invalidated as the single writes would (dma-batch.md "Interaction with code-write detection").
    fn copy(&mut self, master: MasterId, (src, dst): (u32, u32), len: u32, at: Instant) -> bool {
        const PAGE: u32 = 1 << PAGE_BITS;
        let in_range = src.checked_add(len).is_some() && dst.checked_add(len).is_some();
        if len == 0 || !in_range {
            return false;
        }
        let (mut s, mut d, mut left) = (src, dst, len);
        self.sh.state.scratch.chunks.clear();
        while left > 0 {
            let Some(es) = self.mastered_page(master, s >> PAGE_BITS, at) else {
                return false;
            };
            let Some(ed) = self
                .mastered_page(master, d >> PAGE_BITS, at)
                .filter(|e| e.writable)
            else {
                return false;
            };
            let n = left
                .min(PAGE - (s & (PAGE - 1)))
                .min(PAGE - (d & (PAGE - 1)));
            let chunk = (s.wrapping_add(es.delta), d.wrapping_add(ed.delta), n);
            self.sh.state.scratch.chunks.push(chunk);
            (s, d, left) = (s + n, d + n, left - n);
        }
        let overlaps = |&(a, _, n): &(u32, u32, u32), &(_, b, m): &(u32, u32, u32)| {
            u64::from(a) < u64::from(b) + u64::from(m) && u64::from(b) < u64::from(a) + u64::from(n)
        };
        let Scratch { copy, chunks, .. } = &mut self.sh.state.scratch;
        if chunks.iter().any(|x| chunks.iter().any(|y| overlaps(x, y))) {
            return false;
        }
        let mem = &mut *self.cx.mem;
        chunks.iter().all(|&(from, to, n)| {
            let bytes = &mut copy[..n as usize];
            mem.read(from, bytes) && mem.write(to, bytes)
        })
    }

    /// The Reconcile step of a memory stack (memory-access.md "The walk") for the access `req` to the bytes of
    /// guest memory `target`: the deferred writer that covers one of them, unless the access is its own beat (its
    /// grants are not pending for itself), catches up to the access; an instruction fetch of bytes it writes makes
    /// it go exact (a handler: it uncovers its ranges, machine-description.md "Deferred writers").
    #[inline]
    pub(crate) fn reconcile(&mut self, target: TargetId, req: &Request) {
        if self.sh.state.grants.writing() {
            self.reconcile_writer(target, req);
        }
    }

    /// [`MachineHost::reconcile`] while a deferred writer covers bytes.
    #[cold]
    #[inline(never)]
    fn reconcile_writer(&mut self, target: TargetId, req: &Request) {
        let len = req.size().bytes();
        let Some((owner, written)) = self.sh.state.grants.writer_at(target, req.addr(), len) else {
            return;
        };
        let s = owner.index() as usize;
        if req.attrs().master.index() == owner.index() {
            return;
        }
        if written && req.attrs().kind == AccessKind::Fetch {
            self.exact_catch_up((s, req.at));
        } else {
            self.catch_up(s, req.at);
        }
    }

    /// Guest memory from guest address `base` as the target of a path (the JIT's buffer, lent to the machine):
    /// the access `req` at offset `req.addr`; a store is refused unless the memory is `writable` (flash).
    pub(crate) fn memory(&mut self, base: u32, req: &Request, writable: bool) -> Response {
        memory(
            &mut *self.cx.mem,
            base + req.addr(),
            (req.size(), req.data),
            writable,
        )
    }

    /// A model's window `w` as the target of a path, `policy` its register-policy layer: the access counts as an MMIO
    /// access (the slot's register host counts it, as on the routed path), and the layer answers, refuses or hands it
    /// to a handler of its slot (mmio.md "The generic path"), with the bits `hidden` (register position) hidden as
    /// well.
    pub(crate) fn window_end(
        &mut self,
        w: Window,
        (policy, hidden): (PolicyLayer, u32),
        req: &Request,
    ) -> Response {
        self.register(w.slot).count_mmio();
        policy.access(
            req,
            &mut WindowNext {
                host: self.reborrow(),
                w,
                at: req.at,
                hidden,
            },
        )
    }

    /// The access `req` to the register `at` of the window of `w`: a handler of its slot at the access time (the
    /// slot is in the table: the window's register-policy layer refused the access otherwise).
    fn dispatch(&mut self, w: Window, req: &Request, at: Access) -> Response {
        let access = Mmio::new(req.addr(), req.size(), req.at).with(req.attrs());
        if req.data.is_none() && self.sh.pins.has_lazy(w.slot) {
            crate::pins::resolve_lazy(self, w.slot, req.at);
        }
        let mut r = Ok(0);
        self.run((w.slot, req.at), &mut |slot, env| match req.data {
            None => {
                let read = slot.read(at, access, env);
                r = read.value;
                read.handled
            }
            Some(v) => {
                r = slot.write(at, access, v, env).map(|()| 0);
                true
            }
        });
        r
    }
}

/// Behind the register-policy layer of window `w` (mmio.md "The generic path"): the window's model in its slot,
/// reached without a panic while it is out (its own handler runs), and the machine's warning log, where the
/// layer's warnings go at once with the access time `at` and the window's slot.
struct WindowNext<'h> {
    host: MachineHost<'h>,
    w: Window,
    at: Instant,
    /// The bits the chain's access rules hide (register position): a verdict that hides bits decides the access, and
    /// with none hidden the window's own rules run (`sim_periph::__private::access_hiding`).
    hidden: u32,
}

impl WindowNext<'_> {
    /// The window's slot, `None` while it is out.
    fn slot(&self) -> Option<&dyn Instance<MachineHosts>> {
        slot_in(
            self.host.cx.core.as_deref(),
            &self.host.sh.slots,
            self.w.slot,
        )
    }
}

impl PolicyNext for WindowNext<'_> {
    fn present(&self) -> bool {
        self.slot().is_some()
    }

    fn check(&self, at: Option<Access>, attrs: Attrs, write: bool) -> Result<(), BusError> {
        self.slot().map_or(Err(BusError::Denied), |slot| {
            slot.access_check(at, attrs, write)
        })
    }

    fn access(&mut self, at: Access, req: &Request) -> Response {
        self.host.dispatch(
            self.w,
            req,
            sim_periph::__private::access_hiding(at, self.hidden),
        )
    }

    fn warn(&mut self, warning: Warning) {
        let slot = crate::slot_id(self.w.slot);
        self.host.sh.warnings.push(Warned {
            time: self.at,
            slot,
            warning,
        });
    }
}

/// The `Env` a handler of a slot gets: its time and the lent [`MachineBusHost`].
pub(crate) type MachineEnv<'e, 'h> = Env<'e, MachineBusHost<'h>>;

/// The host object lent to the handler of slot `s` at `now` (`sim_periph::BusHost`): its bus accesses are those
/// of bus master `s` at `now`; everything else it forwards to the slot's [`MachineRegisterHost`], built per call.
pub(crate) struct MachineBusHost<'h> {
    host: MachineHost<'h>,
    slot: usize,
    now: Instant,
    /// The slot's handler is a catch-up of a deferred writer (`MachineHost::catch_up_with`).
    catching_up: bool,
}

impl MachineBusHost<'_> {
    /// The handler-time host of the slot without the bus.
    #[inline]
    fn register(&mut self) -> MachineRegisterHost<'_> {
        self.host.register(self.slot)
    }

    /// The access `access` (a write of `data`, if any) of the slot's master port with the index `port`, at the
    /// access's instant (`access.now`; a catch-up of a deferred writer makes its beats at their earlier instants) and
    /// never after the handler's time. The master access entry of the direct memory path (machine-description.md
    /// "Access path"): the core's own accesses to plain memory that the page test of generated code lets through, and
    /// another master's accesses to a page it keeps a guest-memory entry for (memory-access.md "Three views of the one
    /// cache"; a deferred writer's own beats into its granted bytes among them), answer from the host bytes. Every
    /// other access of a port an interconnect attaches takes its chains ([`MachineHost::issued`]), an access on a
    /// port no interconnect attaches, an index the model doesn't declare among them, answers [`BusError::Unmapped`]
    /// (`DV4-bus-port-untyped`). After it, another master learns the entry of the page of the address
    /// where the view knows nothing about it (a generic-path entry learns nothing). The core's access takes the
    /// places of the port its port rule names, which teach the page view ([`MachineHost::core_bus_access`]). In
    /// `on_event` `mem` is the engine; in a helper of a run it is the run's, whose page-bit change ends the block.
    fn access(&mut self, port: usize, access: MasterAccess, data: Option<u32>) -> Response {
        let master = MasterId::with_port(crate::slot_id(self.slot).index(), port);
        if !is_cpu(master) {
            return self.master_access(master, access, data);
        }
        let (addr, size) = (access.addr.get(), access.size);
        let host = &mut self.host;
        if let Some(r) = host.fast((addr, size), data) {
            return r;
        }
        let req = Request::new(
            addr,
            size,
            data,
            access.now.min(self.now),
            attrs(master, access.attrs),
        );
        kept_timing(host.core_bus_access(&req))
    }

    /// [`MachineBusHost::access`] of a master other than the core: `master`, one of the slot's master ports.
    fn master_access(
        &mut self,
        master: MasterId,
        access: MasterAccess,
        data: Option<u32>,
    ) -> Response {
        let (addr, size) = (access.addr.get(), access.size);
        let host = &mut self.host;
        let on = MasterPort::from(master);
        // A port no interconnect attaches, among them an index the model doesn't declare (`DV4-bus-port-untyped`),
        // reaches nothing.
        if !host.topo.chains.leads.attached(on) {
            return Err(BusError::Unmapped);
        }
        if let Some(r) = host.mastered(master, (addr, size), data) {
            return r;
        }
        let req = Request::new(
            addr,
            size,
            data,
            access.now.min(self.now),
            attrs(master, access.attrs),
        );
        // A model's own access is never the debugger's: a claimed debug attribute goes, as on every master's path.
        let attrs = NeutralAttrs {
            debug: false,
            ..access.attrs
        };
        let r = host.issued(on, (&req, attrs), self.catching_up);
        if host.unknown(master, addr) {
            host.learn_mastered(&req);
        }
        r
    }
}

/// The old access types' attributes of an access of `master` with the attributes `attrs`, not a debugger's.
fn attrs(master: MasterId, attrs: NeutralAttrs) -> Attrs {
    let NeutralAttrs {
        privilege,
        security,
        kind,
        ..
    } = attrs;
    Attrs {
        privilege,
        security,
        debug: false,
        master,
        kind,
    }
}

/// The answer of a model's access as a bus master (a kept `bus` parameter) or of the core's own sequences, for its
/// timed `response`: it completes inside the action that issued it, so a latency isn't added, and a stall, which
/// can't hold an action inside its own call, answers the bus error (`DV4-kept-bus-timing`, `DV4-core-sequences`).
pub(crate) fn kept_timing(response: Response) -> Response {
    match sim_periph::__private::completion(response) {
        (_, Some(Completion::Repeat(_))) => Err(BusError::Denied),
        (answer, Some(Completion::At(_)) | None) => answer,
    }
}

/// [`kept_timing`] of a chain's `reply` to an access through a kept `bus` parameter: its answer at once, a stall the
/// bus error (`DV4-kept-bus-timing`).
fn kept_reply(reply: Reply<u32, BusError>) -> Response {
    let mut timing = None;
    let answer = sim_periph::__private::answer_reply(reply, &mut timing);
    match timing {
        Some(Completion::Repeat(_)) => Err(BusError::Denied),
        Some(Completion::At(_)) | None => answer,
    }
}

/// The per-master view's answer for the `len` bytes of `req` of a master other than the CPU
/// ([`MachineHost::learn_mastered`]): guest memory from its host bytes where every attached port of the master leads
/// them to the same memory target through a list with no step ([`Leads::plain_of`](crate::path::Leads::plain_of)) and the walk there passes (no
/// other deferred writer's grant pending, no tap that wants the access); `None`, the generic path, otherwise. What
/// the answer holds for goes into `learn`, in the master's addresses.
fn chained_host(
    topo: &Topology,
    sh: &Shared,
    (req, len): (&Request, u32),
    learn: &mut Learn,
) -> Option<(u32, bool)> {
    let master = req.attrs().master;
    let lead = topo
        .chains
        .leads
        .plain_of(master.index(), req.addr(), len)?;
    let Targeted::Memory { base, writable } = topo.chains.target(lead.target) else {
        return None;
    };
    let offset = req.addr().wrapping_sub(lead.base);
    let span = Span {
        target: TargetId::Memory(base),
        offsets: u64::from(offset)..u64::from(offset) + u64::from(len),
    };
    let by = (master, req.data.is_some());
    memory_walk(&sh.state.grants, &sh.state.watch, by, &span, learn);
    let (start, size) = lead.output;
    let first = start.wrapping_sub(lead.base);
    learn.hold(first..first + size);
    learn.shift(lead.base);
    let delta = base.wrapping_sub(lead.base);
    learn.passes().then_some((delta, writable))
}

impl EntrySink for MachineBusHost<'_> {
    fn flip(&mut self, entries: &EntryReaders) {
        self.register().flip(entries);
    }
}

impl RegisterHost for MachineBusHost<'_> {
    fn order(&mut self) -> &mut u64 {
        &mut self.host.sh.state.timing.order
    }

    fn defer(&mut self, covered: &[Covered], granted: &mut [bool]) {
        self.register().defer(covered, granted);
    }

    #[inline]
    fn touch(&mut self, slot: SlotId, now: Instant) {
        self.register().touch(slot, now);
    }

    #[inline]
    fn after(&mut self, slot: SlotId, effects: HandlerEffects) {
        self.register().after(slot, effects);
    }

    fn attempt_reads(&mut self, reads: &[sim_types::track::Read]) {
        self.register().attempt_reads(reads);
    }
}

impl BusHost for MachineBusHost<'_> {
    #[inline]
    fn bus(&mut self) -> &mut dyn Bus {
        self
    }

    fn batch(&self) -> bool {
        !self.host.topo.per_beat
    }
}

impl Bus for MachineBusHost<'_> {
    fn read(&mut self, port: usize, access: MasterAccess) -> Result<u32, BusError> {
        self.access(port, access, None)
    }

    fn write(&mut self, port: usize, access: MasterAccess, value: u32) -> Result<(), BusError> {
        self.access(port, access, Some(value)).map(|_| ())
    }

    fn copy(&mut self, port: usize, (src, dst): (Addr, Addr), len: u32, at: Instant) -> bool {
        let master = MasterId::with_port(crate::slot_id(self.slot).index(), port);
        let on = MasterPort::from(master);
        !is_cpu(master)
            && self.host.topo.chains.leads.attached(on)
            && self
                .host
                .copy(master, (src.get(), dst.get()), len, at.min(self.now))
    }
}

/// The handler-time host of slot `slot` without the bus (`sim_periph::RegisterHost`, mmio.md "Concepts"): the
/// order counter, the deferral grants of a deferred writer, the
/// MMIO count of an access to its window and the booking of its handlers. The one copy of these operations;
/// [`MachineBusHost`] and the generic path's window forward to it.
pub(crate) struct MachineRegisterHost<'r> {
    pub(crate) state: &'r mut State,
    pub(crate) topo: &'r Topology,
    pub(crate) mem: &'r mut dyn GuestMem,
    pub(crate) slot: usize,
}

impl MachineRegisterHost<'_> {
    /// An access to the slot's window counts as an MMIO access (`Counter::Mmio` of the recorder, whoever answers it;
    /// a branch on whether the recorder counts, the generic path being behind `dyn`).
    #[inline]
    fn count_mmio(&mut self) {
        self.state.counts.count(Counter::Mmio, 1);
    }

    /// The bytes range `c` of the writer in slot `owner` reaches if it may cover them ([`RegisterHost::defer`]):
    /// through where its ports lead ([`MachineRegisterHost::led`]).
    fn admits(&self, owner: SlotId, c: &Covered) -> Option<Span> {
        let range = c.range();
        let len = range.end.checked_sub(range.start).filter(|&len| len > 0)?;
        let (span, (writable, code)) = self.led(owner, (range.start, len), c.writes())?;
        // The writer's own walk of the bytes (memory-access.md "The walk"): no other writer's
        // Reconcile step pending, no Observe step (the Watch) that wants its beats.
        let master = MasterId::new(owner.index());
        let free = memory_walk(
            &self.state.grants,
            &self.state.watch,
            (master, c.writes()),
            &span,
            &mut Learn::new(),
        );
        (writable && free && !code).then_some(span)
    }

    /// The span of the `len` bytes from `addr` the writer in slot `owner` reaches: every attached port leads
    /// the bytes to the same target through a list with no step ([`Leads::plain_of`](crate::path::Leads::plain_of)), memory never behind
    /// middleware, so a grant is never decided again when a step's state changes. The target is guest memory, or a
    /// window whose part's description accepts deferred writes (a routed test memory, RAM that holds no code); a
    /// `#[model]` model's window is never granted.
    fn led(&self, owner: SlotId, (addr, len): (u32, u32), writes: bool) -> Option<Grantable> {
        let chains = &self.topo.chains;
        let lead = chains.leads.plain_of(owner.index(), addr, len)?;
        let offset = addr.wrapping_sub(lead.base);
        let (target, allowed) = match chains.target(lead.target) {
            Targeted::Memory { base, writable } => (
                TargetId::Memory(base),
                (
                    writable || !writes,
                    writes && self.mem.has_code(base + offset, len),
                ),
            ),
            Targeted::Window {
                window,
                deferred: true,
                ..
            } => (TargetId::Window(window.slot), (true, false)),
            Targeted::Window { .. } => return None,
        };
        let offsets = u64::from(offset)..u64::from(offset) + u64::from(len);
        Some((Span { target, offsets }, allowed))
    }
}

/// The span a writer may cover, with whether a write of it is allowed and whether one would meet translated code.
type Grantable = (Span, (bool, bool));

/// The machine's register host flips in the engine cache at once (`mem` is told of the pages that turn slow).
impl EntrySink for MachineRegisterHost<'_> {
    fn flip(&mut self, entries: &EntryReaders) {
        self.state.book.cache.flip(entries, &mut *self.mem);
    }
}

impl RegisterHost for MachineRegisterHost<'_> {
    fn order(&mut self) -> &mut u64 {
        &mut self.state.timing.order
    }

    /// Grants or refuses each range `covered[i]` the deferred writer in the slot asks to cover (`granted[i]`) and
    /// records the bytes of the granted ones (machine-description.md "Deferred writers"). A range is granted if
    /// deferral is on, its bytes are guest memory in one piece as the writer reaches it (RAM for a destination), or a
    /// window whose part accepts deferred writes, with no middleware in front of them on any port of the writer an
    /// interconnect attaches (else through its table), no other writer covers one of them (the first one keeps them)
    /// and, for a destination, no JIT page holding one of them holds translated code (a write there must reach the
    /// code at its instant); its own walk of them passes (`memory_walk`: no Observe step wants its beats, so they are
    /// seen in the order of their instants). A change of the grants changes the writer's grant cell, which flips the
    /// entries whose walks read it.
    fn defer(&mut self, covered: &[Covered], granted: &mut [bool]) {
        let id = crate::slot_id(self.slot);
        let mut spans = std::mem::take(&mut self.state.scratch.granted);
        spans.clear();
        for (c, g) in covered.iter().zip(granted.iter_mut()) {
            let span = self.admits(id, c);
            *g = span.is_some();
            spans.extend(span.map(|s| (s, c.writes())));
        }
        let changed = self.state.grants.cover(id, spans.drain(..));
        self.state.scratch.granted = spans;
        if changed {
            // The grants decide the Reconcile step of every memory entry, whose walk read them: a grant change flips
            // the entries (memory-access.md "Invalidation"), its pages turn slow and learn their view again.
            let Book { cache, cells, .. } = &mut self.state.book;
            let mem = &mut *self.mem;
            cells.set(MachineCell::Grant(self.slot), &mut Flips { cache, mem });
        }
    }

    /// Before a handler of a slot at `now` (a pure read included): the time of the last handler.
    #[inline]
    fn touch(&mut self, _: SlotId, now: Instant) {
        self.state.book.handled_at = Some(now);
    }

    /// The reads of a timed attempt replace the hold buffer's ([`crate::system::Scratch::hold`]).
    fn attempt_reads(&mut self, reads: &[sim_types::track::Read]) {
        self.state.scratch.hold(reads);
    }

    /// After a handler of slot `slot` that can have changed it: the slot is touched; notes outputs, reschedules it
    /// (its queue holds every timer of the slot, those in cycles of a clock too), and the agenda's wake time follows
    /// ([`Agenda::set`] lowers it to each key, [`Agenda::wake_now`] to `ZERO` for outputs).
    fn after(&mut self, slot: SlotId, effects: HandlerEffects) {
        let s = slot.index() as usize;
        let Book {
            agenda,
            touched,
            outputs,
            ..
        } = &mut self.state.book;
        touched.insert(s);
        *outputs |= effects.outputs;
        agenda.set(s, effects.timer);
        if effects.outputs {
            agenda.wake_now();
        }
    }
}

/// The core's own bus accesses (`on_event`: exception stacking and unstacking, vector fetches) as accesses of
/// the core's slot as bus master at `now`, with the privilege the core gives each (the stacked context's for
/// stacking, privileged for vector fetches: the core's business, DDI0553). Device memory changes nothing for
/// these aligned word accesses (only unaligned ones fault, [DDI0553 rB.z §E2.1.419 p.2087-2088]), so a window
/// answers them like any access; a refused one is a bus fault.
pub(crate) struct CoreAccesses<'b> {
    pub(crate) bus: &'b mut dyn Bus,
    pub(crate) now: Instant,
}

impl CoreAccesses<'_> {
    /// The core's access `access` as its master's: its attributes without the master, which the machine sets.
    const fn master(&self, access: CoreAccess) -> MasterAccess {
        MasterAccess {
            addr: access.addr,
            size: access.size,
            now: self.now,
            attrs: access.attrs.without_master(),
        }
    }
}

/// The port index the core's own accesses name: an access of the CPU takes the port its port rule names
/// ([`MachineHost::core_bus_access`]), so the index names none.
const CORE_PORT: usize = 0;

#[expect(
    clippy::map_err_ignore,
    reason = "a core's BusFault names the address and kind of its own access; the bus error's cause adds \
              nothing it can carry"
)]
impl CoreBus for CoreAccesses<'_> {
    fn read(&mut self, access: CoreAccess) -> Result<u32, BusFault> {
        self.bus
            .read(CORE_PORT, self.master(access))
            .map_err(|_| BusFault {
                addr: access.addr,
                kind: access.attrs.kind.into(),
            })
    }

    fn write(&mut self, access: CoreAccess, v: u32) -> Result<(), BusFault> {
        self.bus
            .write(CORE_PORT, self.master(access), v)
            .map_err(|_| BusFault {
                addr: access.addr,
                kind: access.attrs.kind.into(),
            })
    }
}

/// What the global event queue holds: one entry per source (a slot's timeline triggers and timeline outputs, a
/// probe's wakeup), the source's earliest `(time, order)` key; the earliest entry is kept and recomputed
/// only when it changes (one comparison per update otherwise). It also keeps the wake time of the current run
/// (mmio.md "Block end"): the earliest instant any [`Agenda::set`] made something due at, so no writer can set a
/// key without lowering it.
pub(crate) struct Agenda {
    keys: Vec<Option<(Instant, u64)>>,
    min: Option<usize>,
    stale: bool,
    /// The lowest time any `set` since [`Agenda::begin_run`] gave a key, `ZERO` after [`Agenda::wake_now`];
    /// `MAX` when nothing was made due. A routed access ends the block iff it is before the run's deadline.
    wake: Instant,
}

impl Agenda {
    /// `sources` sources, none scheduled.
    pub(crate) fn new(sources: usize) -> Self {
        Self {
            keys: vec![None; sources],
            min: None,
            stale: false,
            wake: Instant::MAX,
        }
    }

    /// A run starts: nothing is made due yet.
    pub(crate) fn begin_run(&mut self) {
        self.wake = Instant::MAX;
    }

    /// The earliest instant something was made due at since the run started ([`Agenda::set`] keys,
    /// [`Agenda::wake_now`]); `MAX` if nothing.
    pub(crate) const fn wake(&self) -> Instant {
        self.wake
    }

    /// Something is due at once (a handler produced output values): the wake time is `ZERO`.
    pub(crate) fn wake_now(&mut self) {
        self.wake = Instant::ZERO;
    }

    /// Source `i` is next due at `key` (`None`: nothing scheduled); an unchanged key changes nothing but still
    /// lowers the wake time to a `Some` key's time.
    pub(crate) fn set(&mut self, i: usize, key: Option<(Instant, u64)>) {
        if let Some((t, _)) = key {
            self.wake = self.wake.min(t);
        }
        if self.keys[i] == key {
            return;
        }
        self.keys[i] = key;
        let earlier = |m: usize| key.is_some() && key < self.keys[m];
        match self.min {
            _ if self.stale => {}
            Some(m) if m == i => self.stale = true,
            Some(m) if earlier(m) => self.min = Some(i),
            Some(_) => {}
            None => self.min = key.map(|_| i),
        }
    }

    /// Whether an entry is due at or before `now` (a snapshot is refused then; pure, unlike [`Agenda::next`]).
    pub(crate) fn due_by(&self, now: Instant) -> bool {
        self.keys.iter().flatten().any(|&(t, _)| t <= now)
    }

    /// The earliest time an entry of the first `sources` sources is due at (pure, unlike [`Agenda::next`]).
    pub(crate) fn earliest_of(&self, sources: usize) -> Option<Instant> {
        self.keys[..sources].iter().flatten().map(|&(t, _)| t).min()
    }

    /// The earliest entry: its time and source.
    pub(crate) fn next(&mut self) -> Option<(Instant, usize)> {
        if std::mem::take(&mut self.stale) {
            self.min = (0..self.keys.len())
                .filter_map(|i| self.keys[i].map(|k| (k, i)))
                .min()
                .map(|(_, i)| i);
        }
        self.min.and_then(|i| self.keys[i].map(|(t, _)| (t, i)))
    }
}

/// What a store left in the slot it went into, read before the slot goes back ([`MachineHost::booked`]).
#[derive(Clone, Copy, Debug, Default)]
struct Left {
    /// The slot's next timer, read after an asked sampling.
    key: Option<(Instant, u64)>,
    /// The core (slot 0) has clock work after a changed field ([`Instance::has_clock_work`]).
    clock_work: bool,
}

impl Left {
    /// What the store `delivered` left in `slot`, slot `s`.
    fn after(s: usize, slot: &mut dyn Instance<MachineHosts>, delivered: Delivered) -> Self {
        Self {
            key: delivered.timer.then(|| slot.next_timer()).flatten(),
            clock_work: s == 0 && delivered.changed && slot.has_clock_work(),
        }
    }
}

/// The machine's side of a `#[model]` wire's delivery: the receiver is lent as for a store or a handler, the source
/// taken out beside it, and the store booked as [`MachineHost::store`] books it. The step is the delivery's one `dyn`
/// call.
impl MachineHost<'_> {
    /// Hands the committed value of the source slot of `ends` (source, receiver) to the receiver at `now` through
    /// `step`, as a delivery of a commit: no handler runs.
    pub(crate) fn wire_store(
        &mut self,
        (from, to): (usize, usize),
        now: Instant,
        step: &dyn WireStep,
    ) {
        let st = (to, now);
        let mut out = self.lend(st);
        let mut source = self.source(from, to);
        let (delivered, left) = self.with_env(st, |env| {
            let receiver = out.slot();
            let from = source.as_mut().map(|s| &*s.slot() as &dyn Any);
            let d = step.store((from, receiver as &mut dyn Any), now, &mut *env.host);
            (d, Left::after(to, receiver, d))
        });
        if let Some(source) = source {
            self.put(from, source);
        }
        self.give_back(to, out, false);
        self.booked(to, delivered, left);
    }

    /// The receiver of `ends` joins its source's value at `now` through `step`, as a handler (the start, a reset;
    /// ports.md "Joining").
    pub(crate) fn wire_join(
        &mut self,
        (from, to): (usize, usize),
        now: Instant,
        step: &dyn WireStep,
    ) {
        let st = (to, now);
        let mut out = self.lend(st);
        let mut source = self.source(from, to);
        self.with_env(st, |env| {
            let from = source.as_mut().map(|s| &*s.slot() as &dyn Any);
            let env = &mut Env {
                now,
                host: &mut Lent(&mut *env.host),
            };
            step.join((from, out.slot() as &mut dyn Any), env);
        });
        if let Some(source) = source {
            self.put(from, source);
        }
        self.give_back(to, out, true);
    }
}

#[cfg(test)]
#[path = "direct_tests.rs"]
mod direct_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::Counts;
    use crate::test_clocks::{driven, from_zero};
    use crate::warnings::{DEFAULT_LIMIT, WarningLog};
    use sim_periph::{EntryIndex, Freq};
    use sim_types::BusFaultKind;

    /// A bus that records the accesses it gets and refuses every one.
    #[derive(Default)]
    struct Refusing(Vec<MasterAccess>);

    impl Bus for Refusing {
        fn read(&mut self, _: usize, access: MasterAccess) -> Result<u32, BusError> {
            self.0.push(access);
            Err(BusError::Denied)
        }

        fn write(&mut self, _: usize, access: MasterAccess, _: u32) -> Result<(), BusError> {
            self.0.push(access);
            Err(BusError::Denied)
        }
    }

    #[test]
    fn the_cores_own_accesses_carry_their_kind_to_the_bus_and_into_the_fault() {
        let mut bus = Refusing::default();
        let mut core = CoreAccesses {
            bus: &mut bus,
            now: Instant::from_ps(7),
        };
        let access = |kind| CoreAccess {
            addr: Addr::new(0x2000_0000),
            size: Size::Word,
            attrs: Attrs {
                kind,
                ..Attrs::software(false)
            },
        };
        let stack = core.write(access(AccessKind::Stack), 1);
        let vector = core.read(access(AccessKind::VectorFetch));
        let fault = |kind| BusFault {
            addr: Addr::new(0x2000_0000),
            kind,
        };
        assert_eq!(
            (stack, vector),
            (
                Err(fault(BusFaultKind::Stack)),
                Err(fault(BusFaultKind::VectorFetch))
            )
        );
        let seen: Vec<_> = bus.0.iter().map(|a| (a.attrs.kind, a.now)).collect();
        assert_eq!(
            seen,
            [
                (AccessKind::Stack, Instant::from_ps(7)),
                (AccessKind::VectorFetch, Instant::from_ps(7))
            ]
        );
    }

    #[test]
    fn every_agenda_set_with_a_key_lowers_the_wake_time_and_a_run_start_resets_it() {
        let at = |ps: u64| Some((Instant::from_ps(ps), 0));
        let mut a = Agenda::new(3);
        assert_eq!(a.wake(), Instant::MAX, "nothing made due");
        a.set(0, at(30));
        assert_eq!(a.wake(), Instant::from_ps(30));
        a.set(1, at(50));
        assert_eq!(a.wake(), Instant::from_ps(30), "never raised");
        a.set(2, at(10));
        assert_eq!(a.wake(), Instant::from_ps(10), "any source lowers it");
        a.set(2, None);
        assert_eq!(a.wake(), Instant::from_ps(10), "a cancel does not raise it");
        a.begin_run();
        assert_eq!(a.wake(), Instant::MAX, "reset at the run start");
        a.set(1, at(50));
        assert_eq!(
            a.wake(),
            Instant::from_ps(50),
            "an unchanged key still counts"
        );
        a.wake_now();
        assert_eq!(a.wake(), Instant::ZERO, "outputs: due at once");
        a.set(0, None);
        a.begin_run();
        assert_eq!(a.wake(), Instant::MAX);
    }

    #[test]
    fn the_earliest_entry_of_the_first_sources_leaves_the_later_sources_out() {
        let at = |ps: u64| Some((Instant::from_ps(ps), 0));
        let mut a = Agenda::new(3);
        assert_eq!(a.earliest_of(2), None, "nothing scheduled");
        a.set(2, at(5));
        assert_eq!(a.earliest_of(2), None, "source 2 is not among them");
        a.set(1, at(40));
        a.set(0, at(30));
        assert_eq!(a.earliest_of(2), Some(Instant::from_ps(30)));
        assert_eq!(a.earliest_of(3), Some(Instant::from_ps(5)));
    }

    #[test]
    fn the_agenda_keeps_the_earliest_entry() {
        let at = |ps: u64, order: u64| Some((Instant::from_ps(ps), order));
        let mut a = Agenda::new(3);
        assert_eq!(a.next(), None);
        a.set(1, at(20, 0));
        a.set(2, at(10, 1));
        a.set(0, at(30, 2));
        assert_eq!(a.next(), Some((Instant::from_ps(10), 2)));
        a.set(2, None);
        assert_eq!(
            a.next(),
            Some((Instant::from_ps(20), 1)),
            "the earliest left"
        );
        a.set(2, at(20, 3));
        a.set(2, at(20, 3));
        assert_eq!(
            a.next(),
            Some((Instant::from_ps(20), 1)),
            "equal times by order"
        );
        a.set(1, None);
        a.set(0, at(5, 4));
        assert_eq!(
            a.next(),
            Some((Instant::from_ps(5), 0)),
            "a change while the earliest is recomputed"
        );
        a.set(2, None);
        a.set(0, None);
        assert_eq!(a.next(), None);
    }

    /// The register list of a [`Plain`]: one plain register, `DATA`, whose reads are pure.
    macro_rules! plain_regs {
        (@model { $($args:tt)* } { $($module:tt)* }) => {
            ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
                DATA @ 0x0 reset 0x0 { V @ 0:8 rw; }
            } }
        };
    }

    /// A model whose window is plain storage.
    #[sim_regs_macro::model(regs = plain_regs)]
    pub mod plain {
        /// The description of the plain window.
        pub struct Plain {}

        struct Model {}
    }

    pub(super) use plain::Plain;

    /// The model of a [`Plain`].
    pub(super) type PlainModel = <Plain as sim_periph::model::Description>::Model;

    /// Eight bytes of guest RAM at `RAM`.
    pub(super) struct TestMemory(pub(super) [u8; 8]);

    pub(super) const RAM: u32 = 0x2000_0000;

    impl GuestMem for TestMemory {
        fn read(&self, addr: u32, buf: &mut [u8]) -> bool {
            let at = (addr - RAM) as usize;
            buf.copy_from_slice(&self.0[at..at + buf.len()]);
            true
        }

        fn write(&mut self, addr: u32, data: &[u8]) -> bool {
            let at = (addr - RAM) as usize;
            self.0[at..at + data.len()].copy_from_slice(data);
            true
        }
    }

    /// Guest memory without a code cache has no view of a table key and no translated code: a switch, an eviction
    /// and a page's machine bits leave its bytes as they are, and no byte holds code.
    #[test]
    fn a_memory_without_a_code_cache_has_no_views() {
        let mut memory = TestMemory([7; 8]);
        assert!(memory.write(RAM + 4, &[1, 2, 3, 4]));
        memory.switch_table(TableKey::from(1));
        memory.evict_table(TableKey::UNSELECTED);
        memory.set_page_bits(RAM >> PAGE_BITS, PageBits::SlowAccess);
        let mut bytes = [0; 8];
        assert!(memory.read(RAM, &mut bytes));
        assert_eq!(bytes, [7, 7, 7, 7, 1, 2, 3, 4]);
        assert!(!memory.has_code(RAM, 8), "no code");
    }

    /// The topology (no chains) and shared state of a machine with the core's slot and the [`Plain`] model in
    /// slot 1, no clock nets; the core's port rule a test core's ([`crate::builder::test_port_rule`]).
    pub(super) fn plain_machine() -> (Topology, Shared) {
        let topo = Topology::new(crate::builder::test_port_rule);
        let mut slot = sim_periph::instance_of::<PlainModel, MachineHosts>(
            sim_types::track::Row::try_from(1).unwrap(),
            sim_periph::model::Description::create(&Plain::default()),
        );
        let mut rows = crate::cells::Rows::default();
        rows.place(sim_types::track::Row::try_from(1).unwrap(), &mut *slot);
        let sh = Shared {
            state: State {
                timing: Timing {
                    now: Instant::ZERO,
                    order: 0,
                    cpu: CpuClock::new((0, 0)),
                },
                book: {
                    let mut book = Book::new(Agenda::new(2), 2);
                    book.cache.counts = Counts::counting();
                    book
                },
                counts: Counts::counting(),
                grants: crate::grants::Grants::default(),
                watch: crate::watch::Watch::default(),
                scratch: crate::system::Scratch::new(),
                rows,
            },
            slots: vec![Some(slot)],
            warnings: WarningLog::new(DEFAULT_LIMIT),
            pins: crate::pins::Pins::default(),
        };
        (topo, sh)
    }

    /// [`plain_machine`] with the recorder's counts on.
    fn counting_machine() -> (Topology, Shared) {
        let (topo, mut sh) = plain_machine();
        sh.state.book.cache.counts = Counts::counting();
        (topo, sh)
    }

    fn mhz(n: u64) -> Option<Freq> {
        sim_periph::Freq::hz(n * 1_000_000).ok()
    }

    /// `tenths` tenths of a microsecond.
    fn us(tenths: u64) -> Instant {
        Instant::from_ps(tenths * 100_000)
    }

    /// [`plain_machine`]'s timing with the processor clock delivered (1 MHz from 0 ps) and its cycle times cached.
    fn delivered_timing() -> (Timing, Anchored<Clock>) {
        let (_, sh) = plain_machine();
        let mut timing = sh.state.timing;
        let clock = from_zero(mhz(1));
        timing.cpu.deliver(clock);
        timing.renew_cpu_times(Ticks::ZERO);
        (timing, clock)
    }

    #[test]
    fn a_delivered_processor_clock_drops_the_cpu_times_only_when_it_changes() {
        let (mut timing, clock) = delivered_timing();
        let cached = timing.cached_cpu_time(Ticks::new(2));
        assert_eq!(cached, Some(us(20)));
        timing.cpu.deliver(clock);
        assert_eq!(
            timing.cached_cpu_time(Ticks::new(2)),
            cached,
            "the same clock: kept"
        );
        let faster = driven(&clock, mhz(2), us(15));
        timing.cpu.deliver(faster);
        assert_eq!(timing.cpu_clock(), Some(&faster), "the delivered clock");
        assert_eq!(timing.cached_cpu_time(Ticks::new(2)), None, "dropped");
    }

    #[test]
    fn the_register_host_notes_the_time_of_the_last_handler() {
        let (topo, mut sh) = counting_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let at = Instant::from_ps;
        let mut r = host.register(1);
        r.touch(SlotId::new(1), at(4));
        r.touch(SlotId::new(1), at(5));
        let book = &host.sh.state.book;
        assert_eq!(book.handled_at, Some(at(5)), "the last handler's time");
        assert!(book.touched.is_empty(), "a touch alone touches nothing");
    }

    /// A store that changed a field of the core (slot 0, a noted line) sets `Book::changed` and touches nothing, so
    /// the core's `on_event` joins the instant at its position; one into another slot touches that slot.
    #[test]
    fn a_changed_store_into_the_core_sets_changed_without_a_touch() {
        let (topo, mut sh) = plain_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let changed = Delivered {
            changed: true,
            timer: false,
            woke: false,
        };
        assert!(
            host.booked(0, changed, Left::default()),
            "the field changed"
        );
        let book = &host.sh.state.book;
        assert!(book.changed, "the core's `on_event` is due");
        assert!(book.touched.is_empty(), "no touch of the core");
        host.sh.state.book.changed = false;
        assert!(host.booked(1, changed, Left::default()));
        let book = &host.sh.state.book;
        assert!(!book.changed && book.touched.contains(1), "a peripheral");
    }

    /// A store that changed a clock field of the core and left it clock work (a red `#[continuous]` or trigger memo)
    /// touches the core beside setting `Book::changed`, so the commit of clocks of the delivery instant continues its
    /// anchors; a store that changed nothing books neither, clock work or not.
    #[test]
    fn a_changed_clock_of_the_core_touches_it() {
        let (topo, mut sh) = plain_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let mut delivered = Delivered {
            changed: false,
            timer: false,
            woke: false,
        };
        let left = Left {
            key: None,
            clock_work: true,
        };
        assert!(!host.booked(0, delivered, left), "nothing changed");
        let book = &host.sh.state.book;
        assert!(!book.changed && book.touched.is_empty(), "nothing booked");
        delivered.changed = true;
        assert!(host.booked(0, delivered, left), "the clock changed");
        let book = &host.sh.state.book;
        assert!(book.changed, "the core's `on_event` is due");
        assert!(
            book.touched.contains(0),
            "the core takes part in the commit of clocks"
        );
    }

    #[test]
    fn the_register_host_books_a_handler() {
        let (topo, mut sh) = counting_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let at = Instant::from_ps;
        let mut r = host.register(1);
        let order = *r.order();
        *r.order() = order + 1;
        let effects = HandlerEffects {
            outputs: true,
            timer: Some((at(9), 0)),
        };
        r.after(SlotId::new(1), effects);
        let book = &mut host.sh.state.book;
        assert!(book.touched.contains(1) && book.outputs);
        assert!(!book.changed, "booking never sets it");
        assert_eq!(book.agenda.next(), Some((at(9), 1)), "the slot's timer");
        assert_eq!(book.agenda.wake(), Instant::ZERO, "outputs: due at once");
        assert_eq!(host.sh.state.timing.order, 1);
    }

    #[test]
    fn a_handler_flips_only_what_its_operation_hands_the_register_host() {
        let (topo, mut sh) = counting_machine();
        sh.state.book.cache.counts = Counts::counting();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let none = HandlerEffects {
            outputs: false,
            timer: None,
        };
        host.register(1).after(SlotId::new(1), none);
        assert_eq!(
            host.sh.state.book.cache.counts.get(Counter::CacheFlips),
            0,
            "a handler's end flips nothing of its own"
        );
        let mut readers = sim_periph::EntryMasks::default();
        let hold = sim_periph::HoldIndex::free(3).unwrap();
        readers.register(0, EntryIndex::Hold(hold));
        let mut handed = EntryReaders::default();
        readers.flip(&[(0, 1)], &mut handed);
        host.register(1).flip(&handed);
        let cache = &mut host.sh.state.book.cache;
        assert_eq!(cache.counts.get(Counter::CacheFlips), 1);
        assert!(
            cache.take_woken(crate::held::ListingId::Bit(hold)),
            "the entry its operation handed"
        );
    }

    #[test]
    fn booking_lowers_the_wake_time_to_every_key_it_sets() {
        let (topo, mut sh) = counting_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let at = Instant::from_ps;
        assert_eq!(
            host.sh.state.book.agenda.wake(),
            Instant::MAX,
            "nothing booked yet"
        );
        let mut r = host.register(1);
        let slot_timer = |ps| HandlerEffects {
            outputs: false,
            timer: Some((at(ps), 0)),
        };
        r.after(SlotId::new(1), slot_timer(9));
        assert_eq!(r.state.book.agenda.wake(), at(9), "the slot's key");
        r.after(SlotId::new(1), slot_timer(7));
        assert_eq!(
            r.state.book.agenda.wake(),
            at(7),
            "an earlier key lowers it"
        );
        r.after(
            SlotId::new(1),
            HandlerEffects {
                outputs: false,
                timer: None,
            },
        );
        assert_eq!(
            r.state.book.agenda.wake(),
            at(7),
            "never raised: the first lowering ends the block"
        );
    }

    #[test]
    fn the_register_host_counts_each_window_access() {
        let (topo, mut sh) = counting_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let mut r = host.register(1);
        r.count_mmio();
        r.count_mmio();
        assert_eq!(
            host.sh.state.counts.get(Counter::Mmio),
            2,
            "each access counts once"
        );
    }

    #[test]
    fn the_lent_bus_host_forwards_to_its_slots_register_host() {
        let (topo, mut sh) = counting_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let at = Instant::from_ps;
        host.with_env((1, at(6)), |env| {
            let lent = &mut *env.host;
            lent.touch(SlotId::new(1), at(6));
            let order = *lent.order();
            *lent.order() = order + 1;
            let mut granted = [true];
            lent.defer(&[Covered::source(RAM..RAM + 4)], &mut granted);
            assert_eq!(granted, [false], "deferral is off");
            lent.after(
                SlotId::new(1),
                HandlerEffects {
                    outputs: false,
                    timer: None,
                },
            );
            let access = MasterAccess {
                addr: sim_types::Addr::new(RAM),
                size: sim_periph::Size::Word,
                now: at(6),
                attrs: NeutralAttrs::PRIVILEGED,
            };
            assert_eq!(
                lent.bus().on(()).read(access),
                Err(BusError::Unmapped),
                "no interconnect attaches slot 1's port: nothing there"
            );
        });
        let book = &mut host.sh.state.book;
        assert!(book.touched.contains(1) && !book.outputs);
        assert_eq!(book.handled_at, Some(at(6)));
        assert_eq!(book.agenda.next(), None, "booked no timer");
        assert_eq!(host.sh.state.timing.order, 1);
    }

    #[test]
    fn a_pure_read_touches_and_books_nothing() {
        let (topo, mut sh) = plain_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let w = plain_window();
        // Only the bookings after a handler change the slot's agenda entry.
        let sentinel = (Instant::from_ps(99), 7);
        host.sh.state.book.agenda.set(1, Some(sentinel));
        let read = Request::new(
            0,
            sim_periph::Size::Word,
            None,
            Instant::from_ps(5),
            Attrs::PRIVILEGED,
        );
        assert_eq!(host.window_end(w, (plain_policy(), 0), &read), Ok(0));
        assert!(
            !host.sh.state.book.touched.contains(1),
            "a pure read does not touch the slot (laziness.md#touched-slots)"
        );
        assert_eq!(
            host.sh.state.book.agenda.next(),
            Some((sentinel.0, 1)),
            "nothing booked after a pure read"
        );
        let write = Request {
            data: Some(3),
            ..read
        };
        assert_eq!(host.window_end(w, (plain_policy(), 0), &write), Ok(0));
        assert_eq!(
            host.sh.state.book.agenda.next(),
            None,
            "booked after the write: the slot has no timer"
        );
        assert_eq!(host.window_end(w, (plain_policy(), 0), &read), Ok(3));
        assert_eq!(host.sh.state.counts.get(Counter::Mmio), 3);
    }

    /// The [`Plain`] window in slot 1 (behind [`plain_policy`]).
    fn plain_window() -> Window {
        Window { slot: 1 }
    }

    /// The register-policy layer of the [`Plain`] window.
    fn plain_policy() -> PolicyLayer {
        PolicyLayer::of_model::<PlainModel>()
    }

    #[test]
    fn the_policy_layer_answers_without_a_handler_and_logs_at_the_access() {
        let (topo, mut sh) = plain_machine();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let w = plain_window();
        let sentinel = (Instant::from_ps(99), 7);
        host.sh.state.book.agenda.set(1, Some(sentinel));
        let at = Instant::from_ps(5);
        let unmapped = Request::new(4, sim_periph::Size::Word, Some(1), at, Attrs::PRIVILEGED);
        let byte = Request::new(1, sim_periph::Size::Byte, None, at, Attrs::PRIVILEGED);
        let answers = [unmapped, byte].map(|req| host.window_end(w, (plain_policy(), 0), &req));
        assert_eq!(answers, [Ok(0), Ok(0)], "write ignored; lane 1 of DATA");
        assert_eq!(
            (
                host.sh.state.book.touched.contains(1),
                host.sh.state.book.agenda.next(),
                host.sh.state.counts.get(Counter::Mmio)
            ),
            (false, Some((sentinel.0, 1)), 2),
            "no handler, nothing booked: the layer answered, the sub-word read of DATA is pure; both counted"
        );
        let warned = |warning| Warned {
            time: at,
            slot: SlotId::new(1),
            warning,
        };
        assert_eq!(
            host.sh.warnings.as_slice(),
            [warned(Warning::Unmapped { offset: 4 })],
            "at the access time, with the window's slot; the byte read raises none"
        );
    }

    #[test]
    fn a_window_whose_slot_is_out_refuses_before_its_layer_acts() {
        let (topo, mut sh) = plain_machine();
        let out = sh.slots[0].take();
        let mut memory = TestMemory([0; 8]);
        let cx = Cx {
            core: None,
            debug: None,
            mem: &mut memory,
        };
        let mut host = MachineHost {
            topo: &topo,
            sh: &mut sh,
            cx,
            chains: None,
        };
        let w = plain_window();
        let unmapped = Request::new(
            4,
            sim_periph::Size::Byte,
            None,
            Instant::ZERO,
            Attrs::PRIVILEGED,
        );
        assert_eq!(
            host.window_end(w, (plain_policy(), 0), &unmapped),
            Err(BusError::Denied)
        );
        assert_eq!(
            (
                host.sh.warnings.as_slice().len(),
                host.sh.state.counts.get(Counter::Mmio)
            ),
            (0, 1),
            "no warning; counted"
        );
        let next = WindowNext {
            host: host.reborrow(),
            w,
            at: Instant::ZERO,
            hidden: 0,
        };
        assert_eq!(
            next.check(None, Attrs::PRIVILEGED, false),
            Err(BusError::Denied),
            "the check of a slot out refuses too"
        );
        host.sh.slots[0] = out;
        let next = WindowNext {
            host: host.reborrow(),
            w,
            at: Instant::ZERO,
            hidden: 0,
        };
        assert_eq!(next.check(None, Attrs::PRIVILEGED, false), Ok(()));
    }
}
