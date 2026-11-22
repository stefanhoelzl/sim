//! The cycle check of the derivations through polled inputs (ports.md "Delivery", "Cycles"): within an instant a
//! `#[model]` value output reaches another model through a polled input, whose copy its commit pushes, and a clock
//! output reaches a polled clock input (`Polled<Clock>`) through its clock net at the commit of clocks; the
//! receiver's value and clock outputs that read the input follow in the same instant. A cycle of such derivations
//! would make the instant's pass go on without end.
//!
//! The graph's nodes are the watched outputs: the value outputs with a net into a polled input, the pin drives whose
//! wire or lone pin reaches a polled pin input, and the clock outputs whose clock net reaches a polled clock input.
//! Each edge goes from a node to every output whose last evaluation read a polled input the node feeds (its memo's
//! read set, [`Instance::watch_reads`]). The build searches it once the inputs have joined, in the reset state: a
//! cycle there is closed by the static wiring and the reset values, a [`crate::BuildError::DerivationCycle`]. At run
//! time a slot whose commit, or commit of clocks, says that a watched output's read set changed
//! ([`Instance::commit`], [`sim_periph::ClockCommit::reread`]) has the machine search again before it hands the
//! changes or the clocks on; a cycle then is closed by the guest (a mux's selection, a ring of pin drives a register
//! write closes), and the machine cuts the cycle's canonical edge, the edge out of its first cuttable node in (slot,
//! port) order, and warns its model. A value output and a pin drive are cuttable, a clock net never is: a cycle of
//! clock nets alone is a build error of its own (`Parts::check_cycles`). A value edge is cut as its net into the
//! input; a pin drive is cut whole, under the key [`DRIVE`]: it leaves the routes, and its wire keeps its last drive.
//! The cut is a function of the machine's state alone: a later search on the same cycle, and a search after a
//! restore, cut the same edge, so a restored run goes on as the uninterrupted one. The cut edge delivers nothing, so
//! its receivers keep the values they had before; a later search that finds the cycle open again puts the edge back
//! and hands the source's value (a drive: its committed drive) over once.
//!
//! ```text
//!  commit (of clocks) ──► read set changed ──► search ──► cycle ──► cut the canonical edge, warn
//!                                                     └─► none ───► put cut nets back, hand them once
//! ```

use sim_periph::Instance;

use crate::builder::cycle::cycle;
use crate::host::{MachineHosts, slot_of};
use crate::pins::{ModelDrive, Pins};
use crate::system::Routes;
use crate::wire::{ClockSink, ModelNet};

/// A net into a polled input: the source's slot and output port, the receiver's slot and flat input port.
pub(crate) type Key = (usize, usize, usize, usize);

/// The receiver part of the key of a cut pin drive (the drive goes as a whole, to all its readers).
pub(crate) const DRIVE: usize = usize::MAX;

/// What a cut took out of the routes: a value net, or a pin drive.
enum Taken {
    Net(ModelNet),
    Drive(Box<dyn ModelDrive>),
}

/// The slot table, lent to the search between handlers.
pub(crate) struct Lent<'a, 'b> {
    pub(crate) core: &'a mut Option<&'b mut dyn Instance<MachineHosts>>,
    pub(crate) slots: &'a mut [Option<Box<dyn Instance<MachineHosts>>>],
}

impl Lent<'_, '_> {
    fn slot(&mut self, s: usize) -> &mut dyn Instance<MachineHosts> {
        slot_of(self.core, self.slots, s)
    }
}

/// The canonical edge of cycle `found` (its nodes in edge order), as (from, to): the edge out of its first value
/// output or pin drive (`value(node)`: a cuttable node), the nodes being in (slot, port) order.
fn canonical(found: &[usize], value: impl Fn(usize) -> bool) -> (usize, usize) {
    let values = (0..found.len()).filter(|&j| value(found[j]));
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: cycle-cuttable (the build refuses a cycle of clock nets alone, \
                  `Parts::check_cycles`, so every cycle of the search has a cuttable node)"
    )]
    let at = values
        .min_by_key(|&j| found[j])
        .expect("a cuttable node on the cycle");
    (found[at], found[(at + 1) % found.len()])
}

/// A watched output: its slot and output port, the polled inputs its nets feed (slot, flat input port), and
/// whether it is a clock output, whose clock net the search never cuts.
struct Node {
    slot: usize,
    port: usize,
    into: Vec<(usize, usize)>,
    clock: bool,
    /// A pin drive, cut as a whole (every reader of its wire), key [`DRIVE`].
    drive: bool,
}

/// A cycle a search found: its slots in wiring order and the slot of the output whose net it cut.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Closed {
    pub(crate) slots: Vec<usize>,
    pub(crate) cut: usize,
    /// The cut is one the search before did not make (a new cycle, which the machine reports).
    pub(crate) new: bool,
}

/// The graph's nodes and the nets the last search cut, out of the routes.
#[derive(Default)]
pub(crate) struct Cycles {
    nodes: Vec<Node>,
    cut: Vec<(Key, Taken)>,
}

impl Cycles {
    /// The watched outputs of `routes`, in (slot, port) order: every `#[model]` net whose input is a polled one
    /// makes its output a node, every pin drive whose wire or lone pin reaches a polled level input its driving
    /// output (a cuttable node, cut whole), and every clock net that reaches a polled clock input its driving output
    /// (never cut).
    pub(crate) fn watch(routes: &Routes, pins: &Pins, lent: &mut Lent<'_, '_>) -> Self {
        let values = ports(&routes.models).map(|(slot, port, nets)| {
            let into = nets.iter().map(|net| (net.ends.1, net.input));
            (slot, port, into.collect::<Vec<_>>(), (false, false))
        });
        let clocks = ports(&routes.drivers).filter_map(|(slot, port, net)| {
            let into = routes.sinks[(*net)?].iter().map(ClockSink::end);
            Some((slot, port, into.collect(), (true, false)))
        });
        // A pin drive reaches the level inputs of its wire (or its lone pin's input half).
        let drives = ports(&routes.drives).map(|(slot, port, drives)| {
            let mut into = Vec::new();
            for drive in drives {
                drive.readers(pins, &mut |end| into.push(end));
            }
            (slot, port, into, (false, true))
        });
        let mut nodes: Vec<Node> = (values.chain(clocks).chain(drives))
            .map(|(slot, port, into, (clock, drive))| Node {
                slot,
                port,
                into: into
                    .into_iter()
                    .filter(|&(r, input)| lent.slot(r).polled(input))
                    .collect(),
                clock,
                drive,
            })
            .filter(|node| !node.into.is_empty())
            .collect();
        nodes.sort_unstable_by_key(|node| (node.slot, node.port));
        Self {
            nodes,
            cut: Vec::new(),
        }
    }

    /// Searches the graph of the outputs' read sets now: every cycle it finds is cut at its canonical edge
    /// ([`canonical`]), and the nets cut before that no cycle needs cut any more go back into `routes`. The cycles
    /// found, and the keys of the nets put back.
    pub(crate) fn search(
        &mut self,
        routes: &mut Routes,
        lent: &mut Lent<'_, '_>,
    ) -> (Vec<Closed>, Vec<Key>) {
        let mut before: Vec<Key> = self.cut.iter().map(|&(key, _)| key).collect();
        before.dedup();
        for ((s, port, ..), taken) in self.cut.drain(..) {
            match taken {
                Taken::Net(net) => routes.models[s][port].push(net),
                Taken::Drive(drive) => routes.drives[s][port].push(drive),
            }
        }
        let reads = self.reads(lent);
        let mut next = self.edges(&reads);
        let (mut cuts, mut closed) = (Vec::new(), Vec::new());
        while let Some(found) = cycle(&next) {
            let (from, to) = canonical(&found, |n| !self.nodes[n].clock);
            next[from].retain(|&n| n != to);
            let node = &self.nodes[from];
            let start = cuts.len();
            cuts.extend(self.link(&reads, from, to));
            let mut slots: Vec<usize> = found.iter().map(|&n| self.nodes[n].slot).collect();
            slots.dedup();
            closed.push(Closed {
                slots,
                cut: node.slot,
                new: cuts[start..].iter().any(|key| !before.contains(key)),
            });
        }
        // A key two cycles cut comes twice; its second cut takes nothing, as the first took its nets.
        for &key in &cuts {
            if key.2 == DRIVE {
                let drives = std::mem::take(&mut routes.drives[key.0][key.1]);
                self.cut
                    .extend(drives.into_iter().map(|d| (key, Taken::Drive(d))));
                continue;
            }
            let nets = &mut routes.models[key.0][key.1];
            let taken = nets.extract_if(.., |net| (net.ends.1, net.input) == (key.2, key.3));
            self.cut.extend(taken.map(|net| (key, Taken::Net(net))));
        }
        let back = before
            .into_iter()
            .filter(|key| !cuts.contains(key))
            .collect();
        (closed, back)
    }

    /// The nets of node `from` into the polled inputs node `to` read, by key.
    fn link<'a>(
        &'a self,
        reads: &'a [Vec<usize>],
        from: usize,
        to: usize,
    ) -> impl Iterator<Item = Key> + 'a {
        let (node, slot) = (&self.nodes[from], self.nodes[to].slot);
        // A clock net is never cut; a pin drive is cut as a whole, under one key.
        let mut keys: Vec<Key> = (node.into.iter())
            .filter(move |_| !node.clock)
            .filter(move |&&(r, input)| r == slot && reads[to].contains(&input))
            .map(|&(r, input)| (node.slot, node.port, r, input))
            .collect();
        if node.drive && !keys.is_empty() {
            keys = vec![(node.slot, node.port, DRIVE, DRIVE)];
        }
        keys.into_iter()
    }

    /// The polled inputs each node's last evaluation read, by node.
    fn reads(&self, lent: &mut Lent<'_, '_>) -> Vec<Vec<usize>> {
        (self.nodes.iter())
            .map(|node| {
                let mut read = Vec::new();
                lent.slot(node.slot)
                    .watch_reads(node.port, &mut |input| read.push(input));
                read
            })
            .collect()
    }

    /// The edges of the graph by node: to every node that read an input the node's nets feed.
    fn edges(&self, reads: &[Vec<usize>]) -> Vec<Vec<usize>> {
        (self.nodes.iter())
            .map(|from| {
                (0..self.nodes.len())
                    .filter(|&to| {
                        let slot = self.nodes[to].slot;
                        (from.into.iter())
                            .any(|&(r, input)| r == slot && reads[to].contains(&input))
                    })
                    .collect()
            })
            .collect()
    }
}

/// The entries of a table by slot and output port, as (slot, port, entry).
fn ports<T>(table: &[Vec<T>]) -> impl Iterator<Item = (usize, usize, &T)> {
    (table.iter().enumerate()).flat_map(|(slot, ports)| {
        ports
            .iter()
            .enumerate()
            .map(move |(port, t)| (slot, port, t))
    })
}
