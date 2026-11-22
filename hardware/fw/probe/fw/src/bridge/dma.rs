//! The one module of the workspace with `unsafe` code (README "The PIO bridge"): the arena, the CPU's copies in and
//! out of it, and the programming and start of the bridge channels, which hand the arena to the DMA, with every other
//! write of a DMA register.
//!
//! What no type carries, `fw-dma-arena` names (README "Invariants not enforced by types"): while any bridge channel
//! runs, only the DMA touches the arena. `fw-core` calls the copies only while no bridge channel runs, and this module
//! is the only code that gives a channel an address in the arena. The register writes are safe PAC calls; the
//! `unsafe` code is the arena's `Sync` and the two references to it that the copies take.
#![expect(
    unsafe_code,
    reason = "the DMA reads and writes the arena outside the borrows the compiler sees (README \"Decisions\")"
)]

use core::cell::UnsafeCell;
use core::sync::atomic::{Ordering, compiler_fence};
use embassy_rp::pac;
use embassy_rp::pac::dma::regs::{ChTransCount, ChanAbort, MultiChanTrigger, Timer as TimerReg};
use fw_core::bridge::{Address, BridgeChannel, ChannelConfig};
use fw_protocol::{Channels, Timer};

/// The size of the arena in bytes: the largest multiple of 4 KiB with which the firmware links while it keeps the
/// 32 KiB stack reserve of `memory.x` free (README "The PIO bridge").
///
/// Measured once: the rest of the static data in RAM takes about 12.4 KiB, so 464 KiB leaves 32 KiB and 3696 bytes
/// in the debug build that the gate links (32 KiB and 3744 bytes in the release build), and 468 KiB fails the link in
/// both.
pub(crate) const ARENA_BYTES: u32 = 464 * 1024;

/// The arena: `ARENA_BYTES` bytes, aligned to 4 bytes, the largest transfer size, so that every offset `fw-core`
/// accepts for a size is aligned to it in memory too.
#[repr(C, align(4))]
struct Arena(UnsafeCell<[u8; ARENA_BYTES as usize]>);

// SAFETY: one executor on one core runs the firmware, and only the bridge task calls `copy_in` and `copy_out`, the
// only code that takes a reference to the arena; the DMA reaches it only while no copy runs (`fw-dma-arena`).
unsafe impl Sync for Arena {}

/// The arena, in `.bss`; `memory.x` checks the stack reserve below it.
static ARENA: Arena = Arena(UnsafeCell::new([0; ARENA_BYTES as usize]));

/// The bus address of the arena's byte at `offset`.
fn arena_address(offset: u32) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the RP2350's addresses are 32 bits wide"
    )]
    let base = ARENA.0.get().expose_provenance() as u32;
    base + offset
}

/// Copies `bytes` into the arena at `offset`; `fw-core` calls it only within the arena and while no bridge channel
/// runs.
pub(super) fn copy_in(offset: u32, bytes: &[u8]) {
    let start = offset as usize;
    compiler_fence(Ordering::SeqCst);
    // invariant-not-enforced: fw-dma-arena (fw-core copies only while no bridge channel runs)
    // SAFETY: no bridge channel runs (`fw-dma-arena`), and no other reference to the arena exists: only this function
    // and `copy_out` take one, each for its own body, on the bridge task.
    let arena = unsafe { &mut *ARENA.0.get() };
    // invariant-not-enforced: fw-dma-arena (fw-core checks the range against ARENA_BYTES, so the index stays inside)
    arena[start..start + bytes.len()].copy_from_slice(bytes);
    compiler_fence(Ordering::SeqCst);
}

/// Copies the arena at `offset` into `out`, on the same terms as [`copy_in`].
pub(super) fn copy_out(offset: u32, out: &mut [u8]) {
    let start = offset as usize;
    compiler_fence(Ordering::SeqCst);
    // invariant-not-enforced: fw-dma-arena (fw-core copies only while no bridge channel runs)
    // SAFETY: as in `copy_in`: no bridge channel runs, and no other reference to the arena exists.
    let arena = unsafe { &*ARENA.0.get() };
    // invariant-not-enforced: fw-dma-arena (fw-core checks the range against ARENA_BYTES, so the index stays inside)
    out.copy_from_slice(&arena[start..start + out.len()]);
    compiler_fence(Ordering::SeqCst);
}

/// The bus address of `address`.
fn bus_address(address: Address) -> u32 {
    match address {
        Address::Arena(offset) => arena_address(offset),
        Address::Bus(address) => address,
    }
}

/// Programs the bridge channel `ch` with `config` without starting it: `READ_ADDR`, `WRITE_ADDR`, `TRANS_COUNT`, then
/// `CTRL` through `AL1_CTRL`, none of them a trigger register (RP2350 Datasheet r8 §12.6.10, Table 1255).
pub(super) fn configure(ch: BridgeChannel, config: &ChannelConfig) {
    let regs = pac::DMA.ch(usize::from(ch.get()));
    regs.read_addr().write_value(bus_address(config.read));
    regs.write_addr().write_value(bus_address(config.write));
    regs.trans_count()
        .write_value(ChTransCount(config.count.get()));
    regs.al1_ctrl().write_value(config.ctrl);
}

/// Starts `channels` with one write of `MULTI_CHAN_TRIGGER`; the fences keep the arena's copies before the start and
/// after it.
pub(super) fn trigger(channels: Channels) {
    compiler_fence(Ordering::SeqCst);
    pac::DMA
        .multi_chan_trigger()
        .write_value(MultiChanTrigger(u32::from(u16::from(channels))));
    compiler_fence(Ordering::SeqCst);
}

/// Writes `value` to `CHx_AL1_CTRL` of the bridge channel `ch`, which isn't a trigger register.
pub(super) fn write_ctrl(ch: BridgeChannel, value: u32) {
    pac::DMA
        .ch(usize::from(ch.get()))
        .al1_ctrl()
        .write_value(value);
}

/// Writes `value` to `TIMERn` of the pacing timer `timer`.
pub(super) fn write_timer(timer: Timer, value: u32) {
    pac::DMA
        .timer(usize::from(timer.get()))
        .write_value(TimerReg(value));
}

/// Writes `value` to `CHAN_ABORT`.
pub(super) fn write_abort(value: u32) {
    pac::DMA.chan_abort().write_value(ChanAbort(value));
}
