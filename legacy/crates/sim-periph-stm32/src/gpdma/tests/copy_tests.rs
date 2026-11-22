//! The bulk copy of a batch (specs/architecture/dma-batch.md "Memory side", migration step 3): which batches ask the
//! bus for `Bus::copy` and which make their items one by one, and that a bus with copy support leaves the model and
//! the memory as a bus without it does. The harness's test memory makes every beat through its routed write, so
//! these tests call the catch-up's slots on a model detached from a harness ([`super::detached`]), with a bus of
//! their own.

use super::{Rig, SRAM, SWREQ, TCIE, at, detached, start, state, tr1};
use crate::gpdma::transfer::Making;
use proptest::prelude::*;
use sim_periph::{Bus, BusError, Instant, MasterAccess};
use sim_types::Addr;
use std::collections::BTreeMap;

const SRC: u32 = SRAM;
const DST: u32 = 0x2000_4000;
const SINC: u32 = 1 << 3;
const DINC: u32 = 1 << 19;
const SAP: u32 = 1 << 14;
const DAP: u32 = 1 << 30;

/// A bus of bytes that ignores time. With `copying` it offers `Bus::copy` (refusing overlapping spans, as the machine
/// does) and records the calls; without it `copy` is the default `false`. It records the port index of every read,
/// write, and copy.
#[derive(Default)]
struct ByteBus {
    bytes: BTreeMap<u32, u8>,
    copying: bool,
    copies: Vec<(u32, u32, u32)>,
    items: usize,
    ports: Vec<(char, usize)>,
}

impl ByteBus {
    fn new(copying: bool) -> Self {
        let bytes = (0..0x400)
            .map(|i| (SRC + i, u8::try_from((i * 7 + 3) % 256).unwrap_or(0)))
            .collect();
        Self {
            bytes,
            copying,
            ..Self::default()
        }
    }
}

impl Bus for ByteBus {
    fn read(&mut self, port: usize, a: MasterAccess) -> Result<u32, BusError> {
        self.ports.push(('r', port));
        self.items += 1;
        Ok((0..a.size.bytes()).fold(0, |v, i| {
            v | u32::from(self.bytes.get(&(a.addr.get() + i)).copied().unwrap_or(0)) << (8 * i)
        }))
    }

    fn write(&mut self, port: usize, a: MasterAccess, value: u32) -> Result<(), BusError> {
        self.ports.push(('w', port));
        self.items += 1;
        for i in 0..a.size.bytes() {
            self.bytes
                .insert(a.addr.get() + i, (value >> (8 * i)).to_le_bytes()[0]);
        }
        Ok(())
    }

    fn copy(&mut self, port: usize, (src, dst): (Addr, Addr), len: u32, _at: Instant) -> bool {
        self.ports.push(('c', port));
        let (s, d) = (src.get(), dst.get());
        if !self.copying || s < d + len && d < s + len {
            return false;
        }
        for i in 0..len {
            let byte = self.bytes.get(&(s + i)).copied().unwrap_or(0);
            self.bytes.insert(d + i, byte);
        }
        self.copies.push((s, d, len));
        true
    }
}

/// Channel 3 (software request) with `tr1`, `bytes` bytes from `SRC` to `dar`, caught up batched at cycle 60 (and 61
/// when `more`), on `bus`; the model's state and the bus afterwards.
fn caught_up(tr1: u32, (bytes, dar): (u32, u32), cycles: &[u64], bus: &mut ByteBus) -> String {
    let mut r = Rig::new(false);
    start(&mut r, 3, (tr1, SWREQ, bytes, SRC, dar), TCIE);
    let mut g = detached(&r);
    for &n in cycles {
        g.run_slots(at(n), Making::Batched, bus);
    }
    state(&g)
}

/// The words of `bus` from `addr`.
fn memory(bus: &ByteBus, addr: u32, len: u32) -> Vec<u8> {
    (addr..addr + len)
        .map(|a| bus.bytes.get(&a).copied().unwrap_or(0))
        .collect()
}

/// Equal widths with both addresses incremented are copied by the bus: the pairs of a read and a write of the
/// batch as one call, an odd slot left over as a read; the same state and bytes as without copy support.
#[test]
fn equal_widths_with_incrementing_addresses_use_the_bus_copy() {
    for width in 0..3 {
        let mut with = ByteBus::new(true);
        let state = caught_up(tr1(width, width), (0x100, DST), &[41], &mut with);
        let mut without = ByteBus::new(false);
        assert_eq!(
            state,
            caught_up(tr1(width, width), (0x100, DST), &[41], &mut without)
        );
        // 41 slots: 20 pairs and the read of the next item.
        assert_eq!(with.copies, [(SRC, DST, 20 << width)], "width {width}");
        assert_eq!(with.items, 1);
        assert_eq!(with.bytes, without.bytes);
        assert!(without.copies.is_empty() && without.items == 41);
    }
}

/// A conversion, a fixed address and a bus that refuses make the items one by one (a refusal does not ask again in
/// the batch), with the same result.
#[test]
fn other_shapes_and_a_refusing_bus_use_the_item_loop() {
    let shapes = [
        ("widths", tr1(2, 1)),
        ("fixed source", tr1(2, 2) & !SINC),
        ("fixed destination", tr1(2, 2) & !DINC),
    ];
    for (what, tr1) in shapes {
        let mut with = ByteBus::new(true);
        let state = caught_up(tr1, (0x100, DST), &[41], &mut with);
        let mut without = ByteBus::new(false);
        assert_eq!(state, caught_up(tr1, (0x100, DST), &[41], &mut without));
        assert!(with.copies.is_empty(), "{what}");
        assert_eq!(with.bytes, without.bytes, "{what}");
    }
    let mut refusing = ByteBus::new(false);
    caught_up(tr1(2, 2), (0x100, DST), &[41], &mut refusing);
    assert_eq!(refusing.items, 41, "one by one");
}

/// A plain byte copy is one bulk copy only where both sides are on one port (GPDMA-084-master-ports, dma-batch.md
/// "Memory side"): with `SAP` = 1 and `DAP` = 0 the batch asks no copy, its reads leave on port 1 and its writes on
/// port 0; with `SAP` = `DAP` = 1 the copy is asked on port 1.
#[test]
fn a_bulk_copy_needs_both_sides_on_one_port() {
    let mut split = ByteBus::new(true);
    caught_up(tr1(2, 2) | SAP, (0x100, DST), &[41], &mut split);
    assert!(split.copies.is_empty(), "no bulk copy across ports");
    let kinds = |bus: &ByteBus, kind| {
        let ports = bus.ports.iter().filter(|&&(k, _)| k == kind);
        ports.map(|&(_, port)| port).collect::<Vec<_>>()
    };
    assert_eq!(kinds(&split, 'r'), [1; 21], "the reads on SAP's port");
    assert_eq!(kinds(&split, 'w'), [0; 20], "the writes on DAP's port");
    assert!(kinds(&split, 'c').is_empty(), "no copy asked");
    let mut one = ByteBus::new(true);
    caught_up(tr1(2, 2) | SAP | DAP, (0x100, DST), &[41], &mut one);
    assert_eq!(one.copies, [(SRC, DST, 80)], "20 words in one copy");
    assert_eq!(kinds(&one, 'c'), [1], "asked on port 1");
}

/// A queued item at the start of a batch is written through the bus before the pairs are copied; overlapping spans
/// make no bulk copy (the items go one by one, exact on overlap).
#[test]
fn a_queued_item_is_written_before_the_copy() {
    let mut with = ByteBus::new(true);
    // Slot 1 reads; the catch-up at 2 makes the write; the next at 40 starts with the FIFO empty.
    let cycles = [2, 3, 40];
    let state = caught_up(tr1(2, 2), (0x100, DST), &cycles, &mut with);
    let mut without = ByteBus::new(false);
    assert_eq!(
        state,
        caught_up(tr1(2, 2), (0x100, DST), &cycles, &mut without)
    );
    assert_eq!(with.bytes, without.bytes);
    let overlap = SRC + 0x80;
    let mut with = ByteBus::new(true);
    caught_up(tr1(2, 2), (0x100, overlap), &[41], &mut with);
    assert!(with.copies.is_empty(), "overlap is made slot by slot");
}

proptest! {
    /// Over random shapes (widths, increments, conversion, length, destination apart or overlapping) and catch-up
    /// points: a bus with copy support leaves the model's state and every byte as a bus without it.
    #[test]
    fn a_bus_copy_leaves_what_the_item_loop_leaves(
        (sdw, ddw, pam, inc) in (0_u32..3, 0_u32..3, 0_u32..2, 0_u32..4),
        (bytes, apart) in (1_u32..0x100, prop::bool::weighted(0.8)),
        cycles in prop::collection::vec(1_u64..120, 1..5),
    ) {
        let tr1 = (inc >> 1) << 19 | ddw << 16 | pam << 11 | (inc & 1) << 3 | sdw;
        let sw = 1 << sdw;
        let shape = ((bytes / sw).max(1) * sw, if apart { DST } else { SRC + 0x40 });
        let mut at = 0;
        let cycles: Vec<u64> = cycles.iter().map(|c| { at += c; at }).collect();
        let (mut with, mut without) = (ByteBus::new(true), ByteBus::new(false));
        let a = caught_up(tr1, shape, &cycles, &mut with);
        let b = caught_up(tr1, shape, &cycles, &mut without);
        prop_assert_eq!(a, b);
        prop_assert_eq!(memory(&with, SRC, 0x4400), memory(&without, SRC, 0x4400));
    }
}
