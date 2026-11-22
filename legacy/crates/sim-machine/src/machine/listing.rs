//! The read-only listing of a built machine's parts ([`Machine::parts`]): the slot table, the CPU's address table,
//! and where the core's master ports lead through the interconnects, which the machine already holds, seen as names,
//! model types and windows.

use std::fmt;

use sim_periph::MasterId;
use sim_periph::access::MasterPort;

use super::Machine;
use crate::path::Targeted;
use crate::system::{CPU, Topology};

/// One part of a built machine: the core or a model instance.
///
/// Borrowed from the machine; its windows are read from the machine's address table and from where the core's ports
/// lead, not copied.
#[derive(Clone, Copy)]
pub struct PartInfo<'m> {
    /// The part's name, the one [`Machine::find`] takes (its path in the description, for example, `soc.usart1`).
    pub name: &'m str,
    /// The part's type, as `std::any::type_name` gives it (the full path): the description of a `#[model]` part or
    /// core; `TestCore` for the test core of a [`crate::Harness`] and its recorders.
    pub model: &'static str,
    slot: usize,
    topo: &'m Topology,
}

impl fmt::Debug for PartInfo<'_> {
    /// The name, the model type and the windows.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PartInfo")
            .field("name", &self.name)
            .field("model", &self.model)
            .field("windows", &self.windows().collect::<Vec<_>>())
            .finish()
    }
}

impl PartInfo<'_> {
    /// The register windows of the part in ascending order of base, every placement of an alias too; none for a part
    /// without registers the core reaches: those the core's master ports, its private port among them, reach through
    /// the interconnects, each once.
    pub fn windows(&self) -> impl Iterator<Item = WindowInfo> + '_ {
        let chains = &self.topo.chains;
        let reached = (chains.leads.outputs_of_slot(CPU.index())).filter_map(|(_, lead)| {
            let Targeted::Window { window, .. } = chains.target(lead.target) else {
                return None;
            };
            let (base, size) = lead.output;
            (window.slot == self.slot).then_some((window.slot, base, size))
        });
        let mut windows: Vec<WindowInfo> = reached
            .map(|(_, base, size)| WindowInfo { base, size })
            .collect();
        windows.sort_by_key(|w| w.base);
        windows.dedup();
        windows.into_iter()
    }
}

/// A register window of a part as the core sees it: `size` bytes from `base`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    /// The base address.
    pub base: u32,
    /// The size in bytes.
    pub size: u32,
}

impl Machine {
    /// Every part of the machine in the order of the description: the core first, then the models (clocks and glue
    /// parts too, with or without a register window). Read-only; [`Machine::find`] looks a part up by name.
    pub fn parts(&self) -> impl Iterator<Item = PartInfo<'_>> + '_ {
        let names = self.names.slots().iter();
        names
            .zip(self.names.kinds())
            .enumerate()
            .map(|(slot, (name, &model))| PartInfo {
                name,
                model,
                slot,
                topo: &self.sys.topo,
            })
    }

    /// The part path of the master that has the port `port` (for example, `soc.gpdma`): the name
    /// [`Machine::parts`] lists for it.
    ///
    /// `None` for the debugger's port (it has no part), for a port whose slot this machine lacks (a deserialized
    /// port, for example), and for the placeholder master of a request no master issued yet. A `MasterPort` is a
    /// slot and an index with no machine identity, so a port of another machine at a slot this machine has isn't
    /// told apart: it gives the part in that slot here.
    #[must_use]
    pub fn part_of(&self, port: MasterPort) -> Option<&str> {
        let slot = MasterId::from(port).index();
        let names = self.names.slots();
        names.get(slot as usize).map(String::as_str)
    }
}
