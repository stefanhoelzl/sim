//! Fixture of the GPDMA1 L3 tests (crates/sim-periph-stm32/spec/gpdma/tests.md "Fixture"): a fresh model in a `Harness`
//! with its registers at 0, `clock` driven at 4 MHz from t = 0 (c = 250 ns; "@n" = n·c, every @n is a slot), test
//! memory the GPDMA masters (`S` holds word `i` = `0xA000_0000 + i`, written by the test core before the test
//! starts), word accesses by privileged software (`w`/`r`) and by unprivileged software (`wu`/`ru`), sub-word
//! accesses, request lines and requester behavior (`ackdrop`, `droponread`), the GPDMA's recorded accesses, the
//! acknowledges, the interrupt lines and the warnings.
//!
//! The harness is built late, at the fixture's first access, drive or reading: a test first names the holes in the
//! memory (`unmap`), which become gaps between the placed memories, so an access there is a bus error.

use sim_iface::DmaRequest;
use sim_machine::{Accessed, Harness, Memory, Partner, TestPort};
use sim_periph::access::{NeutralAttrs, Request};
use sim_periph::model::Handshake;
use sim_periph::{Clock, Freq, InputHandle, Instant, Level, OutputHandle, Reset, Size};
use sim_periph_stm32::gpdma::Gpdma;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// One cycle `c` of the 4 MHz clock, in picoseconds.
pub(crate) const C_PS: u64 = 250_000;
/// The source memory: word `i` = `0xA000_0000 + i`, little endian.
pub(crate) const S: u32 = 0x2000_0000;
/// The destination memory.
pub(crate) const D: u32 = 0x2000_1000;
/// GPIOA BSRR, the destination of the timer-DMA bench (`plat_timdma_start`).
pub(crate) const BSRR: u32 = 0x4202_0018;

/// The words of the preloaded source memory.
const PRELOAD_WORDS: u32 = 1024;

/// The memory the GPDMA can reach, [start, end): the SRAM of the sources and destinations (`S + 0x2000·x`,
/// `D + 0x2000·x` for every channel x), the USART1 page (`RDR`, `TDR`), and the GPIOA page (`BSRR`).
const MEMORY: [(u32, u32); 3] = [
    (0x2000_0000, 0x2002_0000),
    (0x4001_3800, 0x4001_3C00),
    (0x4202_0000, 0x4202_0400),
];

/// The number of request lines (`Line`, REQSEL 0..125).
const LINES: usize = 126;

/// The number of channels (`Channel`, 0..15).
const CHANNELS: usize = 16;

// ---- registers ---------------------------------------------------------------------------------------------------

pub(crate) const SECCFGR: u32 = 0x00;
pub(crate) const PRIVCFGR: u32 = 0x04;
pub(crate) const RCFGLOCKR: u32 = 0x08;
pub(crate) const MISR: u32 = 0x0C;
pub(crate) const SMISR: u32 = 0x10;

/// Offsets inside a channel block (RM0456 r7 §17.8.6-§17.8.19).
pub(crate) const LBAR: u32 = 0x00;
pub(crate) const FCR: u32 = 0x0C;
pub(crate) const SR: u32 = 0x10;
pub(crate) const CR: u32 = 0x14;
pub(crate) const TR1: u32 = 0x40;
pub(crate) const TR2: u32 = 0x44;
pub(crate) const BR1: u32 = 0x48;
pub(crate) const SAR: u32 = 0x4C;
pub(crate) const DAR: u32 = 0x50;
pub(crate) const TR3: u32 = 0x54;
pub(crate) const BR2: u32 = 0x58;
pub(crate) const LLR: u32 = 0x7C;

/// `Cx.REG`: the register at `off` of channel `x` (0x50 + 0x80·x + off).
#[must_use]
pub(crate) const fn ch(x: u32, off: u32) -> u32 {
    0x50 + 0x80 * x + off
}

// ---- flags -------------------------------------------------------------------------------------------------------

pub(crate) const IDLEF: u32 = 1 << 0;
pub(crate) const TCF: u32 = 1 << 8;
pub(crate) const HTF: u32 = 1 << 9;
pub(crate) const DTEF: u32 = 1 << 10;
pub(crate) const USEF: u32 = 1 << 12;
pub(crate) const SUSPF: u32 = 1 << 13;

pub(crate) const EN: u32 = 1 << 0;

// ---- time and accesses -------------------------------------------------------------------------------------------

/// `n` cycles `c` after zero, in picoseconds.
#[must_use]
pub(crate) const fn c(n: u64) -> u64 {
    n * C_PS
}

/// The value of the preloaded source memory byte at `addr` (word `i` = `0xA000_0000 + i`).
#[must_use]
pub(crate) fn src_byte(addr: u32) -> u8 {
    let word = 0xA000_0000_u32.wrapping_add((addr - S) / 4);
    word.to_le_bytes()[(addr % 4) as usize]
}

/// The value of `size` bytes at `addr` of the preloaded source memory (little endian).
#[must_use]
pub(crate) fn src_val(addr: u32, size: u32) -> u32 {
    (0..size).fold(0, |v, i| v | u32::from(src_byte(addr + i)) << (8 * i))
}

/// One recorded bus access of the GPDMA: instant (ps), write?, address, size in bytes, written value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct A {
    pub(crate) ps: u64,
    pub(crate) w: bool,
    pub(crate) addr: u32,
    pub(crate) size: u32,
    pub(crate) val: Option<u32>,
}

impl fmt::Debug for A {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let when = if self.ps.is_multiple_of(C_PS) {
            format!("@{}", self.ps / C_PS)
        } else {
            format!("{} ps", self.ps)
        };
        let kind = if self.w { 'W' } else { 'R' };
        write!(f, "{kind}{when} {:#010x}/{}", self.addr, self.size)?;
        if let Some(v) = self.val {
            write!(f, " = {v:#x}")?;
        }
        Ok(())
    }
}

/// A word read at `@n`.
#[must_use]
pub(crate) fn rd(n: u64, addr: u32) -> A {
    rds(n, addr, 4)
}

/// A read of `size` bytes at `@n`.
#[must_use]
pub(crate) fn rds(n: u64, addr: u32, size: u32) -> A {
    rd_ps(c(n), addr, size)
}

/// A read at `ps` picoseconds.
#[must_use]
pub(crate) fn rd_ps(ps: u64, addr: u32, size: u32) -> A {
    A {
        ps,
        w: false,
        addr,
        size,
        val: None,
    }
}

/// A word write of `val` at `@n`.
#[must_use]
pub(crate) fn wr(n: u64, addr: u32, val: u32) -> A {
    wrs(n, addr, 4, val)
}

/// A write of `size` bytes carrying `val` at `@n`.
#[must_use]
pub(crate) fn wrs(n: u64, addr: u32, size: u32, val: u32) -> A {
    wr_ps(c(n), addr, size, val)
}

/// A write at `ps` picoseconds.
#[must_use]
pub(crate) fn wr_ps(ps: u64, addr: u32, size: u32, val: u32) -> A {
    A {
        ps,
        w: true,
        addr,
        size,
        val: Some(val),
    }
}

/// The accesses of a word block copy of `n` words from `src` to `dst` (increments on both sides) with the first read
/// at `@first`: R, W, R, W, ..., each at the next slot; the values are the source memory's.
#[must_use]
pub(crate) fn m2m_acc(first: u64, n: u32, src: u32, dst: u32) -> Vec<A> {
    let mut v = Vec::new();
    for k in 0..n {
        let at = first + 2 * u64::from(k);
        v.push(rd(at, src + 4 * k));
        v.push(wr(at + 1, dst + 4 * k, src_val(src + 4 * k, 4)));
    }
    v
}

/// A channel configuration: TR1, TR2, BR1, SAR, DAR.
pub(crate) type Cfg = (u32, u32, u32, u32, u32);

/// `n` as a `u32` (a test value that fits).
#[must_use]
pub(crate) fn n32<T: TryInto<u32>>(n: T) -> u32 {
    let Ok(v) = n.try_into() else {
        panic!("test bug: value does not fit a u32")
    };
    v
}

/// One beat: the source read (address, size) and the destination write (address, size, value).
pub(crate) type Beat = (u32, u32, u32, u32, u32);

/// The accesses of single-beat transfers with the first read at `@first`: beat k reads at `first + 2k` and writes
/// at `first + 2k + 1`.
#[must_use]
pub(crate) fn beats(first: u64, items: &[Beat]) -> Vec<A> {
    let mut v = Vec::new();
    for (k, &(ra, rs, wa, ws, val)) in items.iter().enumerate() {
        let at = first + 2 * k as u64;
        v.push(rds(at, ra, rs));
        v.push(wrs(at + 1, wa, ws, val));
    }
    v
}

// ---- requester behavior -----------------------------------------------------------------------------------------

/// What lowers a request line again.
#[derive(Clone, Copy)]
enum Drop {
    /// The line's acknowledge (a TIM after `upd_dma_ack`).
    OnAck(usize),
    /// A read of the data register at the address (a USART whose data access cleared its flag).
    OnRead(usize, u32),
}

// ---- the fixture -------------------------------------------------------------------------------------------------

/// A built fixture: the harness and the handles of the GPDMA's ports, taken before the build.
struct Rig {
    h: Harness,
    clock: InputHandle<Gpdma, Clock>,
    reset: InputHandle<Gpdma, Reset>,
    /// The requester's end of each request line: its request drive and the acknowledges it takes.
    req: Vec<Partner<Gpdma, Handshake<DmaRequest>>>,
    irq: Vec<OutputHandle<Gpdma, Level>>,
}

impl Rig {
    /// GPDMA1 at 0, the memory without `holes` (gaps between the placed memories), the source memory preloaded by
    /// the test core at t = 0, then `clock` driven at 4 MHz; built in `config`.
    fn build(id: &str, holes: &BTreeSet<(u32, u32)>, config: Config) -> Self {
        let gpdma = Gpdma::default();
        let (clock_port, reset) = (gpdma.clock(), gpdma.reset());
        let lines: Vec<_> = (0..LINES).map(|n| gpdma.req(n)).collect();
        let irq = (0..CHANNELS).map(|x| gpdma.irq(x)).collect();
        let mut builder = Harness::default().at(0, gpdma);
        for (start, end) in placements(holes) {
            builder = builder.at(start, Memory::new(end - start));
        }
        if config == Config::PerBeat {
            builder = builder.per_beat();
        }
        let Ok(mut h) = builder.build() else {
            panic!("{id}: the harness builds")
        };
        let req = lines.iter().map(|line| h.partner(line)).collect();
        let mapped = |addr: &u32| !holes.iter().any(|&(lo, hi)| (lo..hi).contains(addr));
        let words = (0..PRELOAD_WORDS).map(|i| S + 4 * i).filter(mapped);
        let replies = h.same_instant(|s| {
            for addr in words {
                s.access(Request::write(addr, 0xA000_0000 + (addr - S) / 4));
            }
        });
        for reply in replies {
            reply
                .into_result()
                .unwrap_or_else(|e| panic!("{id}: preload failed: {e:?}"));
        }
        h.clock(&clock_port, mhz(4));
        Self {
            h,
            clock: clock_port,
            reset,
            req,
            irq,
        }
    }
}

/// The memories a harness places: [`MEMORY`] without `holes`, as [start, end) ranges.
fn placements(holes: &BTreeSet<(u32, u32)>) -> Vec<(u32, u32)> {
    let mut placed = Vec::new();
    for &(start, end) in &MEMORY {
        let inside = holes.iter().filter(|&&(lo, hi)| lo >= start && hi <= end);
        let mut at = start;
        for &(lo, hi) in inside {
            if lo > at {
                placed.push((at, lo));
            }
            at = at.max(hi);
        }
        if end > at {
            placed.push((at, end));
        }
    }
    placed
}

/// The engine configuration a harness is built in (testing.md "Equivalence tests").
#[derive(Clone, Copy, PartialEq, Eq)]
enum Config {
    /// The default: a catch-up may make its deferred slots in bulk.
    Batched,
    /// The reference configuration (`.per_beat()`): a catch-up makes its deferred slots one by one.
    PerBeat,
}

/// The GPDMA under test and the requirement the test checks (named in every failure message).
pub(crate) struct Fx {
    id: &'static str,
    config: Config,
    /// The holes of the memory, [start, end), named before the build (`unmap`).
    holes: BTreeSet<(u32, u32)>,
    /// The harness, built at the first access, drive or reading.
    rig: Option<Rig>,
    rules: Vec<Drop>,
    seen_acc: usize,
    seen_ack: Vec<usize>,
}

impl Fx {
    /// GPDMA1 at 0 and `clock` at 4 MHz from t = 0; `id` names the requirement(s).
    #[must_use]
    pub(crate) fn new(id: &'static str) -> Self {
        Self::in_config(id, Config::Batched)
    }

    /// As [`Fx::new`], in the reference configuration (`.per_beat()`): every catch-up makes its slots one by one.
    #[must_use]
    pub(crate) fn per_beat(id: &'static str) -> Self {
        Self::in_config(id, Config::PerBeat)
    }

    /// The fixture of `id`, built in `config`.
    fn in_config(id: &'static str, config: Config) -> Self {
        Self {
            id,
            config,
            holes: BTreeSet::new(),
            rig: None,
            rules: Vec::new(),
            seen_acc: 0,
            seen_ack: vec![0; LINES],
        }
    }

    /// The built fixture: built now if it was not yet.
    fn rig(&mut self) -> &mut Rig {
        let (id, holes, config) = (self.id, &self.holes, self.config);
        self.rig
            .get_or_insert_with(|| Rig::build(id, holes, config))
    }

    /// The harness, built now if it was not yet.
    fn h(&mut self) -> &mut Harness {
        &mut self.rig().h
    }

    /// The requirement(s) of the test.
    #[must_use]
    pub(crate) const fn id(&self) -> &'static str {
        self.id
    }

    /// Writes `value` (a word) into memory before the transfer starts: an access of the test core, not the GPDMA's.
    pub(crate) fn poke(&mut self, addr: u32, value: u32) {
        let id = self.id;
        assert!(
            self.acc().is_empty(),
            "{id}: test bug: poke after a GPDMA access"
        );
        self.h()
            .access(Request::write(addr, value))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: poke failed: {e:?}"));
    }

    /// Leaves `[start, end)` out of the memory (a bus error for the GPDMA); only before the harness is built.
    pub(crate) fn unmap(&mut self, start: u32, end: u32) {
        let id = self.id;
        assert!(
            self.rig.is_none(),
            "{id}: test bug: unmap after the first access, drive or reading"
        );
        let aligned = start.is_multiple_of(4) && end.is_multiple_of(4) && start < end;
        let inside = MEMORY.iter().any(|&(lo, hi)| start >= lo && end <= hi);
        assert!(
            aligned && inside,
            "{id}: test bug: unmap {start:#x}..{end:#x} is not whole words of the memory"
        );
        self.holes.insert((start, end));
    }

    // ---- time --------------------------------------------------------------------------------------------------

    /// The current time in picoseconds (0 before the build).
    #[must_use]
    pub(crate) fn now_ps(&self) -> u64 {
        self.rig.as_ref().map_or(0, |rig| rig.h.now().as_ps())
    }

    /// Advances to `@n` (the GPDMA's own slot at `n` runs first).
    #[track_caller]
    pub(crate) fn at(&mut self, n: u64) {
        self.at_ps(c(n));
    }

    /// Advances to `ps` picoseconds, letting the requesters of `ackdrop`/`droponread` react in every slot.
    #[track_caller]
    pub(crate) fn at_ps(&mut self, ps: u64) {
        let now = self.now_ps();
        assert!(
            ps >= now,
            "{}: test bug: advance to {ps} ps from {now} ps",
            self.id
        );
        if self.rules.is_empty() {
            self.h().advance_to(Instant::from_ps(ps));
            return;
        }
        let mut slot = (now / C_PS + 1) * C_PS;
        while slot <= ps {
            self.h().advance_to(Instant::from_ps(slot));
            self.react(slot);
            slot += C_PS;
        }
        self.h().advance_to(Instant::from_ps(ps));
    }

    // ---- bus ---------------------------------------------------------------------------------------------------

    /// Word write by privileged software.
    #[track_caller]
    pub(crate) fn w(&mut self, offset: u32, value: u32) {
        self.write(offset, Size::Word, value, "write");
    }

    /// Word read by privileged software.
    #[track_caller]
    pub(crate) fn r(&mut self, offset: u32) -> u32 {
        self.read(offset, Size::Word, "read")
    }

    /// Word write by unprivileged software.
    #[track_caller]
    pub(crate) fn wu(&mut self, offset: u32, value: u32) {
        let id = self.id;
        let req = Request::write(offset, value).with_attrs(NeutralAttrs::UNPRIVILEGED);
        self.h()
            .access(req)
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: unprivileged write {offset:#x} failed: {e:?}"));
    }

    /// Word read by unprivileged software.
    #[track_caller]
    pub(crate) fn ru(&mut self, offset: u32) -> u32 {
        let id = self.id;
        let req = Request::read(offset).with_attrs(NeutralAttrs::UNPRIVILEGED);
        self.h()
            .access(req)
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: unprivileged read {offset:#x} failed: {e:?}"))
    }

    /// Byte write.
    #[track_caller]
    pub(crate) fn w8(&mut self, offset: u32, value: u32) {
        self.write(offset, Size::Byte, value, "byte write");
    }

    /// Half-word write.
    #[track_caller]
    pub(crate) fn w16(&mut self, offset: u32, value: u32) {
        self.write(offset, Size::Half, value, "half-word write");
    }

    /// Byte read.
    #[track_caller]
    pub(crate) fn r8(&mut self, offset: u32) -> u32 {
        self.read(offset, Size::Byte, "byte read")
    }

    /// Half-word read.
    #[track_caller]
    pub(crate) fn r16(&mut self, offset: u32) -> u32 {
        self.read(offset, Size::Half, "half-word read")
    }

    /// A write of `size` by privileged software (`what` names it in the failure).
    #[track_caller]
    fn write(&mut self, offset: u32, size: Size, value: u32, what: &str) {
        let id = self.id;
        self.h()
            .access(Request::write(offset, value).with_size(size, size.lanes_at(offset)))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: {what} {offset:#x} failed: {e:?}"));
    }

    /// A read of `size` by privileged software (`what` names it in the failure).
    #[track_caller]
    fn read(&mut self, offset: u32, size: Size, what: &str) -> u32 {
        let id = self.id;
        self.h()
            .access(Request::read(offset).with_size(size, size.lanes_at(offset)))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: {what} {offset:#x} failed: {e:?}"))
    }

    /// Asserts the word at `offset` reads `want` now.
    #[track_caller]
    pub(crate) fn is(&mut self, offset: u32, want: u32) {
        let got = self.r(offset);
        self.value_is(&format!("read {offset:#05x}"), got, want);
    }

    /// Asserts `got` == `want` for a value read at the current time.
    #[track_caller]
    pub(crate) fn value_is(&self, what: &str, got: u32, want: u32) {
        assert_eq!(
            got,
            want,
            "{}: {what} at {}: expected {want:#010x}, got {got:#010x}{}",
            self.id,
            self.show_now(),
            self.ctx()
        );
    }

    /// Asserts `(value & mask) == want` for a value read at the current time.
    #[track_caller]
    pub(crate) fn bits_are(&self, what: &str, got: u32, mask: u32, want: u32) {
        assert_eq!(
            got & mask,
            want,
            "{}: {what} & {mask:#x} at {}: expected {want:#x}, value {got:#010x}{}",
            self.id,
            self.show_now(),
            self.ctx()
        );
    }

    /// Writes `value` to `offset` and reads `then` in the same instant ("in the write instant").
    #[track_caller]
    pub(crate) fn w_then(&mut self, offset: u32, value: u32, then: &[u32]) -> Vec<u32> {
        let id = self.id;
        let replies = self.h().same_instant(|s| {
            s.access(Request::write(offset, value));
            for &o in then {
                s.access(Request::read(o));
            }
        });
        replies[0]
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
        then.iter()
            .zip(&replies[1..])
            .map(|(&o, reply)| {
                reply
                    .into_result()
                    .unwrap_or_else(|e| panic!("{id}: read {o:#x} failed: {e:?}"))
            })
            .collect()
    }

    /// Writes the words `writes` (offset, value) in one instant (several channels enabled at the same time).
    #[track_caller]
    pub(crate) fn w_all(&mut self, writes: &[(u32, u32)]) {
        let id = self.id;
        let replies = self.h().same_instant(|s| {
            for &(offset, value) in writes {
                s.access(Request::write(offset, value));
            }
        });
        for (&(offset, _), reply) in writes.iter().zip(replies) {
            reply
                .into_result()
                .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
        }
    }

    /// Reads the memory word at `addr` as another master (the test core, as a CPU) would; not one of the GPDMA's
    /// accesses (`acc`).
    #[must_use]
    pub(crate) fn cpu_read(&mut self, addr: u32) -> u32 {
        let id = self.id;
        self.h()
            .access(Request::read(addr))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: cpu read {addr:#x} failed: {e:?}"))
    }

    // ---- inputs ------------------------------------------------------------------------------------------------

    /// `req(n, level)`: the requester drives the request of line `n` now.
    pub(crate) fn req(&mut self, n: usize, level: bool) {
        let rig = self.rig();
        let request = DmaRequest::from(Level::from(level));
        rig.h.drive(rig.req[n].output(), request);
    }

    /// `ackdrop(n)`: whenever line `n` is acknowledged at t, the requester lowers its request at t.
    pub(crate) fn ackdrop(&mut self, n: usize) {
        self.rules.push(Drop::OnAck(n));
    }

    /// The requester of line `n` lowers it at every read of `addr` (the data register) by the GPDMA.
    pub(crate) fn droponread(&mut self, n: usize, addr: u32) {
        self.rules.push(Drop::OnRead(n, addr));
    }

    /// Drives the `reset` input.
    pub(crate) fn reset(&mut self, value: Reset) {
        let rig = self.rig();
        rig.h.drive(&rig.reset, value);
    }

    /// Drives `clock` to `clock` now.
    pub(crate) fn clock(&mut self, clock: Option<Freq>) {
        let rig = self.rig();
        rig.h.clock(&rig.clock, clock);
    }

    /// The requesters react to what happened in the slot at `slot` ps.
    fn react(&mut self, slot: u64) {
        let accs = self.acc();
        let new = &accs[self.seen_acc..];
        self.seen_acc = accs.len();
        for rule in self.rules.clone() {
            let lower = match rule {
                Drop::OnAck(n) => {
                    let pulses = self.ack(n);
                    let fresh = pulses.len() > self.seen_ack[n];
                    self.seen_ack[n] = pulses.len();
                    fresh && pulses.last() == Some(&slot)
                }
                Drop::OnRead(_, addr) => new.iter().any(|a| !a.w && a.addr == addr && a.ps == slot),
            };
            if lower {
                let n = match rule {
                    Drop::OnAck(n) | Drop::OnRead(n, _) => n,
                };
                self.req(n, false);
            }
        }
    }

    // ---- observation -------------------------------------------------------------------------------------------

    /// The GPDMA's bus accesses so far, in order (the test core's port 0's, such as the memory preload, `poke`, and
    /// `cpu_read`, excluded).
    #[must_use]
    pub(crate) fn acc(&mut self) -> Vec<A> {
        let h = self.h();
        let core = h.port(TestPort::P0);
        let all = h.accesses(0..u32::MAX);
        all.iter().filter(|a| a.master != core).map(to_a).collect()
    }

    /// Asserts the bus accesses so far are exactly `want`.
    #[track_caller]
    pub(crate) fn acc_is(&mut self, what: &str, want: &[A]) {
        let got = self.acc();
        assert_eq!(
            got,
            want,
            "{}: bus accesses ({what}) at {}{}",
            self.id,
            self.show_now(),
            self.ctx()
        );
    }

    /// Asserts there is no access (ever, up to now).
    #[track_caller]
    pub(crate) fn no_acc(&mut self, what: &str) {
        self.acc_is(what, &[]);
    }

    /// The accesses with the instants in `[from, to]` (cycles `c`).
    #[must_use]
    pub(crate) fn acc_in(&mut self, from: u64, to: u64) -> Vec<A> {
        let (lo, hi) = (c(from), c(to));
        self.acc()
            .into_iter()
            .filter(|a| a.ps >= lo && a.ps <= hi)
            .collect()
    }

    /// The instants (cycles `c`, as picoseconds) of the acknowledges of line `n`.
    #[must_use]
    pub(crate) fn ack(&mut self, n: usize) -> Vec<u64> {
        let rig = self.rig();
        let acks = rig.h.history(rig.req[n].input());
        acks.into_iter().map(|(at, _)| at.as_ps()).collect()
    }

    /// Asserts the acknowledges of line `n` are at `@want`.
    #[track_caller]
    pub(crate) fn ack_is(&mut self, n: usize, want: &[u64]) {
        let want: Vec<u64> = want.iter().map(|&k| c(k)).collect();
        let got = self.ack(n);
        assert_eq!(
            got,
            want,
            "{}: ack[{n}] pulses (ps) at {}{}",
            self.id,
            self.show_now(),
            self.ctx()
        );
    }

    /// Asserts no line has been acknowledged.
    #[track_caller]
    pub(crate) fn no_ack(&mut self) {
        for n in 0..LINES {
            let got = self.ack(n);
            assert!(
                got.is_empty(),
                "{}: ack[{n}] pulsed at {got:?}{}",
                self.id,
                self.ctx()
            );
        }
    }

    /// The changes of interrupt line `x` after power-on: (instant in ps, level).
    #[must_use]
    pub(crate) fn irq(&mut self, x: usize) -> Vec<(u64, bool)> {
        let rig = self.rig();
        let hist = rig.h.history(&rig.irq[x]);
        hist.into_iter()
            .map(|(at, l)| (at.as_ps(), l.is_high()))
            .filter(|&(at, l)| at > 0 || l)
            .collect()
    }

    /// Asserts the changes of interrupt line `x` are `want` (instants in cycles `c`).
    #[track_caller]
    pub(crate) fn irq_is(&mut self, x: usize, want: &[(u64, bool)]) {
        let want: Vec<(u64, bool)> = want.iter().map(|&(k, l)| (c(k), l)).collect();
        let got = self.irq(x);
        assert_eq!(
            got,
            want,
            "{}: irq({x}) changes (ps, level) at {}{}",
            self.id,
            self.show_now(),
            self.ctx()
        );
    }

    /// Asserts the level of interrupt line `x` now.
    #[track_caller]
    pub(crate) fn irq_level(&mut self, x: usize, want: bool) {
        let rig = self.rig();
        let got = rig.h.output(&rig.irq[x]).is_high();
        assert_eq!(
            got,
            want,
            "{}: irq({x}) level at {}{}",
            self.id,
            self.show_now(),
            self.ctx()
        );
    }

    /// Asserts that interrupt line `x` never changed.
    #[track_caller]
    pub(crate) fn irq_quiet(&mut self, x: usize) {
        self.irq_is(x, &[]);
    }

    /// The number of trace warnings raised so far.
    #[must_use]
    pub(crate) fn nwarn(&mut self) -> usize {
        self.h().warnings().len()
    }

    /// Asserts that `n` warnings were raised since `before` (a `nwarn()` value).
    #[track_caller]
    pub(crate) fn new_warnings(&mut self, before: usize, n: usize, what: &str) {
        let got = self.nwarn() - before;
        assert_eq!(
            got,
            n,
            "{}: new warnings after {what}{}",
            self.id,
            self.ctx()
        );
    }

    /// The last warnings, for failure messages (none before the build).
    fn ctx(&self) -> String {
        let warnings = self.rig.as_ref().map_or(&[][..], |rig| rig.h.warnings());
        let last = &warnings[warnings.len().saturating_sub(3)..];
        format!("\n  last warnings = {last:?}")
    }

    fn show_now(&self) -> String {
        let ps = self.now_ps();
        if ps.is_multiple_of(C_PS) {
            format!("@{}", ps / C_PS)
        } else {
            format!("{ps} ps")
        }
    }

    // ---- bench configurations ------------------------------------------------------------------------------------

    /// The channel registers of the S3-dma bench (`plat_dma_m2m_start`) for channel `x` and `n` words, without the
    /// enable: TR1, TR2, BR1, SAR, DAR, LLR (written at the current time).
    pub(crate) fn m2m_cfg(&mut self, x: u32, n: u32) {
        self.m2m_cfg_at(x, n, S, D);
    }

    /// `m2m_cfg` with the source `src` and the destination `dst`.
    pub(crate) fn m2m_cfg_at(&mut self, x: u32, n: u32, src: u32, dst: u32) {
        self.w(ch(x, TR1), 0x000A_000A);
        self.w(ch(x, TR2), 0x200);
        self.w(ch(x, BR1), 4 * n);
        self.w(ch(x, SAR), src);
        self.w(ch(x, DAR), dst);
        self.w(ch(x, LLR), 0);
    }

    /// The six configuration registers of channel `x` (written at the current time, LLR 0, no enable).
    pub(crate) fn cfg(&mut self, x: u32, c: Cfg) {
        let (tr1, tr2, br1, src, dst) = c;
        self.w(ch(x, TR1), tr1);
        self.w(ch(x, TR2), tr2);
        self.w(ch(x, BR1), br1);
        self.w(ch(x, SAR), src);
        self.w(ch(x, DAR), dst);
        self.w(ch(x, LLR), 0);
    }

    /// `cfg` at `@1`, then `CR = cr` at `@t`.
    #[track_caller]
    pub(crate) fn run(&mut self, x: u32, cfg: Cfg, t: u64, cr: u32) {
        self.at(1);
        self.cfg(x, cfg);
        self.at(t);
        self.w(ch(x, CR), cr);
    }

    /// `m2m(x, n, t)`: the configuration at `@1`, then `CR = 0x101` at `@t`.
    #[track_caller]
    pub(crate) fn m2m(&mut self, x: u32, n: u32, t: u64) {
        self.at(1);
        self.m2m_cfg(x, n);
        self.at(t);
        self.w(ch(x, CR), 0x101);
    }

    /// The positive anchor of the register-storage tests: a plain one-word copy on channel 15 from the next slot
    /// on must read the source at the slot after the enable. Register storage alone cannot do it, so a test that
    /// ends with it fails on a model without behavior (the reconciler's test rules). Channel 15's registers
    /// change: call it last.
    #[track_caller]
    pub(crate) fn anchor(&mut self) {
        let n = self.now_ps().div_ceil(C_PS);
        self.at(n);
        self.m2m_cfg(15, 1);
        self.w(ch(15, CR), 0x101);
        self.at(n + 1);
        let got = self.acc();
        assert!(
            got.contains(&rd(n + 1, S)),
            "{}: anchor: no source read at @{} after enabling channel 15 at @{n}: accesses {got:?}",
            self.id,
            n + 1
        );
    }

    /// The channel registers of the S3-timdma bench (`plat_timdma_start`) for channel `x` and `n` words (REQSEL 60,
    /// DREQ, destination GPIOA BSRR), without the enable.
    pub(crate) fn tdma_cfg(&mut self, x: u32, n: u32) {
        self.w(ch(x, TR1), 0x0002_000A);
        self.w(ch(x, TR2), 0x43C);
        self.w(ch(x, DAR), BSRR);
        self.w(ch(x, LLR), 0);
        self.w(ch(x, BR1), 4 * n);
        self.w(ch(x, SAR), S);
    }

    /// `tdma(x, n, t)`: the configuration at `@1`, then `CR = 0x101` at `@t`.
    #[track_caller]
    pub(crate) fn tdma(&mut self, x: u32, n: u32, t: u64) {
        self.at(1);
        self.tdma_cfg(x, n);
        self.at(t);
        self.w(ch(x, CR), 0x101);
    }

    /// The byte-wide hardware-request transfer of `gpdma_051`: channel `x` with bytes and SINC, DREQ, REQSEL 25,
    /// 8 bytes from `S` to the USART1 TDR-like fixed address; configuration at `@1`, enable at `@10`.
    pub(crate) fn bytes_dreq(&mut self, x: u32) {
        self.at(1);
        self.w(ch(x, TR1), 0x0000_0008);
        self.w(ch(x, TR2), 0x419);
        self.w(ch(x, BR1), 8);
        self.w(ch(x, SAR), S);
        self.w(ch(x, DAR), 0x4001_3828);
        self.at(10);
        self.w(ch(x, CR), 0x101);
    }
}

fn to_a(a: &Accessed) -> A {
    A {
        ps: a.at.as_ps(),
        w: a.value.is_some(),
        addr: a.addr,
        size: a.size.bytes(),
        val: a.value,
    }
}

/// `n` MHz.
#[must_use]
pub(crate) fn mhz(n: u64) -> Freq {
    let Ok(freq) = Freq::hz(n * 1_000_000) else {
        panic!("{n} MHz is not a valid frequency")
    };
    freq
}

/// The expected accesses of `gpdma_051` (byte DREQ on `dst`): reads at `@reads`, writes at `@writes`, ordered
/// by time; accesses at the same time keep their listed order (the reads first, each list in index order).
#[must_use]
pub(crate) fn bytes_dreq_acc(reads: &[u64], writes: &[u64], dst: u32) -> Vec<A> {
    let mut by_time: BTreeMap<(u64, usize), A> = BTreeMap::new();
    for (i, &at) in reads.iter().enumerate() {
        let a = rds(at, S + n32(i), 1);
        by_time.insert((a.ps, by_time.len()), a);
    }
    for (i, &at) in writes.iter().enumerate() {
        let a = wrs(at, dst, 1, u32::from(src_byte(S + n32(i))));
        by_time.insert((a.ps, by_time.len()), a);
    }
    by_time.into_values().collect()
}
