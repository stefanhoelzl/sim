//! Machine snapshots (snapshots.md): the state of a machine at a quiet
//! point, restored in place into a machine built from the same description. A snapshot holds the core with its
//! guest registers and guest memory, every peripheral model, the pin nets with the instant of each lone pin's last
//! resolution, and the machine's own fields; not the JIT cache, the probes, the taps or the warnings taken so far (the
//! host's attachments stay on the machine across a restore).

use std::fmt;

use serde::{Deserialize, Serialize};
use sim_periph::state::{self, StateError};
use sim_periph::{Instance, Instant, SampledInputs};

use super::Machine;
use crate::error::SnapshotError;
use crate::slot_id;
use crate::system::{Restored, SystemPart};

/// The state of a machine at a quiet point ([`Machine::snapshot`]), for [`Machine::restore`].
///
/// Its bytes ([`Snapshot::to_bytes`]) are the snapshot format (postcard); they read back only in a build of the
/// same version (cross-version snapshots are not supported).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The description the snapshot belongs to ([`Machine::fingerprint`]).
    fingerprint: Vec<String>,
    /// The absolute end of the last run.
    end: Instant,
    system: SystemPart,
    core: Vec<u8>,
    /// The peripheral models from slot 1 on.
    slots: Vec<Vec<u8>>,
    nets: Vec<Vec<u8>>,
    /// The instant of each lone pin's last resolution, where a lazy pin's next walk starts (pin.md "Connect pins").
    resolutions: Vec<Instant>,
    /// The samplings of the watched inputs in flight, by slot (the core's included).
    sampled: Vec<(u32, SampledInputs)>,
}

impl fmt::Debug for Snapshot {
    /// The time and the size of the parts; the bytes are left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snapshot")
            .field("system", &self.system)
            .field("core", &self.core.len())
            .field("slots", &self.slots.len())
            .field("nets", &self.nets.len())
            .field("resolutions", &self.resolutions.len())
            .field("sampled", &self.sampled.len())
            .finish_non_exhaustive()
    }
}

impl Snapshot {
    /// The snapshot in the snapshot format, to keep it in a file, for example.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        state::encode(self)
    }

    /// The snapshot `bytes` hold ([`Snapshot::to_bytes`]).
    ///
    /// # Errors
    /// [`StateError`] if they do not read back as a snapshot.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, StateError> {
        state::decode(bytes)
    }

    /// The time the snapshot was taken at.
    #[must_use]
    pub const fn now(&self) -> Instant {
        self.system.now()
    }
}

impl Machine {
    /// The state of the machine now, between runs. Snapshots are taken at quiet points only: not while work is due
    /// at or before now (a sampling whose instant has come, for example) or while a host request or pin `set` is
    /// queued. The samplings of watched inputs in flight (ports.md "Delivery") are part of the snapshot, with
    /// the stream items that wait for them and the values their models' value outputs last delivered; the kept
    /// values are in the models' input fields.
    ///
    /// # Errors
    /// [`SnapshotError::NotQuiet`].
    pub fn snapshot(&self) -> Result<Snapshot, SnapshotError> {
        let system = self
            .sys
            .snapshot_part()
            .ok_or(SnapshotError::NotQuiet(self.now()))?;
        let sampled = self.sampled_inputs();
        let slots = (1..self.names.slots().len()).map(|s| self.slot(slot_id(s)));
        Ok(Snapshot {
            fingerprint: self.fingerprint(),
            end: self.end,
            system,
            core: self.exec.save(),
            slots: slots.map(Instance::save_state).collect(),
            nets: self.sys.sh.pins.save(),
            resolutions: self.sys.sh.pins.resolutions(),
            sampled,
        })
    }

    /// Restores `snapshot` in place: the machine continues from the state it was taken in, as if that run had
    /// gone on from there (a run from the snapshot gives what the original run gave). The machine must be built
    /// from the same description; every part is read back before the first is restored, so a refused snapshot
    /// changes nothing. The JIT cache is flushed, the engine cache and the page bits learn again; the probes are
    /// attached again ([`sim_types::DebugEvent::Attached`]); the taps, the pin taps, the warnings and the
    /// counters are the host's and stay. The host-input log restarts at the snapshot's position (the requests still
    /// queued are logged again), so a replay of a recorded log gives its suffix from there on
    /// ([`Machine::replay`]).
    ///
    /// # Errors
    /// [`SnapshotError::Mismatch`] (another description, or parts that are not this machine's), and
    /// [`SnapshotError::State`] (a part does not read back).
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), SnapshotError> {
        if snapshot.fingerprint != self.fingerprint() || !self.fits(snapshot) {
            return Err(SnapshotError::Mismatch);
        }
        let core = self.exec.decode(&snapshot.core)?;
        let slots = (1..self.names.slots().len())
            .zip(&snapshot.slots)
            .map(|(s, bytes)| self.peripheral_mut(s).decode_state(bytes))
            .collect::<Result<Vec<_>, _>>()?;
        let nets = self.sys.sh.pins.decode(&snapshot.nets)?;
        let stopped = self.sys.stopped_of(&snapshot.system)?;
        let now = snapshot.now();
        self.exec.restore(core, now);
        // The restore frees the translated code (a flush outside any run, counted here).
        self.sys
            .sh
            .state
            .counts
            .count(sim_profile::Counter::Flushes, 1);
        self.end = snapshot.end;
        let restored = Restored {
            part: &snapshot.system,
            slots,
            nets,
            resolutions: &snapshot.resolutions,
            sampled: &snapshot.sampled,
            stopped,
        };
        self.with_cx(|sys, cx| sys.restore(cx, restored));
        Ok(())
    }

    /// The samplings in flight, by slot ([`Instance::sampled_inputs`]).
    fn sampled_inputs(&self) -> Vec<(u32, SampledInputs)> {
        let slots =
            (0..self.names.slots().len()).map(|s| (slot_id(s).index(), self.slot(slot_id(s))));
        let sampled = slots.map(|(s, slot)| (s, slot.sampled_inputs()));
        sampled.filter(|(_, inputs)| !inputs.is_empty()).collect()
    }

    /// Whether the parts of `snapshot` are this machine's: a state of each peripheral slot, of each pin net, and a
    /// resolution of each lone pin, and samplings in flight only of its slots, each slot once and in slot order,
    /// each slot's samplings of the ports its model samples ([`Instance::fits_sampled`]). A snapshot with this
    /// machine's fingerprint and other parts is damaged; read back, it would restore the wrong parts.
    fn fits(&self, snapshot: &Snapshot) -> bool {
        let slots = self.names.slots().len();
        snapshot.slots.len() + 1 == slots
            && (self.sys.sh.pins).fits(snapshot.nets.len(), snapshot.resolutions.len())
            && self.fits_sampled(&snapshot.sampled)
    }

    /// Whether `sampled` lists samplings of this machine's slots, in ascending slot order, each of the ports its
    /// slot's model samples.
    fn fits_sampled(&self, sampled: &[(u32, SampledInputs)]) -> bool {
        let mut next = 0;
        sampled.iter().all(|(s, inputs)| {
            let s = *s as usize;
            let fits = (next..self.names.slots().len()).contains(&s)
                && self.slot(slot_id(s)).fits_sampled(inputs);
            next = s + 1;
            fits
        })
    }

    /// The description's fingerprint a snapshot carries: every slot's name and the type its part lists as
    /// ([`crate::PartInfo::model`]), the guest memory regions, the number of clock nets and pin nets.
    fn fingerprint(&self) -> Vec<String> {
        let slots = self.names.slots().iter().zip(self.names.kinds());
        let mut print: Vec<String> = slots
            .map(|(name, kind)| format!("{name}: {kind}"))
            .collect();
        let regions = self.exec.regions().into_iter();
        print.extend(regions.map(|(base, size, kind)| format!("{kind:?} {base:#x}+{size:#x}")));
        print.push(format!(
            "{} clock nets, {} pin nets",
            self.sys.routes.sinks.len(),
            self.sys.sh.pins.len()
        ));
        print
    }
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
