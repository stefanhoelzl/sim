//! L0 tests of the GPDMA1 model: the parts the L3 requirement tests (tests/gpdma) do not reach, on a [`Harness`]
//! with its routed test memory (`Harness::accesses`), and on a model detached from one where a test needs a bus of
//! its own ([`detached`]).
//!
//! The harness's build batches the deferred beats; its `.per_beat()` build is the reference configuration
//! (testing.md "Equivalence tests"): [`equivalent`] runs a script on both.

use super::*;
use crate::gpdma::arbiter::Priorities;
use crate::gpdma::cfg::{Cfg, prio};
use proptest::prelude::*;
use sim_iface::DmaRequest;
use sim_machine::{Harness, Memory, Partner};
use sim_periph::access::{NeutralAttrs, Request};
use sim_periph::describe::{InputHandle, OutputHandle};
use sim_periph::model::{Description as _, Reply};
use sim_periph::{BusError, Freq, MasterAccess, SimDuration, Size};
use std::collections::BTreeMap;

mod copy_tests;
mod noted_tests;
mod port_tests;

/// Where the harness places the GPDMA's registers (GPDMA1, RM0456 r7 Table 4).
const BASE: u32 = 0x4002_0000;
/// The harness's memory: 128 KiB of test memory at `SRAM`.
const SRAM: u32 = 0x2000_0000;
const SRAM_SIZE: u32 = 0x2_0000;

/// The register of channel `x` at `off` in the channel block.
const fn ch(x: u32, off: u32) -> u32 {
    BASE + 0x50 + 0x80 * x + off
}

/// Channel `n`.
fn x(n: usize) -> Channel {
    Channel::from_index(n).expect("a channel")
}

/// One cycle of the 4 MHz clock, in picoseconds.
const C: u64 = 250_000;

/// The instant of cycle `n` of the clock.
const fn at(n: u64) -> Instant {
    Instant::from_ps(n * C)
}

/// The instant half a cycle after cycle `n`.
const fn mid(n: u64) -> Instant {
    Instant::from_ps(n * C + C / 2)
}

/// `CxCR` bits.
const EN: u32 = 1;
const SUSP: u32 = 1 << 2;
const TCIE: u32 = 1 << 8;
const HTIE: u32 = 1 << 9;
/// `CxTR2`: software request; destination request with `REQSEL`.
const SWREQ: u32 = 1 << 9;
const DREQ: u32 = 1 << 10;
/// The TIM2 update request (`REQSEL`, RM0456 r7 Table 137).
const TIM2_UPD: u32 = 60;
/// The request lines the tests drive.
const LINES: [usize; 3] = [0, 60, 61];

/// `CxTR1` with source and destination widths (`log2` bytes), both addresses incremented.
const fn tr1(sdw: u32, ddw: u32) -> u32 {
    (1 << 19) | (ddw << 16) | (1 << 3) | sdw
}

/// A GPDMA at [`BASE`] on a 4 MHz clock with the test memory at [`SRAM`], and the handles of its ports.
struct Rig {
    h: Harness,
    clock: InputHandle<Gpdma, Clock>,
    reset: InputHandle<Gpdma, Reset>,
    irq: Vec<OutputHandle<Gpdma, Level>>,
    lines: Vec<Partner<Gpdma, Handshake<DmaRequest>>>,
}

impl Rig {
    /// The batched build, or the reference configuration (`per_beat`).
    fn new(per_beat: bool) -> Self {
        Self::with_memory(per_beat, &[(SRAM, SRAM_SIZE)])
    }

    /// As [`Rig::new`], with the memories `memories` (base, size): an address between them is a bus error.
    fn with_memory(per_beat: bool, memories: &[(u32, u32)]) -> Self {
        let gpdma = Gpdma::default();
        let (clock, reset) = (gpdma.clock(), gpdma.reset());
        let irq = (0..16).map(|n| gpdma.irq(n)).collect();
        let req: Vec<_> = LINES.iter().map(|&n| gpdma.req(n)).collect();
        let mut b = Harness::default().at(BASE, gpdma);
        for &(base, size) in memories {
            b = b.at(base, Memory::new(size));
        }
        if per_beat {
            b = b.per_beat();
        }
        let h = b.build().expect("the harness builds");
        let lines = req.iter().map(|r| h.partner(r)).collect();
        let mut r = Self {
            h,
            clock,
            reset,
            irq,
            lines,
        };
        r.clock_mhz(4);
        r
    }

    /// Runs the clock at `mhz` MHz from now on, its edges continuing.
    fn clock_mhz(&mut self, mhz: u64) {
        self.h.clock(&self.clock, Freq::hz(mhz * 1_000_000).ok());
    }

    /// Drives request line `line` (one of [`LINES`]).
    fn request(&mut self, line: usize, level: Level) {
        let i = LINES
            .iter()
            .position(|&l| l == line)
            .expect("a driven line");
        self.h
            .drive(self.lines[i].output(), DmaRequest::from(level));
    }

    /// Drives the reset input.
    fn drive_reset(&mut self, reset: Reset) {
        self.h.drive(&self.reset, reset);
    }

    /// Writes `value` to the register at `addr`; the write goes through.
    fn write(&mut self, addr: u32, value: u32) {
        assert_eq!(
            self.h.access(Request::write(addr, value)),
            Reply::ok(0),
            "{addr:#x}"
        );
    }

    /// Hands `f` the model.
    fn inspect<R>(&self, f: impl FnOnce(&Model) -> R) -> R {
        self.h.inspect(f)
    }

    /// Runs to cycle `n` of the clock.
    fn to(&mut self, n: u64) {
        self.h.advance_to(at(n));
    }
}

/// Configures channel `x` (`TR1`, `TR2`, `BR1`, `SAR`, `DAR`) and writes `cr` | `EN` to its `CxCR`.
fn start(r: &mut Rig, x: u32, (tr1, tr2, bytes, sar, dar): (u32, u32, u32, u32, u32), cr: u32) {
    for (off, value) in [
        (0x40, tr1),
        (0x44, tr2),
        (0x48, bytes),
        (0x4C, sar),
        (0x50, dar),
        (0x14, cr | EN),
    ] {
        r.write(ch(x, off), value);
    }
}

/// The sources and destinations of the channels in the scripts below.
const fn src(x: u32) -> u32 {
    SRAM + 0x100 * x
}
const fn dst(x: u32) -> u32 {
    SRAM + 0x1_0000 + 0x100 * x
}

/// Channel `x`, a word copy of `bytes` bytes on the requests `tr2`, enabled with `cr`.
fn start_copy(r: &mut Rig, x: u32, tr2: u32, bytes: u32, cr: u32) {
    start(r, x, (tr1(2, 2), tr2, bytes, src(x), dst(x)), cr);
}

/// Writes `cr` to channel `x`'s `CxCR`.
fn write_cr(r: &mut Rig, x: u32, cr: u32) {
    r.write(ch(x, 0x14), cr);
}

/// The warnings raised by enabling channel `x` (word copy, 4 words) after the extra writes `extra` and with the
/// enabling `CxCR` value `cr`.
fn warnings_of_enable(x: u32, extra: &[(u32, u32)], cr: u32) -> usize {
    let mut r = Rig::new(false);
    let plain = [
        (0x40, 0x000A_000A),
        (0x44, 0x200),
        (0x48, 16),
        (0x4C, SRAM),
        (0x50, SRAM + 0x1000),
    ];
    for &(off, value) in plain.iter().chain(extra) {
        r.write(ch(x, off), value);
    }
    let before = r.h.warnings().len();
    r.write(ch(x, 0x14), cr);
    r.h.warnings().len() - before
}

/// GPDMA-117-stub-feature-use: the stubbed features outside `CxTR1`/`CxTR2` raise one warning at a valid enable.
#[test]
fn stubbed_features_of_the_other_registers() {
    assert_eq!(warnings_of_enable(0, &[], 0x1), 0, "plain channel 0");
    assert_eq!(warnings_of_enable(12, &[], 0x1), 0, "plain channel 12");
    let lap = warnings_of_enable(0, &[], 0x2_0001);
    assert_eq!(
        lap, 0,
        "LAP = 1 without a linked list loads nothing (GPDMA-086-link-transfer-port)"
    );
    for (what, off, value) in [
        ("TR3", 0x54, 4),
        ("BR2", 0x58, 8),
        ("BR1 above BNDT", 0x48, 16 | 1 << 16),
        ("LLR", 0x7C, 0x100),
    ] {
        assert_eq!(
            warnings_of_enable(12, &[(off, value)], 0x1),
            1,
            "channel 12 with {what}"
        );
    }
}

/// A channel's FIFO gives its items oldest first, and once empty it is the FIFO of no items again (dma-batch.md
/// "Determinism and snapshot/restore").
#[test]
fn the_fifo_is_first_in_first_out_and_canonical() {
    let mut fifo = Fifo::default();
    for item in [1, 2, 3] {
        fifo.push(item);
    }
    fifo.pop();
    assert_eq!((fifo.front(), fifo.len()), (Some(2), 2));
    fifo.pop();
    fifo.pop();
    assert!(fifo.is_empty());
    assert_eq!(fifo, Fifo::default(), "an empty FIFO starts at slot 0");
}

/// GPDMA-054-equal-width-copy, GPDMA-055-width-conversion (RM0456 r7 Table 141): equal widths copy the item; a
/// wider destination zero-extends it (`PAM` = 00) or sign-extends it (01); a narrower one takes its low (00) or high
/// (01) bytes.
#[test]
fn an_item_converts_to_the_destination_width() {
    let cfg = |sdw: u32, ddw: u32, pam: u32| Cfg {
        tr1: ddw << 16 | pam << 11 | sdw,
        tr2: 0,
    };
    for (sdw, ddw, pam, item, written) in [
        (2, 2, 0, 0x8123_4567, 0x8123_4567),
        (0, 2, 0, 0x85, 0x85),
        (0, 2, 1, 0x85, 0xFFFF_FF85),
        (1, 2, 1, 0x7123, 0x7123),
        (2, 0, 0, 0x8123_4567, 0x67),
        (2, 1, 1, 0x8123_4567, 0x8123),
        (1, 0, 1, 0xA1B2, 0xA1),
    ] {
        let converted = cfg(sdw, ddw, pam).convert(item);
        assert_eq!(converted, written, "{sdw} to {ddw}, PAM {pam}: {item:#x}");
    }
}

#[test]
fn stubbed_features_of_the_transfer_registers() {
    let word = 0x0002_0002;
    let plain = Cfg {
        tr1: word,
        tr2: 0x200,
    };
    assert!(!plain.stubbed(), "word copy");
    for (what, tr1, tr2) in [
        ("DBL_1", word | 1 << 20, 0x200),
        ("SBX with word sources", word | 1 << 13, 0x200),
        ("DBX with word destinations", word | 1 << 26, 0x200),
        ("DHX with word destinations", word | 1 << 27, 0x200),
        ("TRIGPOL = 10", word, 0x0200_0200),
        ("BREQ with a hardware request", word, 0x0800),
    ] {
        assert!(Cfg { tr1, tr2 }.stubbed(), "{what}");
    }
    for (what, tr1, tr2) in [
        ("SBX with byte sources", 0x0002_0000 | 1 << 13, 0x200),
        ("DBX with byte destinations", 0x0000_0002 | 1 << 26, 0x200),
        (
            "DHX with half-word destinations",
            0x0001_0002 | 1 << 27,
            0x200,
        ),
        ("PAM = 10 with equal widths", word | 2 << 11, 0x200),
        ("TRIGPOL = 11", word, 0x0300_0200),
        ("BREQ with a software request", word, 0x0A00),
        ("SAP (built, GPDMA-084-master-ports)", word | 1 << 14, 0x200),
        ("DAP (built)", word | 1 << 30, 0x200),
    ] {
        assert!(!Cfg { tr1, tr2 }.stubbed(), "{what} has no effect");
    }
}

/// A byte write changes only its lane: `PRIVCFGR`, `CxCR` of an idle channel (`EN` = 0), and an array register
/// (`CxTR1`) keep the other lanes of their stored word (GPDMA-006-byte-lane-access).
#[test]
fn a_byte_write_keeps_the_other_lanes() {
    let mut r = Rig::new(false);
    for (addr, word, byte_at, byte, want) in [
        (BASE + 0x04, 0xFFFF, BASE + 0x04, 0x00, 0xFF00),
        (ch(0, 0x14), 0x00C3_7F00, ch(0, 0x14) + 1, 0x01, 0x00C3_0100),
        (ch(0, 0x40), tr1(2, 2), ch(0, 0x40) + 2, 0x01, 0x0001_000A),
    ] {
        r.write(addr, word);
        let req = Request::write(byte_at, byte).with_size(Size::Byte, Size::Byte.lanes_at(byte_at));
        assert_eq!(r.h.access(req), Reply::ok(0), "{byte_at:#x}");
        assert_eq!(
            r.h.access(Request::read(addr)),
            Reply::ok(want),
            "{addr:#x}"
        );
    }
}

/// `PRIVCFGR` stores `PRIVx` while channel x is idle and keeps it, with a warning, while it is enabled
/// (GPDMA-014-privcfgr-storage); `MISR` shows each channel's interrupt line (GPDMA-016-misr-interrupt-lines); the
/// secure registers ignore writes while TZEN = 0 (GPDMA-013-seccfgr-tzen0, GPDMA-015-rcfglockr-tzen0).
#[test]
fn the_global_registers_store_lock_and_show_the_lines() {
    let mut r = Rig::new(false);
    r.write(BASE + 0x04, 0b11);
    assert_eq!(
        r.h.access(Request::read(BASE + 0x04)),
        Reply::ok(0b11),
        "PRIVCFGR stored"
    );
    start_copy(&mut r, 1, SWREQ, 4, TCIE);
    let before = r.h.warnings().len();
    r.write(BASE + 0x04, 0b01);
    assert_eq!(
        r.h.access(Request::read(BASE + 0x04)),
        Reply::ok(0b11),
        "PRIV1 kept while enabled"
    );
    assert_eq!(
        r.h.warnings().len(),
        before + 1,
        "the locked write is reported"
    );
    r.write(BASE + 0x04, 0b111);
    assert_eq!(
        r.h.access(Request::read(BASE + 0x04)),
        Reply::ok(0b111),
        "PRIV2 of idle channel 2"
    );
    for (offset, what) in [(0x00, "SECCFGR"), (0x08, "RCFGLOCKR")] {
        r.write(BASE + offset, 1);
        assert_eq!(
            r.h.access(Request::read(BASE + offset)),
            Reply::ok(0),
            "{what}"
        );
    }
    r.to(10);
    assert_eq!(
        r.h.access(Request::read(BASE + 0x0C)),
        Reply::ok(1 << 1),
        "MISR: channel 1's TCF"
    );
    r.write(ch(1, 0x0C), 1 << 8);
    assert_eq!(
        r.h.access(Request::read(BASE + 0x0C)),
        Reply::ok(0),
        "TCF cleared"
    );
}

/// GPDMA-043-invalid-config-usef: an enable with an invalid configuration (`BNDT` = 0) sets USEF and leaves the
/// channel idle.
#[test]
fn an_invalid_configuration_sets_usef_and_leaves_the_channel_idle() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 2, SWREQ, 0, 0);
    assert_eq!(
        r.h.access(Request::read(ch(2, 0x14))),
        Reply::ok(0),
        "EN cleared"
    );
    assert_eq!(
        r.h.access(Request::read(ch(2, 0x10))),
        Reply::ok(1 << 12 | 1),
        "USEF, IDLEF"
    );
    assert_eq!(masks(&r), Masks::default());
}

/// GPDMA-023-config-locked-while-enabled: each configuration register of a linear channel (1) and of a 2D one (12)
/// stores its implemented bits while the channel is idle, and keeps its value, with a warning, while it is enabled.
#[test]
fn the_configuration_registers_are_read_only_while_enabled() {
    let registers = [
        (1, 0x00, "CxLBAR"),
        (1, 0x40, "CxTR1"),
        (1, 0x44, "CxTR2"),
        (1, 0x48, "CxBR1"),
        (1, 0x4C, "CxSAR"),
        (1, 0x50, "CxDAR"),
        (1, 0x7C, "CxLLR"),
        (12, 0x48, "CxBR1 of 2D"),
        (12, 0x54, "CxTR3"),
        (12, 0x58, "CxBR2"),
        (12, 0x7C, "CxLLR of 2D"),
    ];
    for (x, off, what) in registers {
        let mut r = Rig::new(false);
        r.write(ch(x, off), u32::MAX);
        let stored = r.h.access(Request::read(ch(x, off))).into_result();
        assert!(stored.is_ok_and(|v| v != 0), "{what} stores while idle");
        let mut r = Rig::new(false);
        start_copy(&mut r, x, SWREQ, 0x100, 0);
        let (before, warnings) = (r.h.access(Request::read(ch(x, off))), r.h.warnings().len());
        r.write(ch(x, off), u32::MAX);
        assert_eq!(
            r.h.access(Request::read(ch(x, off))),
            before,
            "{what} kept while enabled"
        );
        assert_eq!(
            r.h.warnings().len(),
            warnings + 1,
            "{what}: the write is reported"
        );
    }
}

// ---- deferred beats (GPDMA-064-instant-timing, ESC-2; machine-description.md "Deferred writers") ------------------

/// What a run shows: the memory's accesses in time order, the interrupt lines, the acknowledges and the warnings,
/// and every channel's `CxSR`, `CxBR1`, `SAR` and `DAR` now.
fn observed(r: &Rig) -> String {
    let mut by_time = BTreeMap::new();
    for a in r.h.accesses(SRAM..SRAM + SRAM_SIZE) {
        by_time.insert((a.at, by_time.len()), (a.addr, a.size, a.value));
    }
    let accesses: Vec<_> = by_time.into_iter().map(|((t, _), a)| (t, a)).collect();
    let irq: Vec<_> = r.irq.iter().map(|i| r.h.history(i)).collect();
    let acks: Vec<Vec<_>> = (r.lines.iter())
        .map(|l| {
            r.h.history(l.input())
                .iter()
                .map(|(t, a)| (*t, a.last))
                .collect()
        })
        .collect();
    let registers: Vec<Option<u32>> = (0..16)
        .flat_map(|x| [0x10, 0x48, 0x4C, 0x50].map(|off| ch(x, off)))
        .map(|addr| r.h.peek(addr))
        .collect();
    format!(
        "{accesses:?}\n{irq:?}\n{acks:?}\n{:?}\n{registers:x?}",
        r.h.warnings()
    )
}

/// The machine schedules nothing up to the next slot (`Harness::next_due` is later or none): the slots before the
/// next due action are deferred (made by catch-ups).
fn slots_deferred(r: &Rig) -> bool {
    let next = r.inspect(|m: &Model| m.next.and_then(|n| m.clock.edge_instant(n.get()).ok()));
    next.is_some_and(|slot| r.h.next_due().is_none_or(|due| due > slot))
}

/// Runs `script` on the reference configuration (`per_beat`, every catch-up slot by slot) and on the batched build,
/// comparing what they show after every step (`script` calls `step` after each part); at some step each of them
/// defers slots (its slot action waits for an access that may not be deferred). This compares the two deferrals
/// with each other; the equivalence with instant-exact transfers (GPDMA-064-instant-timing) is the board test
/// `crates/sim-board-stm32u585/tests/deferred_writers.rs`.
fn equivalent(script: impl Fn(&mut Rig, &mut dyn FnMut(&mut Rig))) {
    let mut reference = Rig::new(true);
    let mut seen = Vec::new();
    let mut later = false;
    script(&mut reference, &mut |r| {
        seen.push(observed(r));
        later |= slots_deferred(r);
    });
    assert!(later, "deferred beats need no events (per beat)");
    let mut batched = Rig::new(false);
    let (mut i, mut later) = (0, false);
    script(&mut batched, &mut |r| {
        assert_eq!(observed(r), seen[i], "step {i}");
        later |= slots_deferred(r);
        i += 1;
    });
    assert_eq!(i, seen.len());
    assert!(later, "deferred beats need no events (batched)");
}

#[test]
fn batched_beats_of_several_channels_are_made_as_per_beat_ones() {
    equivalent(|r, step| {
        start(r, 0, (tr1(2, 2), SWREQ, 1024, SRAM, SRAM + 0x1000), TCIE);
        start(
            r,
            2,
            (tr1(1, 2), SWREQ, 256, SRAM + 0x2000, SRAM + 0x3000),
            1 << 22 | HTIE | TCIE,
        );
        start(
            r,
            12,
            (tr1(0, 0), SWREQ, 200, SRAM + 0x4000, SRAM + 0x5000),
            2 << 22,
        );
        for n in [3, 50, 311, 312, 700, 1_400, 2_000] {
            r.to(n);
            step(r);
        }
        // HTIE written while channel 0 runs again, read-backs in between.
        start(r, 0, (tr1(2, 2), SWREQ, 64, SRAM, SRAM + 0x1000), 0);
        r.to(2_010);
        write_cr(r, 0, HTIE | TCIE | EN);
        for n in [2_020, 2_031, 2_100] {
            r.to(n);
            let _ = r.h.access(Request::read(ch(0, 0x48)));
            step(r);
        }
    });
}

/// A read of `CxBR1` and `CxDAR` in the middle of a transfer gives the value of the beats made by then, batched as
/// per beat: the catch-up before the read makes the beats, so a memo of a register that moved with them answers
/// again.
#[test]
fn reads_of_the_moving_registers_in_a_deferred_transfer_give_the_per_beat_values() {
    let reads = |per_beat: bool| {
        let mut r = Rig::new(per_beat);
        start(&mut r, 0, (tr1(2, 2), SWREQ, 64, SRAM, SRAM + 0x1000), 0);
        let mut seen = Vec::new();
        for n in [3, 7, 8, 12, 19, 40] {
            r.to(n);
            for off in [0x48, 0x50, 0x48] {
                seen.push(r.h.access(Request::read(ch(0, off))));
            }
        }
        seen
    };
    let reference = reads(true);
    assert_eq!(reads(false), reference, "batched");
    let words: Vec<_> = reference.chunks(3).map(|r| (r[0], r[1])).collect();
    assert!(
        words.windows(2).any(|w| w[0] != w[1]) && reference.chunks(3).all(|r| r[0] == r[2]),
        "the registers move with the beats, and a second read gives the same value: {words:x?}"
    );
}

#[test]
fn a_suspension_and_a_reset_take_effect_at_their_slots() {
    equivalent(|r, step| {
        start(r, 1, (tr1(2, 2), SWREQ, 512, SRAM, SRAM + 0x1000), TCIE);
        r.to(40);
        write_cr(r, 1, SUSP | TCIE | EN);
        r.to(60);
        step(r);
        write_cr(r, 1, TCIE | EN);
        r.to(100);
        step(r);
        write_cr(r, 1, 1 << 1 | TCIE | EN);
        r.to(400);
        step(r);
    });
}

/// The writes of a destination request acknowledge, so they stay events; each step reads after the wake of the
/// request's fall, a noted line taken at the next edge of the clock.
#[test]
fn destination_requests_keep_their_writes_exact() {
    equivalent(|r, step| {
        start(
            r,
            1,
            (tr1(2, 2), DREQ | TIM2_UPD, 32, SRAM, SRAM + 0x1000),
            TCIE,
        );
        // A software copy beside it, so that some slots are deferred.
        start(
            r,
            2,
            (tr1(2, 2), SWREQ, 1024, SRAM + 0x2000, SRAM + 0x3000),
            0,
        );
        for k in 0..10 {
            r.to(40 * k + 7);
            r.request(60, Level::High);
            r.to(40 * k + 9);
            r.request(60, Level::Low);
            r.to(40 * k + 10);
            step(r);
        }
    });
}

/// `deferring`: no granted range at reset, one while a copy has deferred beats.
#[test]
fn deferring_shows_a_granted_range() {
    let mut r = Rig::new(false);
    assert!(
        !r.inspect(<Model as Inspect>::deferring),
        "nothing granted at reset"
    );
    start(
        &mut r,
        3,
        (tr1(2, 2), SWREQ, 512, SRAM, SRAM + 0x1000),
        TCIE,
    );
    r.to(10);
    assert!(
        r.inspect(<Model as Inspect>::deferring),
        "the copy's ranges are granted"
    );
}

#[test]
fn the_reset_input_drops_the_deferred_ranges_after_the_beats_due_before_it() {
    equivalent(|r, step| {
        start(r, 3, (tr1(2, 2), SWREQ, 512, SRAM, SRAM + 0x1000), TCIE);
        r.to(40);
        step(r);
        r.to(77);
        r.drive_reset(Reset::Asserted);
        r.to(78);
        step(r);
        r.to(80);
        r.drive_reset(Reset::Released);
        r.to(81);
        start(r, 3, (tr1(2, 2), SWREQ, 64, SRAM, SRAM + 0x3000), 0);
        r.to(200);
        step(r);
    });
    let mut r = Rig::new(false);
    start(
        &mut r,
        3,
        (tr1(2, 2), SWREQ, 512, SRAM, SRAM + 0x1000),
        TCIE,
    );
    r.to(10);
    assert!(r.inspect(|m: &Model| m.deferral.any_granted()));
    r.drive_reset(Reset::Asserted);
    r.to(11);
    assert!(
        r.inspect(|m: &Model| m.deferral.covered().is_empty()),
        "uncovered"
    );
}

/// `slot-after-anchor`: the clock changes twice while a copy's slots are deferred, once between catch-ups and once
/// a quarter cycle after one (of the 1 MHz clock, at 9.75 us), so slots are made after each change; every slot is
/// made at an edge of the clock that ran at it: the 4 MHz edges up to the change at 2.625 us, then the 1 MHz edges
/// from there, then the 8 MHz ones.
#[test]
fn deferred_slots_across_clock_changes_keep_their_edges() {
    const US: u64 = 1_000_000;
    for per_beat in [true, false] {
        let mut r = Rig::new(per_beat);
        start_copy(&mut r, 1, SWREQ, 512, 0);
        r.h.advance_to(mid(10));
        assert!(slots_deferred(&r), "the copy's slots are deferred");
        r.clock_mhz(1);
        r.h.advance_to(Instant::from_ps(9 * US + US / 2));
        let _ = r.h.access(Request::read(ch(1, 0x48)));
        r.h.advance_to(Instant::from_ps(9 * US + US * 3 / 4));
        r.clock_mhz(8);
        r.h.advance_to(Instant::from_ps(11 * US));
        let instants: Vec<u64> = (r.h.accesses(SRAM..SRAM + SRAM_SIZE).iter())
            .map(|a| a.at.as_ps())
            .collect();
        let fast = (1..=10).map(|n| n * C);
        let slow = (0..7).map(|k| 2_625_000 + (k + 1) * US);
        let faster = (1..=10).map(|k| 9_750_000 + k * US / 8);
        let expected: Vec<u64> = fast.chain(slow).chain(faster).collect();
        assert_eq!(instants, expected, "per beat: {per_beat}");
    }
}

// ---- batched catch-ups (specs/architecture/dma-batch.md) ------------------------------------------------------

/// `CxTR1` `PAM` = 01 (sign extension or left alignment, GPDMA-054-equal-width-copy, GPDMA-055-width-conversion);
/// `SINC` and `DINC`.
const PAM_01: u32 = 1 << 11;
const SINC: u32 = 1 << 3;
const DINC: u32 = 1 << 19;

/// Reads channel 4's `CxBR1` (a catch-up) at each of the `cycles`, a `step` after each.
fn read_backs(r: &mut Rig, step: &mut dyn FnMut(&mut Rig), cycles: &[u64]) {
    for &n in cycles {
        r.to(n);
        let _ = r.h.access(Request::read(ch(4, 0x48)));
        step(r);
    }
}

/// dma-batch.md "State after k slots": one software-request channel alone, over widths, conversions, fixed
/// addresses, priorities and HTIE off, with catch-ups (register reads) at cycles inside the block, one channel
/// enabled that waits for its request, a suspension and resume (a batch that starts with a queued item) and a second
/// block: the batched catch-ups make the same accesses at the same instants and leave the same registers, flags and
/// FIFO as slot by slot (HTF set inside a batch).
#[test]
fn a_batch_makes_one_channels_slots_as_single_ones() {
    let configs = [
        (tr1(2, 2), 0),
        (tr1(0, 2) | PAM_01, 1),
        (tr1(2, 0), 2),
        (tr1(1, 1) & !SINC, 3),
        (tr1(0, 1) & !DINC, 0),
    ];
    for (tr1, prio) in configs {
        let cr = prio << 22 | TCIE | EN;
        equivalent(|r, step| {
            start_copy(r, 9, TIM2_UPD, 8, 0);
            start(r, 4, (tr1, SWREQ, 96, SRAM, SRAM + 0x1000), cr);
            read_backs(r, step, &[2, 3, 20, 21]);
            write_cr(r, 4, cr | SUSP);
            read_backs(r, step, &[30]);
            write_cr(r, 4, cr);
            read_backs(r, step, &[31, 37, 101, 160, 230]);
            start(r, 4, (tr1, SWREQ, 40, SRAM + 0x400, SRAM + 0x1400), 0);
            r.to(241);
            let _ = r.h.access(Request::read(ch(4, 0x10)));
            r.to(330);
            step(r);
        });
    }
}

/// A bus for a detached model ([`detached`]) that refuses the word at `refused` and records every access: (instant,
/// address, written value).
struct Refusing {
    refused: u32,
    accesses: Vec<(Instant, u32, Option<u32>)>,
}

impl sim_periph::Bus for Refusing {
    fn read(&mut self, _: usize, a: MasterAccess) -> Result<u32, BusError> {
        self.accesses.push((a.now, a.addr.get(), None));
        if a.addr.get() == self.refused {
            return Err(BusError::Unmapped);
        }
        Ok(a.addr.get())
    }

    fn write(&mut self, _: usize, a: MasterAccess, value: u32) -> Result<(), BusError> {
        self.accesses.push((a.now, a.addr.get(), Some(value)));
        if a.addr.get() == self.refused {
            return Err(BusError::Unmapped);
        }
        Ok(())
    }
}

/// A model with the state of `r`'s GPDMA that the slot engine reads (the clock, the registers, the channels, the
/// sets, the arbiter, the next slot and the ranges with their grants), outside the machine: a test calls its slot
/// functions with a bus of its own. The machine grants no range that refuses accesses (a light catch-up must not
/// change the covered ranges, which an error does), so a refused access inside a batch is reached only this way.
fn detached(r: &Rig) -> Model {
    let mut g = Gpdma::default().create();
    r.inspect(|m: &Model| {
        **g.clock.cell() = *m.clock;
        g.__set_word_gpdma_privcfgr(m.__word_gpdma_privcfgr());
        for n in (0..16).map(x) {
            g.set_cr(n, m.cr(n));
            g.__set_word_gpdma_cxsr(n, m.__word_gpdma_cxsr(n));
            g.__set_word_gpdma_cxtr1(n, m.__word_gpdma_cxtr1(n));
            g.__set_word_gpdma_cxtr2(n, m.__word_gpdma_cxtr2(n));
            g.set_bndt(n, m.bndt(n));
            g.set_sar(n, m.sar(n));
            g.set_dar(n, m.dar(n));
            *g.channels[n] = (*m.channels[n]).clone();
        }
        *g.masks = *m.masks;
        *g.arbiter = *m.arbiter;
        *g.next = *m.next;
        *g.slot_at = *m.slot_at;
        let ranges = serde_json::to_string(&m.deferral).expect("the ranges serialize");
        g.deferral = serde_json::from_str(&ranges).expect("and deserialize");
    });
    g
}

/// The state a slot leaves in a detached model: every channel's registers and state, the sets, the arbiter and the
/// next slot.
fn state(g: &Model) -> String {
    let channels: Vec<_> = (0..16)
        .map(x)
        .map(|n| {
            let words = [
                g.cr(n),
                g.__word_gpdma_cxsr(n),
                g.bndt(n),
                g.sar(n),
                g.dar(n),
            ];
            (words, (*g.channels[n]).clone())
        })
        .collect();
    format!(
        "{channels:x?}\n{:?}\n{:?}\n{:?}",
        *g.masks, *g.arbiter, *g.next
    )
}

/// dma-batch.md "Details and edge cases": a refused read or write ends the batch at its slot, the items before it
/// stand, and that slot takes the error path (DTEF, the channel stops) as a single slot does.
#[test]
fn a_bus_error_ends_a_batch_at_its_slot() {
    let caught_up = |making: Making, refused: u32| {
        let mut r = Rig::new(false);
        start_copy(&mut r, 9, TIM2_UPD, 8, 0);
        start(
            &mut r,
            6,
            (tr1(2, 2), SWREQ, 128, SRAM, SRAM + 0x1000),
            TCIE,
        );
        let mut g = detached(&r);
        let mut bus = Refusing {
            refused,
            accesses: Vec::new(),
        };
        for n in [20, 50, 120] {
            g.run_slots(at(n), making, &mut bus);
        }
        let dtef = g.__word_gpdma_cxsr(x(6)) & 1 << 10 != 0;
        (state(&g), bus.accesses, dtef)
    };
    for refused in [SRAM + 0x60, SRAM + 0x1070, SRAM, SRAM + 0x1000] {
        let batched = caught_up(Making::Batched, refused);
        assert_eq!(
            batched,
            caught_up(Making::Deferred, refused),
            "{refused:#x}"
        );
        assert!(batched.2, "DTEF");
    }
}

/// dma-batch.md "When a catch-up batches": several channels offering, overlapping ranges and a request edge at the
/// first slot are made slot by slot, with the same result.
#[test]
fn shared_slots_overlaps_and_request_edges_fall_back_to_single_slots() {
    equivalent(|r, step| {
        start_copy(r, 9, TIM2_UPD, 8, 0);
        start(r, 1, (tr1(2, 2), SWREQ, 64, SRAM, SRAM + 0x20), 0);
        r.to(12);
        step(r);
        start(
            r,
            2,
            (tr1(2, 2), SWREQ, 64, SRAM + 0x2000, SRAM + 0x3000),
            0,
        );
        r.to(30);
        step(r);
        r.to(60);
        r.request(60, Level::High);
        r.request(60, Level::Low);
        r.to(90);
        step(r);
        r.to(200);
        step(r);
    });
}

/// The batch [`Model::batch`] allows at slot `n` with `due` the last slot due.
fn batch(r: &Rig, n: u64, due: u64) -> Option<(Channel, u32)> {
    r.inspect(|m: &Model| m.batch((Ticks::new(n), at(n)), Ticks::new(due)))
}

/// dma-batch.md "When a catch-up batches": the batch the conditions allow at slot `n` with `due` the last slot due:
/// the channel offering alone and `k = min(due − n + 1, effect_bound)`; none for one slot, a second offering channel
/// or overlapping ranges.
#[test]
fn a_batch_needs_one_software_channel_alone() {
    let mut r = Rig::new(false);
    start(&mut r, 3, (tr1(2, 2), SWREQ, 64, SRAM, SRAM + 0x1000), 0);
    assert_eq!(batch(&r, 1, 20), Some((x(3), 20)), "the slots due");
    assert_eq!(
        batch(&r, 1, 90),
        Some((x(3), 31)),
        "up to the completing write"
    );
    assert_eq!(batch(&r, 1, 1), None, "one slot");
    start_copy(&mut r, 5, TIM2_UPD, 8, 0);
    assert!(batch(&r, 1, 20).is_some(), "5 waits");
    start(
        &mut r,
        7,
        (tr1(2, 2), SWREQ, 8, SRAM + 0x2000, SRAM + 0x3000),
        0,
    );
    assert_eq!(batch(&r, 1, 20), None, "two offer");
    let mut r = Rig::new(false);
    start(&mut r, 3, (tr1(2, 2), SWREQ, 64, SRAM, SRAM + 0x30), 0);
    assert_eq!(batch(&r, 1, 20), None, "overlap");
}

/// dma-batch.md "When a catch-up batches": no batch for a hardware request, a request edge at or after the first
/// slot, or a suspension to take effect.
#[test]
fn a_batch_needs_a_software_request_and_no_edge_or_suspension() {
    let mut r = Rig::new(false);
    start(&mut r, 3, (tr1(2, 2), 0, 64, SRAM, SRAM + 0x1000), 0);
    r.request(0, Level::High);
    r.to(1);
    assert_eq!(batch(&r, 2, 20), None, "hardware");
    let mut r = Rig::new(false);
    start(&mut r, 3, (tr1(2, 2), SWREQ, 64, SRAM, SRAM + 0x1000), 0);
    r.to(4);
    r.request(60, Level::High);
    assert_eq!(batch(&r, 4, 20), None, "an edge at the slot");
    assert!(batch(&r, 5, 20).is_some(), "after the edge");
    write_cr(&mut r, 3, SUSP | EN);
    assert_eq!(batch(&r, 5, 20), None, "a suspension to take effect");
}

// ---- the channel sets (masks.rs) ------------------------------------------------------------------------------

/// Channel `x` is in `mask`.
const fn has(mask: u16, x: usize) -> bool {
    mask >> x & 1 != 0
}

/// Every channel's bits in the sets are what its registers and state say, and the arbiter's classes are the
/// channels' `PRIO`: the sets are only a cache.
fn assert_masks_current(r: &Rig) {
    r.inspect(|m: &Model| {
        let mut prios = Priorities::new();
        for n in 0..16 {
            assert_eq!(has(m.masks.enabled, n), m.enabled(x(n)), "enabled {n}");
            let offers = m.offer(x(n), None).is_some();
            assert_eq!(has(m.masks.offering, n), offers, "offering {n}");
            let pending = m.suspension_pending(x(n));
            assert_eq!(has(m.masks.suspending, n), pending, "suspending {n}");
            prios.set(x(n), prio(m.cr(x(n))));
        }
        assert_eq!(m.masks.priorities, prios, "PRIO classes");
    });
}

/// The channels that offer an access at the slot `slot`, asked of each of the 16 channels (the scan the sets
/// replace).
fn offering_by_scan(m: &Model, slot: Instant) -> u16 {
    (0..16)
        .filter(|&n| m.offer(x(n), Some(slot)).is_some())
        .fold(0, |mask, n| mask | 1 << n)
}

/// The sets of the model now.
fn masks(r: &Rig) -> Masks {
    r.inspect(|m: &Model| *m.masks)
}

/// A hardware-request channel waits for its request: with the request absent and nothing in its FIFO it makes no
/// access of its own, whether the request comes from the source (it only could write, GPDMA-073-source-request) or
/// from the destination (it only could read, GPDMA-074-destination-request; before its first read, nothing is queued
/// either).
#[test]
fn a_channel_waiting_for_its_request_makes_no_access_of_its_own() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 0, TIM2_UPD, 4, 0);
    start_copy(&mut r, 1, DREQ | TIM2_UPD, 4, 0);
    let bounds = r.inspect(|m: &Model| [m.effect_bound(x(0)), m.effect_bound(x(1))]);
    assert_eq!(bounds, [None, None]);
}

/// The writer's ranges are snapshot state (machine-description.md "Deferred writers", snapshots.md "Restoring"): a
/// snapshot taken while a channel copies with deferred beats in granted ranges restores them, the relink grants them
/// again, and the run from the restore makes the accesses of the run from the snapshot at their instants, with the
/// same interrupt history and registers.
#[test]
fn a_restore_mid_transfer_keeps_the_granted_ranges_and_the_run() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 0, SWREQ, 1024, TCIE);
    r.to(20);
    let ranges =
        |r: &Rig| r.inspect(|m: &Model| (m.deferral.covered().to_vec(), m.deferral.any_granted()));
    let saved = ranges(&r);
    assert!(saved.1, "granted ranges at the snapshot");
    assert!(
        slots_deferred(&r),
        "the slots before the slot action are deferred"
    );
    let snapshot = r.h.snapshot().expect("a snapshot");
    let accesses = |r: &Rig| r.h.accesses(SRAM..SRAM + SRAM_SIZE);
    let after = |r: &Rig| {
        let registers: Vec<_> = [0x10, 0x48, 0x4C, 0x50]
            .map(|off| r.h.peek(ch(0, off)))
            .into();
        (r.h.history(&r.irq[0]), registers)
    };
    let from = accesses(&r).len();
    r.to(1_000);
    let run = accesses(&r)[from..].to_vec();
    let end = after(&r);
    assert_eq!(end.0.len(), 1, "the transfer completed: TCF");
    r.h.restore(&snapshot).expect("the restore");
    assert_eq!(ranges(&r), saved, "the saved ranges, granted again");
    let again = accesses(&r).len();
    r.to(1_000);
    assert_eq!(accesses(&r)[again..], run, "the accesses at their instants");
    assert_eq!(after(&r), end, "the interrupt history and the registers");
}

/// The sets are snapshot state, a cell of the beat engine kept until the transfers rebuild: a restore brings them
/// back as saved, and the transfer then goes on as it did after the snapshot. The snapshot is taken in the middle of
/// the block, after slots ran.
#[test]
fn a_restore_brings_the_sets_back_and_the_transfer_goes_on() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 1, SWREQ, 16, 0);
    r.to(3);
    let (saved, snapshot) = (masks(&r), r.h.snapshot().expect("a snapshot"));
    let from = r.h.accesses(SRAM..SRAM + SRAM_SIZE).len();
    assert_ne!(from, 0, "slots ran before the snapshot");
    r.to(40);
    let run = r.h.accesses(SRAM..SRAM + SRAM_SIZE)[from..].to_vec();
    assert!(!has(masks(&r).enabled, 1), "the block ended");
    r.h.restore(&snapshot).expect("the restore");
    assert_eq!(masks(&r), saved);
    assert!(has(saved.enabled, 1));
    assert_masks_current(&r);
    let again = r.h.accesses(SRAM..SRAM + SRAM_SIZE).len();
    r.to(40);
    assert_eq!(r.h.accesses(SRAM..SRAM + SRAM_SIZE)[again..], run);
    assert!(!has(masks(&r).enabled, 1), "the block ended again");
}

/// The request-line triggers: a rise makes a waiting channel offer, a fall stops one that offered (the noted
/// reaction syncs the enabled channels). Each read comes after the change's wake, at the next edge of the clock
/// (a noted line), where the slot of that edge has run too.
#[test]
fn a_request_rise_and_fall_move_the_offering_bit() {
    let mut r = Rig::new(false);
    let offering = |r: &Rig| has(masks(r).offering, 1);
    start_copy(&mut r, 1, DREQ | TIM2_UPD, 4, 0);
    assert!(has(masks(&r).enabled, 1));
    assert!(!offering(&r), "a destination request channel waits");
    assert_masks_current(&r);
    r.to(7);
    r.request(60, Level::High);
    assert!(!offering(&r), "the rise waits in the store for its wake");
    r.to(8);
    assert_eq!(
        accesses(&r, src(1)),
        [8],
        "rise: the read at the wake's slot"
    );
    assert!(offering(&r), "the write, the request still there");
    assert_masks_current(&r);
    r.request(60, Level::Low);
    r.to(9);
    assert!(!offering(&r), "fall: the write waits for its request");
    assert_masks_current(&r);
    r.to(12);
    r.request(60, Level::High);
    r.to(13);
    assert_eq!(
        accesses(&r, dst(1)),
        [13],
        "rise: the write at the wake's slot"
    );
    assert!(!has(masks(&r).enabled, 1), "the write ended the block");
    assert_masks_current(&r);
}

/// The cycles of the memory accesses of `r` to the word at `addr`.
fn accesses(r: &Rig, addr: u32) -> Vec<u64> {
    (r.h.accesses(addr..addr + 4).iter())
        .map(|a| a.at.as_ps() / C)
        .collect()
}

/// The slot of the instant a line changes still sees the value before the change: the sets (the state for the
/// next slot) are not used there, before the model takes the change and after it.
#[test]
fn a_slot_at_the_instant_of_a_request_change_sees_the_line_before_it() {
    let mut r = Rig::new(true);
    start_copy(&mut r, 1, DREQ | TIM2_UPD, 8, 0);
    r.to(7);
    r.request(60, Level::High);
    r.inspect(|m: &Model| {
        assert!(m.req.is_noted());
        assert_eq!(m.offering(at(7)), 0, "the slot of the rise sees it low");
        assert_eq!(m.offering(at(8)), 1 << 1, "the next one high");
    });
    r.h.advance_to(at(7) + SimDuration::from_ps(1));
    r.inspect(|m: &Model| assert!(m.req.is_noted(), "the wake is at the next edge"));
    r.to(8);
    r.request(60, Level::Low);
    r.inspect(|m: &Model| {
        assert_eq!(
            m.offering(at(8)),
            1 << 1,
            "the slot of the fall sees it high"
        );
        assert_eq!(m.offering(at(9)), 0);
    });
    r.to(9);
    r.inspect(|m: &Model| {
        assert!(!m.req.is_noted(), "taken at the wake");
        assert_eq!(m.masks.offering, 0, "the sets from the next slot");
        assert_eq!(
            m.offering(at(8)),
            1 << 1,
            "the slot of the fall still sees it high"
        );
    });
}

/// The enable trigger and the completion trigger (the channel's own access ends the block).
#[test]
fn an_enable_and_a_completion_move_the_bits() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 5, SWREQ, 8, 0);
    let m = masks(&r);
    assert_eq!((m.enabled, m.offering), (1 << 5, 1 << 5));
    assert!(r.inspect(|m: &Model| m.needs_slots()));
    r.to(2);
    assert_masks_current(&r);
    assert_eq!(masks(&r).offering, 1 << 5, "mid-block");
    r.to(4);
    let m = masks(&r);
    assert_eq!((m.enabled, m.offering), (0, 0), "completed");
    assert!(!r.inspect(|m: &Model| m.needs_slots()));
    assert_masks_current(&r);
}

/// The error trigger: a refused access (an address between the memories) ends the block.
#[test]
fn a_data_transfer_error_clears_the_channels_bits() {
    let mut r = Rig::with_memory(false, &[(SRAM, 0x1_0000), (dst(2) + 0x10, 0x100)]);
    start_copy(&mut r, 2, SWREQ, 8, 0);
    r.to(10);
    let m = masks(&r);
    assert_eq!((m.enabled, m.offering), (0, 0));
    let sr = r.h.peek(ch(2, 0x10)).unwrap_or(0);
    assert_ne!(sr & 1 << 10, 0, "DTEF");
    assert_masks_current(&r);
}

/// The priority trigger: a `PRIO` written with the enable decides the first grant, one written to a disabled
/// channel moves it between the classes.
#[test]
fn a_priority_write_moves_the_channel_between_the_classes() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 2, SWREQ, 8, 0);
    start_copy(&mut r, 4, SWREQ, 8, 3 << 22);
    assert_masks_current(&r);
    r.to(1);
    let first = r.h.accesses(SRAM..SRAM + SRAM_SIZE)[0].addr;
    assert_eq!(first, src(4), "PRIO = 11 wins the first slot");
    r.to(20);
    for prio in [1, 2, 3, 0] {
        write_cr(&mut r, 4, prio << 22);
        assert_masks_current(&r);
    }
}

/// The suspend, resume and reset triggers.
#[test]
fn suspension_resume_and_reset_move_the_bits() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 1, SWREQ, 512, 0);
    r.to(3);
    write_cr(&mut r, 1, SUSP | EN);
    let m = masks(&r);
    assert_eq!(m.suspending, 1 << 1, "the suspension is to take effect");
    assert_eq!(m.offering, 0, "no access from SUSP = 1");
    assert_masks_current(&r);
    r.to(4);
    let m = masks(&r);
    assert_eq!((m.suspending, m.enabled), (0, 1 << 1), "suspended");
    assert!(!r.inspect(|m: &Model| m.needs_slots()));
    assert_masks_current(&r);
    write_cr(&mut r, 1, EN);
    assert_eq!(masks(&r).offering, 1 << 1, "resumed");
    assert_masks_current(&r);
    // A suspension still to take effect is simply not made.
    write_cr(&mut r, 1, SUSP | EN);
    write_cr(&mut r, 1, EN);
    assert_eq!(masks(&r).suspending, 0);
    assert_masks_current(&r);
    // RESET of a suspended channel acts at once.
    write_cr(&mut r, 1, SUSP | EN);
    r.to(8);
    write_cr(&mut r, 1, 1 << 1 | SUSP | EN);
    assert_eq!(masks(&r).enabled, 0, "reset");
    assert_masks_current(&r);
}

/// A channel that waits for its request offers nothing, yet its suspension needs a slot.
#[test]
fn the_suspension_of_a_waiting_channel_needs_a_slot() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 1, DREQ | TIM2_UPD, 4, 0);
    r.to(3);
    assert!(
        !r.inspect(|m: &Model| m.needs_slots()),
        "waiting for the request"
    );
    write_cr(&mut r, 1, SUSP | EN);
    assert!(
        r.inspect(|m: &Model| m.needs_slots()),
        "the suspension is to take effect"
    );
    r.to(4);
    let sr = r.h.peek(ch(1, 0x10)).unwrap_or(0);
    assert_ne!(sr & 1 << 13, 0, "SUSPF");
    assert!(!r.inspect(|m: &Model| m.needs_slots()));
}

/// A `RESET` written to an active channel acts when its suspension takes effect (GPDMA-103-abort-active).
#[test]
fn a_pending_reset_acts_at_the_suspension() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 6, SWREQ, 512, 0);
    r.to(3);
    write_cr(&mut r, 6, 1 << 1 | EN);
    assert_eq!(masks(&r).enabled, 1 << 6, "still active");
    write_cr(&mut r, 6, SUSP | EN);
    r.to(4);
    let m = masks(&r);
    assert_eq!((m.enabled, m.suspending, m.offering), (0, 0, 0));
    assert_masks_current(&r);
}

#[test]
fn the_reset_input_resets_the_sets() {
    let mut r = Rig::new(false);
    start_copy(&mut r, 1, SWREQ, 64, 2 << 22);
    start_copy(&mut r, 9, SWREQ, 64, 3 << 22);
    assert_ne!(masks(&r), Masks::default());
    r.drive_reset(Reset::Asserted);
    r.h.advance(SimDuration::from_ps(1));
    assert_eq!(masks(&r), Masks::default());
    assert_masks_current(&r);
}

/// One step of a random script.
#[derive(Clone, Copy, Debug)]
enum Op {
    /// Configure channel `x` for the requests `tr2` and enable it with `cr` (`PRIO` in bits 22..24).
    Start {
        x: u32,
        tr2: u32,
        bytes: u32,
        cr: u32,
    },
    /// Write `cr` to channel `x`.
    Cr { x: u32, cr: u32 },
    /// Drive request line `line`, then wait for the change's wake (the next edge of the clock).
    Line { line: usize, level: bool },
    /// Let `cycles` cycles of the clock pass.
    Wait(u64),
    /// Assert and release the reset input.
    Reset,
}

fn op() -> impl Strategy<Value = Op> {
    let tr2 = prop_oneof![
        Just(SWREQ),
        Just(60),
        Just(61),
        Just(DREQ | 0x3C),
        Just(DREQ | 0x3D)
    ];
    prop_oneof![
        (0_u32..16, tr2, 1_u32..9, 0_u32..4, any::<bool>()).prop_map(
            |(x, tr2, words, prio, tcie)| Op::Start {
                x,
                tr2,
                bytes: 4 * words,
                cr: prio << 22 | if tcie { TCIE } else { 0 },
            }
        ),
        (0_u32..16, 0_u32..4, 0_u32..8).prop_map(|(x, prio, bits)| Op::Cr {
            x,
            cr: prio << 22 | bits & 1 | (bits >> 1 & 1) << 1 | (bits >> 2 & 1) << 2
        }),
        (60_usize..62, any::<bool>()).prop_map(|(line, level)| Op::Line { line, level }),
        (0_u64..6).prop_map(Op::Wait),
        Just(Op::Reset),
    ]
}

/// Runs `op` on `r` at cycle `cycle`; the cycle after it.
fn run_op(r: &mut Rig, op: Op, mut cycle: u64) -> u64 {
    match op {
        Op::Start { x, tr2, bytes, cr } => start_copy(r, x, tr2, bytes, cr),
        Op::Cr { x, cr } => write_cr(r, x, cr),
        Op::Line { line, level } => {
            r.request(line, Level::from(level));
            cycle += 1;
        }
        Op::Wait(cycles) => cycle += cycles,
        Op::Reset => {
            r.drive_reset(Reset::Asserted);
            r.h.advance(SimDuration::from_ps(1));
            r.drive_reset(Reset::Released);
            r.h.advance(SimDuration::from_ps(1));
        }
    }
    r.to(cycle);
    cycle
}

proptest! {
    /// Over random scripts of enables, `CxCR` writes (suspend, resume, reset, priority), request edges, waits and
    /// resets, batched and per beat, with a memory gap that refuses accesses: after every step the sets are what a
    /// scan of the 16 channels says, and the channels that offer at a slot (also one at a request edge) are the ones
    /// the scan of `offer` finds.
    #[test]
    fn the_sets_follow_a_scan_of_the_channels(
        per_beat in any::<bool>(),
        ops in prop::collection::vec(op(), 1..48),
    ) {
        // Channel 15's destination lies in the gap: its writes meet bus errors.
        let mut r = Rig::with_memory(per_beat, &[(SRAM, 0x1_0E00), (dst(16), 0x100)]);
        let mut cycle = 0;
        for op in ops {
            cycle = run_op(&mut r, op, cycle);
            assert_masks_current(&r);
            let now = r.h.now();
            r.inspect(|m: &Model| -> Result<(), TestCaseError> {
                for slot in [now, now + SimDuration::from_ps(C)] {
                    prop_assert_eq!(m.offering(slot), offering_by_scan(m, slot), "at {:?}", slot);
                }
                // The deferred beats' horizon asks only the channels that offer or await a suspension: an active
                // channel that waits makes no access of its own.
                for n in (0..16).filter(|&n| m.enabled(x(n)) && m.cr(x(n)) & SUSP == 0) {
                    if !has(m.masks.offering, n) {
                        prop_assert_eq!(m.effect_bound(x(n)), None, "waiting channel {}", n);
                    }
                }
                Ok(())
            })?;
        }
    }
}

/// GPDMA-064-instant-timing: a catch-up asked to go exact (an instruction fetch of covered bytes, a tap on them)
/// makes the beats due by then, uncovers the ranges, and leaves the channel in the state the slot action leaves at
/// that time. The reference is the per-beat build, which defers too; the equivalence with instant-exact transfers
/// is the board test `crates/sim-board-stm32u585/tests/deferred_writers.rs`.
#[test]
fn an_exact_catch_up_uncovers_the_ranges_and_makes_the_due_beats() {
    let config = (tr1(2, 2), SWREQ, 128, SRAM, SRAM + 0x1000);
    let mut r = Rig::new(true);
    start(&mut r, 6, config, TCIE);
    r.to(5);
    let mut g = detached(&r);
    assert!(g.deferral.any_granted(), "the copy's ranges are deferred");
    let request = sim_periph::CatchUpRequest {
        exact: true,
        batch: false,
    };
    let mut bus = Refusing {
        refused: 0,
        accesses: Vec::new(),
    };
    // Called directly, outside the framework: the catch-up reads its instant from the recorder, as in an entry.
    sim_types::track::at(at(40), sim_types::track::order(), || {
        g.catch_up(request, &mut bus);
    });
    assert!(!g.deferral.any_granted(), "going exact uncovers the ranges");
    assert!(g.slot_at.is_some(), "the slot action is set again");
    r.to(40);
    let shown = |off| r.h.peek(ch(6, off));
    assert_eq!(Some(g.__word_gpdma_cxsr(x(6))), shown(0x10), "SR");
    assert_eq!(Some(g.sar(x(6))), shown(0x4C), "SAR");
    assert_eq!(Some(g.dar(x(6))), shown(0x50), "DAR");
}

/// GPDMA-075-ack-pulse with destination requests, in the shape of a timer that feeds a register: a requester on
/// line 60 raises its request every 40 cycles and lowers it after the acknowledge; channel 0 copies one word per
/// request from a table to one fixed word. Each destination write is acknowledged in its instant, the block's last
/// one with `last`, and the line's requests between the acknowledges make no further write.
#[test]
fn each_write_of_a_destination_request_is_acknowledged_in_its_instant() {
    const PERIODS: u32 = 5;
    const TARGET: u32 = SRAM + 0x1_0000;
    let mut r = Rig::new(false);
    start(
        &mut r,
        0,
        (
            tr1(2, 2) & !DINC,
            DREQ | TIM2_UPD,
            4 * PERIODS,
            SRAM,
            TARGET,
        ),
        0,
    );
    for k in 0..u64::from(PERIODS) {
        r.to(40 * k + 10);
        r.request(60, Level::High);
        r.to(40 * k + 15);
        r.request(60, Level::Low);
    }
    r.to(40 * u64::from(PERIODS) + 10);
    let writes: Vec<Instant> = (r.h.accesses(TARGET..TARGET + 4).iter())
        .map(|a| a.at)
        .collect();
    let acks: Vec<(Instant, bool)> = (r.h.history(r.lines[1].input()).iter())
        .map(|(t, a)| (*t, a.last))
        .collect();
    assert_eq!(writes.len(), 5, "one write per request");
    let last = |i: usize| i + 1 == writes.len();
    let expected: Vec<_> = writes
        .iter()
        .enumerate()
        .map(|(i, &t)| (t, last(i)))
        .collect();
    assert_eq!(acks, expected);
}

/// `gpdma-channel-number`: a channel set names its members lowest first, every channel in the full set.
#[test]
fn a_channel_set_names_its_members_lowest_first() {
    let all: Vec<usize> = masks::members(u16::MAX).map(Channel::number).collect();
    assert_eq!(all, (0..16).collect::<Vec<_>>());
    let some: Vec<usize> = (masks::members(0b1001_0000_0000_0100))
        .map(Channel::number)
        .collect();
    assert_eq!(some, [2, 12, 15]);
    assert_eq!(masks::members(0).count(), 0);
}

/// `gpdma-channel-number`: channels 0..11 index the register arrays of the linear channels, 12..15 those of the 2D
/// ones, and each converts back to its channel.
#[test]
fn a_channel_indexes_the_register_arrays_of_its_kind() {
    let linear = LinearChannel::try_from(11).unwrap();
    let two_d = TwoDChannel::try_from(12).unwrap();
    assert_eq!(Kind::of(x(11)), Kind::Linear(linear));
    assert_eq!(Kind::of(x(12)), Kind::TwoD(two_d));
    assert_eq!(
        Kind::of(x(15)),
        Kind::TwoD(TwoDChannel::try_from(15).unwrap())
    );
    assert_eq!((channel(linear), channel(two_d)), (x(11), x(12)));
}

/// GPDMA-023-config-locked-while-enabled on the register arrays of the 2D channels: while channel 12 is enabled,
/// writes to its `CxBR1` beyond `BNDT`, `CxTR3`, `CxBR2` and `CxLLR` keep the word; channel 13, disabled, stores
/// them.
#[test]
fn the_2d_arrays_of_an_enabled_channel_keep_their_words() {
    let mut r = Rig::new(false);
    start(
        &mut r,
        12,
        (tr1(2, 2), DREQ | TIM2_UPD, 16, src(12), dst(12)),
        0,
    );
    for (off, value) in [
        (0x48, 0x0001_0010),
        (0x54, 0x0004_0004),
        (0x58, 0x0004_0004),
        (0x7C, 0x100),
    ] {
        let kept = if off == 0x48 { 16 } else { 0 };
        r.write(ch(12, off), value);
        assert_eq!(
            r.h.access(Request::read(ch(12, off))),
            Reply::ok(kept),
            "channel 12 at {off:#x}"
        );
        r.write(ch(13, off), value);
        assert_eq!(
            r.h.access(Request::read(ch(13, off))),
            Reply::ok(value),
            "channel 13 at {off:#x}"
        );
    }
}

/// GPDMA-119-privileged-field-writes: an unprivileged write to each register of a privileged channel's block with a
/// value to keep (channel 0, `CxBR1` and `CxLLR` of the `LinearChannel` rule among them, and the 2D registers of
/// channel 12) changes nothing, while the same write to an unprivileged channel (1 and 13) takes effect;
/// GPDMA-124-privcfgr-unprivileged-write: an unprivileged `PRIVCFGR` write changes no bit. None of them warns
/// (RM0456 r7 §3.6.3 p.172).
#[test]
fn an_unprivileged_write_of_a_privileged_channel_changes_nothing() {
    // Bits 8 and 16: one of them inside the writable mask of each register (GPDMA-005-reserved-writable-masks).
    const V: u32 = 0x0001_0100;
    let mut r = Rig::new(false);
    r.write(BASE + 0x04, 1 | 1 << 12);
    let read = |r: &mut Rig, addr: u32| r.h.access(Request::read(addr)).into_result();
    let blocks = [
        (
            0,
            1,
            [0x00, 0x14, 0x40, 0x44, 0x48, 0x4C, 0x50, 0x7C].as_slice(),
        ),
        (12, 13, &[0x48, 0x54, 0x58, 0x7C]),
    ];
    for (privileged, plain, offsets) in blocks {
        for &off in offsets {
            unprivileged_write(&mut r, ch(privileged, off), V);
            unprivileged_write(&mut r, ch(plain, off), V);
            assert_eq!(
                read(&mut r, ch(privileged, off)),
                Ok(0),
                "channel {privileged} at {off:#x}"
            );
            assert_ne!(
                read(&mut r, ch(plain, off)),
                Ok(0),
                "channel {plain} at {off:#x}"
            );
        }
    }
    unprivileged_write(&mut r, BASE + 0x04, 0x2);
    assert_eq!(read(&mut r, BASE + 0x04), Ok(1 | 1 << 12), "PRIVCFGR");
    assert_eq!(r.h.warnings().len(), 0, "warnings");
}

/// An unprivileged word read of `addr`.
fn unprivileged_read(r: &mut Rig, addr: u32) -> Result<u32, BusError> {
    r.h.access(Request::read(addr).with_attrs(NeutralAttrs::UNPRIVILEGED))
        .into_result()
}

/// An unprivileged word write of `value` to `addr`, which the bus takes.
fn unprivileged_write(r: &mut Rig, addr: u32, value: u32) {
    let req = Request::write(addr, value).with_attrs(NeutralAttrs::UNPRIVILEGED);
    assert!(r.h.access(req).into_result().is_ok(), "{addr:#x}");
}

/// GPDMA-118-privileged-field-reads, GPDMA-119-privileged-field-writes: the rules decide from `PRIVCFGR` as it is at
/// each access. With the same attributes, a privileged write of `PRIVx` hides the channel's register from the next
/// unprivileged read (0) and write (ignored), and a second write shows it again (the value, and a write that takes
/// effect): one register of each rule's index type, `CxCR` (`Channel`), `CxBR1` (`LinearChannel`) and `CxTR3`
/// (`TwoDChannel`).
#[test]
fn a_privcfgr_write_rehides_a_channel_between_two_unprivileged_accesses() {
    let mut r = Rig::new(false);
    for (x, off, value) in [(0, 0x14, 0x100), (0, 0x48, 16), (12, 0x54, 0x0001_0001)] {
        let addr = ch(x, off);
        r.write(addr, value);
        let what = format!("channel {x} at {off:#x}");
        assert_eq!(unprivileged_read(&mut r, addr), Ok(value), "{what}: shown");
        r.write(BASE + 0x04, 1 << x);
        assert_eq!(unprivileged_read(&mut r, addr), Ok(0), "{what}: hidden");
        unprivileged_write(&mut r, addr, 0);
        let read = r.h.access(Request::read(addr)).into_result();
        assert_eq!(read, Ok(value), "{what}: a hidden write");
        r.write(BASE + 0x04, 0);
        assert_eq!(
            unprivileged_read(&mut r, addr),
            Ok(value),
            "{what}: shown again"
        );
        unprivileged_write(&mut r, addr, 0);
        let read = r.h.access(Request::read(addr)).into_result();
        assert_eq!(read, Ok(0), "{what}: a shown write");
    }
}

/// GPDMA-118-privileged-field-reads: `CxTR3`'s element 0 is channel 12's (`TwoDChannel`), so `PRIV12` hides it and
/// `PRIV0` doesn't (RM0456 r7 §17.8.2 p.735, §17.8.11 p.744).
#[test]
fn cxtr3_of_channel_12_follows_priv12() {
    let mut r = Rig::new(false);
    let tr3 = ch(12, 0x54);
    r.write(tr3, 0x0001_0001);
    r.write(BASE + 0x04, 1);
    assert_eq!(unprivileged_read(&mut r, tr3), Ok(0x0001_0001), "PRIV0");
    r.write(BASE + 0x04, 1 << 12);
    assert_eq!(unprivileged_read(&mut r, tr3), Ok(0), "PRIV12");
}
