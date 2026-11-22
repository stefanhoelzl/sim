//! The former on synthetic block graphs: natural loops, nesting (inner headers end the walk), the cut at
//! formation, the cap, untranslated and compiled ends, the partition; guarded returns (calls, callee copies, depth,
//! recursion), rotated loops (the entry at the single outside-entered member) and the latch exception; the
//! predecessor slots.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Found, Lookup, LoopRegionStats, MAX_INSTRS, MAX_MEMBERS, Node, NodeShape, Preds, Region,
    RegionBlock, Seen, form,
};
use crate::lower::Edge;

/// A synthetic graph: blocks by PC (block `i` at PC `0x100 * i`, cache index `i`, ending after its instructions
/// unless set), some of them compiled, and the PCs the walk looked up.
struct Graph {
    nodes: BTreeMap<u32, Node<()>>,
    compiled: BTreeSet<u32>,
    looked: Vec<u32>,
}

const fn pc(i: u32) -> u32 {
    0x100 * i
}

impl Lookup for Graph {
    type Unit = ();

    fn at(&mut self, at: u32) -> Found<()> {
        self.looked.push(at);
        match self.nodes.get(&at) {
            Some(_) if self.compiled.contains(&at) => Found::Compiled,
            Some(&n) => Found::Node(n),
            None => Found::Untranslated,
        }
    }

    fn indirect(&self, idx: u32) -> bool {
        self.nodes[&pc(idx)].shape.indirect
    }
}

impl Graph {
    fn new() -> Self {
        Self {
            nodes: BTreeMap::new(),
            compiled: BTreeSet::new(),
            looked: Vec::new(),
        }
    }

    /// Block `i` with `instrs` instructions, exits to blocks `targets`, entered from blocks `preds`.
    fn block(mut self, i: u32, instrs: u32, targets: &[u32], preds: &[u32]) -> Self {
        let mut t = [None; 2];
        for (slot, &target) in t.iter_mut().zip(targets) {
            *slot = Some(pc(target));
        }
        let seen = Seen {
            preds: preds.iter().fold(Preds::default(), |p, &i| p.with(i)),
            ..Seen::default()
        };
        let shape = NodeShape {
            instrs,
            end: pc(i) + 2 * instrs,
            indirect: false,
        };
        let node = Node {
            idx: i,
            pc: pc(i),
            shape,
            targets: t,
            seen,
            unit: (),
        };
        self.nodes.insert(pc(i), node);
        self
    }

    fn node(&mut self, i: u32) -> &mut Node<()> {
        self.nodes.get_mut(&pc(i)).unwrap()
    }

    /// Gives block `i` the back-edge bit.
    fn back_edge(mut self, i: u32) -> Self {
        self.node(i).seen.back_edge = true;
        self
    }

    /// Makes block `i` a member of the region of block `entry`.
    fn member(mut self, i: u32, entry: u32) -> Self {
        self.node(i).seen.region = Some(entry);
        self
    }

    /// Block `i` ends with an indirect exit.
    fn indirect(mut self, i: u32) -> Self {
        self.node(i).shape.indirect = true;
        self
    }

    /// Block `i` ends where block `next` starts (the block after it: a call's return site).
    fn ends_at(mut self, i: u32, next: u32) -> Self {
        self.node(i).shape.end = pc(next);
        self
    }

    /// Block `i` is compiled (no longer an interpreted block with a live job).
    fn compiled(mut self, i: u32) -> Self {
        self.compiled.insert(pc(i));
        self
    }

    /// The walk from trigger `trigger`: the region's members and the counters.
    fn form(&mut self, trigger: u32) -> (Vec<u32>, LoopRegionStats) {
        let (region, stats) = self.formed(trigger);
        let members = region
            .as_ref()
            .map_or_else(Vec::new, |r| r.members().collect());
        (members, stats)
    }

    /// The walk from trigger `trigger`: the region and the counters.
    fn formed(&mut self, trigger: u32) -> (Option<Region<()>>, LoopRegionStats) {
        self.looked.clear();
        let mut stats = LoopRegionStats::default();
        let node = self.nodes[&pc(trigger)];
        (form(node, self, &mut stats), stats)
    }
}

/// The counters of one region.
fn region(members: &[u32], instrs: u64, internal_edges: u64, cut: u64) -> LoopRegionStats {
    LoopRegionStats {
        regions: 1,
        members: members.len() as u64,
        instructions: instrs,
        internal_edges,
        cut,
        ..LoopRegionStats::default()
    }
}

/// The counters of no region.
fn none(cut: u64) -> LoopRegionStats {
    LoopRegionStats {
        cut,
        ..LoopRegionStats::default()
    }
}

#[test]
fn a_self_loop_is_a_region_of_one_block() {
    let mut g = Graph::new().block(1, 5, &[1, 2], &[0, 1]).back_edge(1);
    assert_eq!(g.form(1), (vec![1], region(&[1], 5, 1, 0)));
}

/// A loop of three blocks with an exit: the members that lead back, the internal edges (the back edge included),
/// and nothing past the exit (block 4 is not translated).
#[test]
fn a_region_is_the_natural_loop_of_its_header() {
    let mut g = Graph::new()
        .block(1, 4, &[2], &[0, 3])
        .block(2, 3, &[3, 4], &[1])
        .block(3, 2, &[1], &[2])
        .back_edge(1);
    assert_eq!(g.form(1), (vec![1, 2, 3], region(&[1, 2, 3], 9, 3, 0)));
    // Breadth first, the trigger's own PC not looked up again; a single exit also looks up the block after its
    // block (a call's return site, untranslated here).
    assert_eq!(g.looked, [pc(1) + 8, pc(2), pc(3), pc(4), pc(3) + 4]);
}

/// Visited blocks that do not lead back are not members (an exit path that leaves the loop for good).
#[test]
fn blocks_that_do_not_lead_back_are_not_members() {
    let mut g = Graph::new()
        .block(1, 2, &[2, 3], &[0, 2])
        .block(2, 2, &[1], &[1])
        .block(3, 2, &[4], &[1])
        .block(4, 2, &[], &[3])
        .back_edge(1);
    assert_eq!(g.form(1), (vec![1, 2], region(&[1, 2], 4, 2, 0)));
}

/// Nesting: the inner header (back-edge bit) ends the walk of the outer one, which then has no cycle; the inner
/// loop forms its own region and ends at the outer latch, which does not lead back to it.
#[test]
fn inner_headers_end_the_walk_and_form_first() {
    // 1: outer header, 2: inner header, 3: inner latch, 4: outer latch.
    let mut g = Graph::new()
        .block(1, 2, &[2], &[0, 4])
        .block(2, 2, &[3], &[1, 3])
        .block(3, 2, &[2, 4], &[2])
        .block(4, 2, &[1, 5], &[3])
        .back_edge(1)
        .back_edge(2);
    // The outer header 1 is its latch candidate (bit, exits to 2), explained by the outer latch 4 above it.
    let inner = LoopRegionStats {
        latch_inner: 1,
        ..region(&[2, 3], 4, 2, 0)
    };
    assert_eq!(g.form(2), (vec![2, 3], inner));
    let mut g = g.member(2, 2).member(3, 2);
    // The outer header's walk ends at the inner region: no edge back.
    assert_eq!(g.form(1), (vec![], none(0)));
    assert_eq!(g.looked, [pc(1) + 4, pc(2)]);
}

/// The partition: a member of another region ends the walk, even without the back-edge bit.
#[test]
fn members_of_other_regions_end_the_walk() {
    let mut g = Graph::new()
        .block(1, 2, &[2, 3], &[0, 3])
        .block(2, 2, &[1], &[1])
        .block(3, 2, &[1], &[1])
        .back_edge(1)
        .member(3, 7);
    assert_eq!(g.form(1), (vec![1, 2], region(&[1, 2], 4, 2, 0)));
}

/// The cut at formation: a member entered from outside the region is left out, and so is every member it leaves
/// without a way back or without its predecessors. The trigger is outside-entered too: no rotation.
#[test]
fn side_entered_members_are_cut_with_what_depends_on_them() {
    // 1 -> 2 -> 3 -> 1; 2 is entered from block 9 too, 3 only from 2.
    let mut g = Graph::new()
        .block(1, 2, &[2], &[0, 3])
        .block(2, 2, &[3], &[1, 9])
        .block(3, 2, &[1], &[2])
        .back_edge(1);
    let several = |stats| LoopRegionStats {
        entries_several: 1,
        ..stats
    };
    assert_eq!(g.form(1), (vec![], several(none(2))));
    // With a self-loop at the header, the header alone stays a region.
    let mut g = Graph::new()
        .block(1, 2, &[2, 1], &[0, 3])
        .block(2, 2, &[3], &[1, 9])
        .block(3, 2, &[1], &[2])
        .back_edge(1);
    assert_eq!(g.form(1), (vec![1], several(region(&[1], 2, 1, 2))));
}

/// "Many" predecessors cut a member; the header's own predecessors do not matter.
#[test]
fn a_member_with_many_predecessors_is_cut_but_not_the_header() {
    let mut g = Graph::new()
        .block(1, 2, &[2, 3], &[0, 2, 9])
        .block(2, 2, &[1], &[1])
        .block(3, 2, &[1], &[1, 2, 5])
        .back_edge(1);
    let stats = LoopRegionStats {
        entries_several: 1,
        ..region(&[1, 2], 4, 2, 1)
    };
    assert_eq!(g.form(1), (vec![1, 2], stats));
}

/// The cap: at most `MAX_MEMBERS` blocks and `MAX_INSTRS` instructions are visited; a block that does not fit is a
/// chained exit, and a loop that closes only beyond the cap is no region.
#[test]
fn the_cap_bounds_the_walk() {
    // A ring of MAX_MEMBERS + 1 one-instruction blocks: it does not close within MAX_MEMBERS.
    let n = u32::try_from(MAX_MEMBERS).unwrap() + 1;
    let mut g = Graph::new();
    for i in 1..=n {
        let next = if i == n { 1 } else { i + 1 };
        let prev = if i == 1 { n } else { i - 1 };
        g = g.block(i, 1, &[next], &[prev]);
    }
    let mut g = g.back_edge(1);
    assert_eq!(g.form(1), (vec![], none(0)));
    // Each visited block looks up the block after it and its exit; the last one's exit does not fit.
    let exits: Vec<u32> = g
        .looked
        .iter()
        .copied()
        .filter(|&at| at % 0x100 == 0)
        .collect();
    assert_eq!(exits, (2..=n).map(pc).collect::<Vec<_>>());
    // Instructions: the third block would pass MAX_INSTRS; the region closes through the short arm.
    let third = MAX_INSTRS - 20 + 1;
    let mut g = Graph::new()
        .block(1, 10, &[2, 4], &[0, 3, 4])
        .block(2, 10, &[3], &[1])
        .block(3, third, &[1], &[2])
        .block(4, 10, &[1], &[1])
        .back_edge(1);
    assert_eq!(g.form(1), (vec![1, 4], region(&[1, 4], 20, 2, 0)));
}

/// Untranslated targets end the walk.
#[test]
fn untranslated_blocks_end_the_walk() {
    let mut g = Graph::new()
        .block(1, 2, &[2, 6], &[0, 2])
        .block(2, 2, &[1, 7], &[1])
        .back_edge(1);
    assert_eq!(g.form(1), (vec![1, 2], region(&[1, 2], 4, 2, 0)));
    assert_eq!(g.looked, [pc(2), pc(6), pc(7)]);
}

/// Compiled targets end the walk; an attempt that forms nothing after reaching one counts `entry_compiled`.
#[test]
fn compiled_blocks_end_the_walk() {
    let mut g = Graph::new()
        .block(1, 2, &[2, 6], &[0, 2])
        .block(2, 2, &[1], &[1])
        .block(6, 2, &[1], &[1])
        .back_edge(1)
        .compiled(6);
    assert_eq!(g.form(1), (vec![1, 2], region(&[1, 2], 4, 2, 0)));
    let mut g = g.compiled(2);
    let stats = LoopRegionStats {
        entry_compiled: 1,
        ..none(0)
    };
    assert_eq!(g.form(1), (vec![], stats));
}

/// The crc32 shape: the loop calls a leaf (`bl`; the callee's `bx lr` returns to the block after the call). The
/// callee is a copy in the return site's context, its return a guarded internal edge; the return site is an owned
/// member that closes the loop.
#[test]
fn a_return_to_the_call_site_is_a_guarded_edge() {
    // 1: `bl 5`, 2: the return site (back to 1 or out to 3), 5: the leaf, returning through `bx lr`.
    let mut g = Graph::new()
        .block(1, 2, &[5], &[0, 2])
        .block(2, 3, &[1, 3], &[5])
        .block(5, 4, &[], &[1])
        .back_edge(1)
        .ends_at(1, 2)
        .indirect(5);
    let stats = LoopRegionStats {
        copies: 1,
        guarded_edges: 1,
        ..region(&[1, 2], 9, 3, 0)
    };
    assert_eq!(g.form(1), (vec![1, 2], stats));
    // The callee's back-edge bit does not stop a call (a lower callee: BL is a jump).
    let mut g = g.back_edge(5);
    assert_eq!(g.form(1), (vec![1, 2], stats));
    // A return site that is not entered from the callee: the walk ends at the return (a chained exit).
    let mut g = Graph::new()
        .block(1, 2, &[5], &[0, 2])
        .block(2, 3, &[1, 3], &[6])
        .block(5, 4, &[], &[1])
        .block(6, 1, &[], &[])
        .back_edge(1)
        .ends_at(1, 2)
        .indirect(5)
        .indirect(6);
    assert_eq!(g.form(1), (vec![], none(0)));
}

/// A call is confirmed only by a return site that was entered from an indirect exit; otherwise its exit is a jump,
/// and an indirect exit outside a call context (the loop's own function return, a table, a function pointer)
/// is not followed.
#[test]
fn unconfirmed_calls_are_jumps() {
    // 2 is entered from 4, which leaves through a constant exit: 1 -> 5 is a jump to an owned 5.
    let unconfirmed = |g: Graph| {
        let mut g = g
            .block(1, 2, &[5], &[0, 2])
            .block(2, 3, &[1, 3], &[4])
            .block(4, 1, &[2], &[])
            .block(5, 4, &[], &[1])
            .back_edge(1)
            .ends_at(1, 2)
            .indirect(5);
        let stats = LoopRegionStats {
            calls_unconfirmed: 1,
            ..none(0)
        };
        assert_eq!(g.form(1), (vec![], stats));
        assert_eq!(g.looked, [pc(2), pc(5)]);
        g
    };
    let g = unconfirmed(Graph::new());
    // A compiled return site confirms nothing either.
    unconfirmed(g.indirect(4).compiled(2));
}

/// Two call sites of one callee: a copy per return site, each return guarded; a callee with two returns joins
/// one return site twice.
#[test]
fn a_shared_callee_is_copied_per_call_site() {
    // 1: `bl 5` returning to 2, 2: `bl 5` returning to 3, 3: back to 1.
    let mut g = Graph::new()
        .block(1, 2, &[5], &[0, 3])
        .block(2, 2, &[5], &[5])
        .block(3, 2, &[1, 4], &[5])
        .block(5, 4, &[], &[1, 2])
        .back_edge(1)
        .ends_at(1, 2)
        .ends_at(2, 3)
        .indirect(5);
    let stats = LoopRegionStats {
        copies: 2,
        guarded_edges: 2,
        ..region(&[1, 2, 3], 14, 5, 0)
    };
    assert_eq!(g.form(1), (vec![1, 2, 3], stats));
    // 5 branches to its two returns 6 and 7, both observed at the return site.
    let mut g = Graph::new()
        .block(1, 2, &[5], &[0, 2])
        .block(2, 2, &[1, 3], &[6, 7])
        .block(5, 1, &[6, 7], &[1])
        .block(6, 1, &[], &[5])
        .block(7, 1, &[], &[5])
        .back_edge(1)
        .ends_at(1, 2)
        .indirect(6)
        .indirect(7);
    let stats = LoopRegionStats {
        copies: 3,
        guarded_edges: 2,
        ..region(&[1, 2], 7, 6, 0)
    };
    assert_eq!(g.form(1), (vec![1, 2], stats));
    // Two blocks that end at the same return site (4 starts inside 1: a branch to its call) share the copy.
    let mut g = Graph::new()
        .block(1, 2, &[5], &[0, 2])
        .block(2, 2, &[1, 4], &[5])
        .block(4, 1, &[5], &[2])
        .block(5, 1, &[], &[1, 4])
        .back_edge(1)
        .ends_at(1, 2)
        .ends_at(4, 2)
        .indirect(5);
    let stats = LoopRegionStats {
        copies: 1,
        guarded_edges: 1,
        ..region(&[1, 2, 4], 6, 5, 0)
    };
    assert_eq!(g.form(1), (vec![1, 2, 4], stats));
}

/// The return-site depth is 1: a call inside a copy ends the walk; so do a call to the trigger (recursion), to a
/// compiled callee, to a member of another region, to an untranslated callee, and a callee or return site beyond
/// the cap or with the back-edge bit.
#[test]
fn calls_that_end_the_walk() {
    // 1: `bl 5` returning to 2; 5: `bl 6` returning to 7 (entered from the indirect exit of 6).
    let base = || {
        Graph::new()
            .block(1, 2, &[5], &[0, 2])
            .block(2, 3, &[1, 3], &[5, 7])
            .block(5, 4, &[6], &[1])
            .block(6, 1, &[], &[5])
            .block(7, 1, &[], &[6])
            .back_edge(1)
            .ends_at(1, 2)
            .ends_at(5, 7)
            .indirect(6)
            .indirect(7)
    };
    let ended = |stats| (vec![], stats);
    let depth = LoopRegionStats {
        calls_depth: 1,
        ..none(0)
    };
    assert_eq!(base().form(1), ended(depth));
    let recursive = LoopRegionStats {
        calls_recursive: 1,
        ..none(0)
    };
    let mut g = base().block(1, 2, &[1], &[0, 2]).ends_at(1, 2);
    assert_eq!(g.form(1), ended(recursive));
    let compiled = LoopRegionStats {
        calls_compiled: 1,
        ..none(0)
    };
    assert_eq!(base().compiled(5).form(1), ended(compiled));
    assert_eq!(base().member(5, 9).form(1), ended(none(0)));
    let mut g = base().block(1, 2, &[8], &[0, 2]).ends_at(1, 2);
    assert_eq!(g.form(1), ended(none(0)));
    let mut g = base().block(5, MAX_INSTRS, &[], &[1]).indirect(5);
    assert_eq!(g.form(1), ended(none(0)));
    let mut g = base().block(5, 4, &[], &[1]).indirect(5).back_edge(2);
    assert_eq!(g.form(1), ended(none(0)));
    let mut g = base()
        .block(5, 4, &[], &[1])
        .indirect(5)
        .block(2, MAX_INSTRS, &[1, 3], &[5]);
    assert_eq!(g.form(1), ended(none(0)));
}

/// The S1 list walk (`core_bench_list`): P -> T, T <-> B, the bit on B (T above it). T dominates the loop, so the
/// region is entered at T, with nothing cut.
#[test]
fn a_rotated_loop_is_entered_at_its_single_outside_entered_member() {
    // 1: P, 2: B (trigger), 3: T (back to B or out to 4).
    let rotated = |stats| LoopRegionStats {
        rotated: 1,
        ..stats
    };
    let mut g = Graph::new()
        .block(1, 1, &[3], &[])
        .block(2, 3, &[3], &[3])
        .block(3, 4, &[2, 4], &[1, 2])
        .back_edge(2);
    assert_eq!(g.form(2), (vec![3, 2], rotated(region(&[3, 2], 7, 2, 0))));
    // T with many predecessors.
    let mut g = g.block(3, 4, &[2, 4], &[1, 2, 5, 6]);
    assert_eq!(g.form(2), (vec![3, 2], rotated(region(&[3, 2], 7, 2, 0))));
    // A body of two blocks: B -> C -> T.
    let mut g = Graph::new()
        .block(2, 3, &[5], &[3])
        .block(5, 1, &[3], &[2])
        .block(3, 4, &[2, 4], &[1, 5])
        .back_edge(2);
    assert_eq!(
        g.form(2),
        (vec![3, 2, 5], rotated(region(&[3, 2, 5], 8, 3, 0)))
    );
}

/// Outside entries at two members (B among them, or two others): the cut applies, headed at B (no rotation).
#[test]
fn several_outside_entered_members_are_cut() {
    let several = LoopRegionStats {
        entries_several: 1,
        ..none(1)
    };
    let mut g = Graph::new()
        .block(2, 3, &[3], &[3, 7])
        .block(3, 4, &[2, 4], &[1, 2])
        .back_edge(2);
    assert_eq!(g.form(2), (vec![], several));
    let mut g = Graph::new()
        .block(2, 3, &[3], &[5])
        .block(3, 4, &[5, 4], &[1, 2])
        .block(5, 1, &[2], &[3, 6])
        .back_edge(2);
    let several = LoopRegionStats { cut: 2, ..several };
    assert_eq!(g.form(2), (vec![], several));
}

/// The S1 loop 2 shape: T is entered from pre-headers P1 and P2 and from P3 placed after the loop, so T has the
/// back-edge bit too; T <-> B with the bit on B. From B, T is the latch candidate: kept as the region's entry. From
/// T first, B is explained inside (T above it exits to it): dropped, nothing forms; then B's attempt forms [T, B].
#[test]
fn a_latch_with_the_back_edge_bit_heads_its_loop() {
    // 2: B (`cbz` to 9), 3: T (back to B or out to 8); T's predecessors 1, 4 and 7 (many).
    let mut g = Graph::new()
        .block(2, 2, &[3, 9], &[3])
        .block(3, 4, &[2, 8], &[1, 4, 7])
        .back_edge(2)
        .back_edge(3);
    let kept = LoopRegionStats {
        rotated: 1,
        latch_kept: 1,
        ..region(&[3, 2], 6, 2, 0)
    };
    let inner = LoopRegionStats {
        latch_inner: 1,
        ..none(0)
    };
    assert_eq!(g.form(3), (vec![], inner));
    assert_eq!(g.form(2), (vec![3, 2], kept));
}

/// A latch candidate explained inside the loop is an inner header: a self-loop, or a visited block at or above it
/// that exits to it. The result equals the walk without the exception.
#[test]
fn an_explained_latch_is_dropped() {
    let inner = |stats| LoopRegionStats {
        latch_inner: 1,
        ..stats
    };
    // 1: B, a self-loop that also exits to X = 2; X loops on itself and exits to B.
    let mut g = Graph::new()
        .block(1, 2, &[1, 2], &[0, 1, 2])
        .block(2, 2, &[2, 1], &[1, 2])
        .back_edge(1)
        .back_edge(2);
    assert_eq!(g.form(1), (vec![1], inner(region(&[1], 2, 1, 0))));
    // 1: B -> X = 2 and B -> Y = 3; Y -> X and Y -> B: Y (above X) explains X's bit.
    let mut g = Graph::new()
        .block(1, 2, &[2, 3], &[0, 3])
        .block(2, 2, &[1], &[1, 3])
        .block(3, 2, &[2, 1], &[1])
        .back_edge(1)
        .back_edge(2);
    assert_eq!(g.form(1), (vec![1, 3], inner(region(&[1, 3], 4, 2, 0))));
}

/// The latch candidate does not count against the cap during the visit: a region at exactly the cap stays as it
/// is, and the candidate is dropped (the loop with it is too large). When B is outside-entered too, the candidate
/// is cut and the result equals the walk without it.
#[test]
fn a_latch_that_would_not_head_its_loop_is_dropped() {
    let members = u32::try_from(MAX_MEMBERS).unwrap();
    let instrs = MAX_INSTRS / members;
    // A ring 1 -> 2 -> .. -> 8 -> 1 at the cap; 1 also exits to X = 20 (bit), which exits to 1.
    let mut g = Graph::new().block(1, instrs, &[20, 2], &[members, 20]);
    for i in 2..=members {
        let next = if i == members { 1 } else { i + 1 };
        g = g.block(i, instrs, &[next], &[i - 1]);
    }
    let mut g = g.block(20, 1, &[1], &[30]).back_edge(1).back_edge(20);
    let ring: Vec<u32> = (1..=members).collect();
    let cap = LoopRegionStats {
        latch_cap: 1,
        ..region(&ring, u64::from(MAX_INSTRS), u64::from(members), 0)
    };
    assert_eq!(g.form(1), (ring, cap));
    // The loop-2 shape with B entered from 5 as well.
    let mut g = Graph::new()
        .block(2, 2, &[3, 9], &[3, 5])
        .block(3, 4, &[2, 8], &[1, 4, 7])
        .back_edge(2)
        .back_edge(3);
    let cut = LoopRegionStats {
        latch_cut: 1,
        ..none(0)
    };
    assert_eq!(g.form(2), (vec![], cut));
}

/// Only an owned block that exits to the trigger is a latch candidate, and only the first: a block with the bit in
/// a callee copy (a shared return tail) or one that exits elsewhere stops the walk, and a second candidate is
/// counted and stops it too.
#[test]
fn only_the_first_owned_latch_of_the_trigger_is_a_candidate() {
    // 1: `bl 5` returning to 2; the callee 5 jumps to its tail 6 (bit, exits to 1 as well).
    let mut g = Graph::new()
        .block(1, 2, &[5], &[0, 2])
        .block(2, 3, &[1, 3], &[6])
        .block(5, 1, &[6], &[1])
        .block(6, 1, &[1, 7], &[5, 8])
        .back_edge(1)
        .back_edge(6)
        .ends_at(1, 2)
        .indirect(6);
    assert_eq!(g.form(1), (vec![], none(0)));
    // 1: B -> 2 (bit, exits to 3 only) and 1 -> 3 -> 1.
    let mut g = Graph::new()
        .block(1, 2, &[2, 3], &[0, 3])
        .block(2, 1, &[3], &[1, 9])
        .block(3, 1, &[1], &[1])
        .back_edge(1)
        .back_edge(2);
    assert_eq!(g.form(1), (vec![1, 3], region(&[1, 3], 3, 2, 0)));
    // 1: B -> 2 and B -> 3, both with the bit and exits to 1: 2 is the candidate (cut: B is entered from 3).
    let mut g = Graph::new()
        .block(1, 2, &[2, 3], &[2, 3])
        .block(2, 1, &[1], &[1, 9])
        .block(3, 1, &[1], &[1, 9])
        .back_edge(1)
        .back_edge(2)
        .back_edge(3);
    let several = LoopRegionStats {
        latches_several: 1,
        latch_cut: 1,
        ..none(0)
    };
    assert_eq!(g.form(1), (vec![], several));
}

#[test]
fn predecessors_keep_two_slots_then_many() {
    let one = Preds::default().with(4).with(4);
    assert_eq!(one.0, [4, super::FREE]);
    let p = one.with(5);
    assert_eq!(p.0, [4, 5]);
    assert!(p.has(5) && !p.has(6));
    assert!(p.within(|i| i == 4 || i == 5));
    assert!(!p.within(|i| i == 4));
    assert!(p.any(|i| i == 5) && !p.any(|i| i == 6));
}

#[test]
fn a_third_predecessor_makes_many() {
    let many = Preds::default().with(4).with(5).with(4).with(6);
    assert_eq!(many.0, [super::MANY; 2]);
    assert!(many.has(7));
    assert_eq!(many.with(7), many);
    assert!(!many.within(|_| true));
    assert!(!many.any(|_| true));
    assert!(Preds::default().within(|_| false));
}

#[test]
fn a_missed_header_has_the_back_edge_bit_no_region_and_fewer_runs_than_the_threshold() {
    let bit = Seen {
        back_edge: true,
        ..Seen::default()
    };
    assert!(bit.missed(super::REGION_THRESHOLD - 1));
    assert!(!bit.missed(super::REGION_THRESHOLD));
    assert!(!Seen::default().missed(0));
    let member = Seen {
        region: Some(3),
        ..bit
    };
    assert!(!member.missed(0));
}

const fn edge(from: usize, to: usize, guarded: bool) -> Edge {
    Edge { from, to, guarded }
}

const fn block(idx: u32) -> RegionBlock<()> {
    RegionBlock { idx, unit: () }
}

/// The region the lowering gets: its blocks in visit order with the entry first (owned members and callee copies)
/// and the edges between them by position.
#[test]
fn a_region_lists_its_blocks_entry_first_and_its_edges_by_position() {
    // The crc32 shape: 1 calls the leaf 5 (a copy), which returns to 2 (guarded), which loops back to 1.
    let mut g = Graph::new()
        .block(1, 2, &[5], &[0, 2])
        .block(2, 3, &[1, 3], &[5])
        .block(5, 4, &[], &[1])
        .back_edge(1)
        .ends_at(1, 2)
        .indirect(5);
    let calls = Region {
        entry: block(1),
        rest: vec![(block(5), false), (block(2), true)],
        edges: vec![edge(0, 1, false), edge(1, 2, true), edge(2, 0, false)],
    };
    assert_eq!(g.formed(1).0, Some(calls));
    // A rotated loop: the trigger 2 is visited first, the entry 3 comes first.
    let mut g = Graph::new()
        .block(1, 1, &[3], &[])
        .block(2, 3, &[3], &[3])
        .block(3, 4, &[2, 4], &[1, 2])
        .back_edge(2);
    let rotated = Region {
        entry: block(3),
        rest: vec![(block(2), true)],
        edges: vec![edge(1, 0, false), edge(0, 1, false)],
    };
    assert_eq!(g.formed(2).0, Some(rotated));
}
