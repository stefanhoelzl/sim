//! The system's part of a snapshot (snapshots.md "Restoring"): its own fields at a quiet point, and the restore in
//! place that rebuilds everything that is not snapshot state from the restored models (timelines.md "Snapshots",
//! snapshots.md): the processor clock's cycle times, the timers, the agenda, the deferred writers'
//! grants, the engine cache and the page bits, the places of the chains, the counts of the stream steps, and the
//! probes (attached again).

use std::any::Any;

use serde::{Deserialize, Serialize};
use sim_periph::{CellRef, Instant, PlaceMode, SampledInputs, Ticks};

use super::{Cx, Queued, Shared, System};
use crate::cache::Flips;
use crate::error::Exit;
use crate::error::SnapshotError;
use crate::held::{Held, Hold, Holder, Log, Stopped, StoppedForm};
use crate::host::{MachineRegisterHost, slot_of};

/// The system's own snapshot state: the time, the machine-wide order counter, the CPU position, whether a
/// handler ran on the core since its last `on_event`, the CPU's held access (snapshots.md "Held accesses"), and the
/// CPU's instruction an access waiting out a latency stopped, with its paused walk and its log (`held.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SystemPart {
    now: Instant,
    order: u64,
    cpu: Ticks,
    changed: bool,
    /// The host-input log position ([`crate::InputLog`]).
    inputs: u64,
    /// How the last run since the last entry of the log ended.
    ran: Option<crate::error::Exit>,
    /// What holds the CPU.
    hold: Option<Hold>,
    /// The instant of the last repeat of the CPU's held access.
    repeated: Option<Instant>,
    /// The cells the CPU's held attempts read, which a restore lists again (`held.rs` `Listing`).
    listed: Vec<CellRef>,
    /// The CPU's stopped instruction.
    stopped: Option<StoppedForm>,
    /// The answers of its accesses.
    log: Log,
}

impl SystemPart {
    /// The time the part was taken at.
    pub(crate) const fn now(&self) -> Instant {
        self.now
    }
}

/// What a restore hands the system: its own part, the decoded state of every peripheral (by slot, from slot 1)
/// and of every pin net, the instant of each lone pin's last resolution, and the samplings of the watched inputs in
/// flight by slot (the core's included).
pub(crate) struct Restored<'s> {
    pub(crate) part: &'s SystemPart,
    pub(crate) slots: Vec<Box<dyn Any + Send>>,
    pub(crate) nets: Vec<Box<dyn Any + Send>>,
    pub(crate) resolutions: &'s [Instant],
    pub(crate) sampled: &'s [(u32, SampledInputs)],
    pub(crate) stopped: Option<Stopped>,
}

impl System {
    /// The system's own part of a snapshot, if the machine is at a quiet point: the last instant completed (no
    /// touched slot), nothing is due at or before now (a sampling whose instant has come), and no access of the test
    /// core is held (a harness access is under way).
    pub(crate) fn snapshot_part(&self) -> Option<SystemPart> {
        let (book, now) = (&self.sh.state.book, self.sh.state.timing.now);
        let quiet = book.touched.is_empty() && !book.agenda.due_by(now) && self.inbox.is_empty();
        (quiet && self.held.test.is_empty()).then_some(SystemPart {
            now,
            order: self.sh.state.timing.order,
            cpu: self.cpu,
            changed: book.changed,
            inputs: self.log.position(),
            ran: self.log.last_run(),
            hold: self.held.cpu,
            repeated: self.held.repeated,
            listed: (self.held.listings.iter())
                .find(|l| l.holder == Holder::Cpu)
                .map_or_else(Vec::new, |l| l.reads.clone()),
            stopped: self.held.stopped.as_ref().map(Stopped::form),
            log: self.held.log.clone(),
        })
    }

    /// The CPU's stopped instruction of `part`, read back from its form, if it has one.
    ///
    /// # Errors
    /// [`SnapshotError::Mismatch`] where a request of its paused walk has no direction or reason, or the walk doesn't
    /// fit the chain it names, where it would resume ([`sim_periph::__private::Chain::fits`]).
    pub(crate) fn stopped_of(&self, part: &SystemPart) -> Result<Option<Stopped>, SnapshotError> {
        let Some(form) = &part.stopped else {
            return Ok(None);
        };
        let stopped = Stopped::from_form(form).ok_or(SnapshotError::Mismatch)?;
        let paused = stopped.paused.as_ref();
        if paused.is_some_and(|p| !self.chains.fits(&p.walk)) {
            return Err(SnapshotError::Mismatch);
        }
        Ok(Some(stopped))
    }

    /// Restore in place (the core is restored already): the system takes its part, every peripheral and pin net
    /// its state (every model places its triggers again, those in cycles of its clocks on the clocks it holds); the
    /// run loop counts on the processor clock the core holds, every model places its timeline outputs' next changes
    /// again and its deferred writer's ranges are decided again; the agenda follows, the engine cache forgets what
    /// it learned, every place of the chains goes, and the page view is learned again; deferred writers under a tap
    /// go exact at the next step. The samplings in flight are placed again, at their instants (ports.md "Sampled
    /// inputs"). The probes are not snapshot state: they are attached again (snapshots.md "Restoring").
    pub(crate) fn restore(&mut self, cx: &mut Cx<'_>, restored: Restored<'_>) {
        let Restored {
            part,
            slots,
            nets,
            resolutions,
            sampled,
            stopped,
        } = restored;
        // The listings before the restore go: no table keeps a reader of a hold that no longer exists.
        while let Some(listing) = self.held.listings.first() {
            self.unlist(listing.holder, cx);
        }
        self.take_part(part, stopped);
        for (i, mut state) in slots.into_iter().enumerate() {
            let slot = slot_of(&mut cx.core, &mut self.sh.slots, i + 1);
            let flips = &mut Flips {
                cache: &mut self.sh.state.book.cache,
                mem: &mut *cx.mem,
            };
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: snapshot-part-own (the machine restores the state each slot \
                          decoded)"
            )]
            slot.restore_state(&mut *state, part.now, flips)
                .then_some(())
                .expect("a state of the slot's model");
        }
        for (s, inputs) in sampled {
            slot_of(&mut cx.core, &mut self.sh.slots, *s as usize).sample_restored(inputs);
        }
        self.sh.pins.restore((nets, resolutions));
        self.restore_cpu_clock(cx);
        self.relink(cx);
        self.reschedule(cx);
        self.recheck_cycles(cx);
        self.watched = self
            .sh
            .state
            .grants
            .writers_on(&self.sh.state.watch.spans());
        self.tables_changed(&mut *cx.mem);
        self.reselect(cx);
        // The CPU's held stall waits on the cells its attempts read: listed again after every flip of the restore,
        // which finds no listing to mark.
        if !part.listed.is_empty() {
            self.list(Holder::Cpu, &part.listed, cx);
        }
        self.reattach(cx);
    }

    /// The probes get `Attached` again. Their accesses are part of the restore, not events of the run (the run
    /// that took the snapshot made none there), so they run as every slot's bookkeeping: they take no place in
    /// the order of the restore instant (instants.md "The order of actions in one instant").
    fn reattach(&mut self, cx: &mut Cx<'_>) {
        let slots = self.sh.state.book.touched.len();
        let outer: Vec<PlaceMode> = (0..slots)
            .map(|s| slot_of(&mut cx.core, &mut self.sh.slots, s).keep_places(PlaceMode::Kept))
            .collect();
        self.broadcast(cx, sim_types::DebugEvent::Attached);
        for (s, mode) in outer.into_iter().enumerate() {
            slot_of(&mut cx.core, &mut self.sh.slots, s).keep_places(mode);
        }
    }

    /// The system's own fields from `part`; the bookkeeping of the current instant and run starts empty.
    fn take_part(&mut self, part: &SystemPart, stopped: Option<Stopped>) {
        self.sh.state.timing.now = part.now;
        self.sh.state.timing.order = part.order;
        self.cpu = part.cpu;
        self.held = Held {
            cpu: part.hold,
            repeated: part.repeated,
            stopped,
            log: part.log.clone(),
            ..Held::default()
        };
        self.run_start = part.cpu;
        self.deadline = Instant::MAX;
        let book = &mut self.sh.state.book;
        book.touched.clear();
        book.outputs = false;
        book.changed = part.changed;
        book.handled_at = None;
        self.halt_seen = false;
        self.probe_exit = None;
        self.rebase_log(part.inputs, part.ran);
    }

    /// The log restarts at position `inputs`; the requests still queued are calls of the restored timeline now (and
    /// logged again), the settle marks are void (the agenda is rebuilt).
    fn rebase_log(&mut self, inputs: u64, ran: Option<Exit>) {
        self.log.rebase(inputs, ran);
        for queued in std::mem::take(&mut self.inbox) {
            if let Queued::Request(p, bytes) = queued {
                self.host_request(p, &bytes);
            }
        }
    }

    /// The processor clock the run loop counts on is the one the core's restored input holds (its cycle times are
    /// made anew).
    fn restore_cpu_clock(&mut self, cx: &mut Cx<'_>) {
        let cpu = &mut self.sh.state.timing.cpu;
        let (s, input) = cpu.input;
        slot_of(&mut cx.core, &mut self.sh.slots, s).visit_clocks(&mut |port, clock| {
            if port == input {
                cpu.deliver(*clock);
            }
        });
    }

    /// Every slot places the next changes of its timeline outputs again and lets its host decide a deferred writer's
    /// ranges (its triggers, those in cycles of its clocks too, were placed by its restore).
    fn relink(&mut self, cx: &mut Cx<'_>) {
        let Shared { state, slots, .. } = &mut self.sh;
        for s in 0..state.book.touched.len() {
            let slot = slot_of(&mut cx.core, slots, s);
            slot.relink(&mut MachineRegisterHost {
                state,
                topo: &self.topo,
                mem: &mut *cx.mem,
                slot: s,
            });
        }
    }

    /// The agenda from the restored sources: every slot's earliest timer, the host pins'
    /// pending inputs; no probe wakeup (probes are attached again).
    fn reschedule(&mut self, cx: &mut Cx<'_>) {
        let book = &mut self.sh.state.book;
        for s in 0..book.touched.len() {
            let key = slot_of(&mut cx.core, &mut self.sh.slots, s).next_timer();
            book.agenda.set(s, key);
        }
        for p in 0..self.probes.len() {
            book.agenda.set(self.probe_base + p, None);
        }
        if self.sh.pins.has_hosts() {
            book.agenda.set(self.host_base, self.sh.pins.host_key());
        }
    }
}
