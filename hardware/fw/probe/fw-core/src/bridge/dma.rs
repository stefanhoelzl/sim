//! The DMA side of the PIO bridge (README "The PIO bridge"): the table of valid streams with its alignment and bounds,
//! the channels a `Stream` configured, `Start`, `Wait`, the RP2350-E5 abort sequence, the pacing timers, and the
//! status reports.

use super::hardware::{BRIDGE_CHANNELS, BRIDGE_MASK};
use super::{
    Address, Answer, BridgeChannel, ChannelConfig, Hardware, Ports, ReadReg, WriteReg, regs,
};
use embedded_hal_async::delay::DelayNs;
use fw_protocol::{
    Block, Channel, ChannelCount, ChannelState, ChannelStatus, Channels, Count, Endpoint,
    ErrorFlag, Exec, Fifo, MAX_WAIT, Micros, OpResult, OutOfRange, Pace, PioStatus, Size, Sm,
    SmState, SmStatus, Step, Timer,
};

/// How often `Wait` reads its channels, in microseconds (README "The PIO bridge").
const POLL_US: u32 = 100;
/// The instruction slots of a PIO block.
const SLOTS: u64 = 32;

/// The parts of a `Stream` besides its channel.
#[derive(Debug, Clone, Copy)]
pub(super) struct StreamSpec {
    /// Where it reads.
    pub(super) from: Endpoint,
    /// Where it writes.
    pub(super) to: Endpoint,
    /// The number of transfers.
    pub(super) count: Count,
    /// The size of each.
    pub(super) size: Size,
    /// What paces it.
    pub(super) pace: Pace,
    /// The channel it triggers when it finishes.
    pub(super) chain_to: Option<Channel>,
}

/// The bridge channel of `channel`, or `NoSuchChannel`.
fn bridge(channel: Channel) -> Result<BridgeChannel, OpResult<'static>> {
    BridgeChannel::try_from(channel).map_err(|OutOfRange| OpResult::NoSuchChannel)
}

/// A set of bridge channels, as a mask.
#[derive(Debug, Clone, Copy)]
struct Set(u16);

impl Set {
    /// The bridge channels of `channels`, or `NoSuchChannel` if one isn't a bridge channel.
    fn of(channels: Channels) -> Result<Self, OpResult<'static>> {
        let bits = u16::from(channels);
        if bits & !BRIDGE_MASK == 0 {
            Ok(Self(bits))
        } else {
            Err(OpResult::NoSuchChannel)
        }
    }

    /// Whether `ch` is in the set.
    fn contains(self, ch: BridgeChannel) -> bool {
        self.0 & bit(ch) != 0
    }

    /// The channels, in ascending order.
    fn iter(self) -> impl Iterator<Item = BridgeChannel> {
        BridgeChannel::all().filter(move |&ch| self.contains(ch))
    }
}

/// The bit of `ch` in a channel mask.
fn bit(ch: BridgeChannel) -> u16 {
    1 << ch.get()
}

/// Whether `ch` runs: its `BUSY` flag.
fn busy(hw: &mut impl Hardware, ch: BridgeChannel) -> bool {
    hw.read(ReadReg::DmaCtrl(ch)) & regs::DMA_BUSY != 0
}

/// Whether any bridge channel runs, so the arena belongs to DMA.
pub(super) fn any_busy(hw: &mut impl Hardware) -> bool {
    BridgeChannel::all().any(|ch| busy(hw, ch))
}

/// The remaining transfer count of `ch`.
fn remaining(hw: &mut impl Hardware, ch: BridgeChannel) -> u32 {
    hw.read(ReadReg::DmaTransCount(ch)) & regs::COUNT
}

/// Where a stream reads and writes and how each address moves.
#[derive(Debug, Clone, Copy)]
struct Route {
    /// `READ_ADDR`.
    read: Address,
    /// `WRITE_ADDR`.
    write: Address,
    /// How the read address moves.
    read_step: Step,
    /// How the write address moves.
    write_step: Step,
}

/// One end of a stream: its address and how the address moves.
type End = (Address, Step);

/// The transfer sizes a row of the table of valid streams allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sizes {
    /// 8, 16, and 32 bits.
    Any,
    /// 32 bits only.
    Word,
}

/// An end in the arena at `offset`.
const fn arena(offset: u32, step: Step) -> End {
    (Address::Arena(offset), step)
}

/// A bus address that stays.
const fn fixed(address: u32) -> End {
    (Address::Bus(address), Step::Fixed)
}

/// The route of a stream from `from` to `to` in transfers of `size`, if the table of valid streams (protocol README
/// "Valid streams") has it; the arena's bounds are checked apart.
#[expect(
    clippy::too_many_lines,
    reason = "table-shaped: one arm per row of the table of valid streams"
)]
fn route(from: Endpoint, to: Endpoint, size: Size) -> Option<Route> {
    use Endpoint::{Arena, InstrMem, PioReg, RxFifo, SmInstr, TxFifo};
    use Step::Increment;
    let rx = |block, sm| fixed(regs::fifo(block, sm, Fifo::Rx));
    let tx = |block, sm| fixed(regs::fifo(block, sm, Fifo::Tx));
    let ((read, read_step), (write, write_step), sizes) = match (from, to) {
        (
            Arena {
                offset,
                step: Increment,
            },
            TxFifo { block, sm },
        ) => (arena(offset, Increment), tx(block, sm), Sizes::Any),
        (
            RxFifo { block, sm },
            Arena {
                offset,
                step: Increment,
            },
        ) => (rx(block, sm), arena(offset, Increment), Sizes::Any),
        (
            Arena {
                offset,
                step: Increment,
            },
            InstrMem { block, slot },
        ) => {
            let slots = (Address::Bus(regs::instr_mem(block, slot)), Increment);
            (arena(offset, Increment), slots, Sizes::Word)
        }
        (
            Arena {
                offset,
                step: Increment,
            },
            SmInstr { block, sm },
        ) => (
            arena(offset, Increment),
            fixed(regs::sm_instr(block, sm)),
            Sizes::Word,
        ),
        (Arena { offset, step }, PioReg { block, reg }) => (
            arena(offset, step),
            fixed(regs::pio_reg(block, reg)),
            Sizes::Word,
        ),
        (
            RxFifo { block, sm },
            TxFifo {
                block: to,
                sm: to_sm,
            },
        ) => (rx(block, sm), tx(to, to_sm), Sizes::Word),
        (RxFifo { block, sm }, PioReg { block: to, reg }) => {
            (rx(block, sm), fixed(regs::pio_reg(to, reg)), Sizes::Word)
        }
        _ => return None,
    };
    (size == Size::Word || sizes == Sizes::Any).then_some(Route {
        read,
        write,
        read_step,
        write_step,
    })
}

/// The bytes a stream touches from an arena offset: every transfer's with `Increment`, one transfer's with `Fixed`.
fn span(step: Step, size: Size, count: Count) -> u64 {
    let size = u64::from(regs::size_bytes(size));
    match step {
        Step::Fixed => size,
        Step::Increment => size * u64::from(count.get()),
    }
}

/// `InvalidStream` for a misaligned arena offset, then `OutOfArena` past the arena's end (RP2350 Datasheet r8
/// §12.6.2.1.1: an address aligned to the transfer size).
fn check_arena(
    address: Address,
    step: Step,
    spec: &StreamSpec,
    arena: u32,
) -> Result<(), OpResult<'static>> {
    let Address::Arena(offset) = address else {
        return Ok(());
    };
    if offset % regs::size_bytes(spec.size) != 0 {
        return Err(OpResult::InvalidStream);
    }
    if u64::from(offset) + span(step, spec.size, spec.count) > u64::from(arena) {
        return Err(OpResult::OutOfArena);
    }
    Ok(())
}

/// The channel programming of `spec`, or the result that refuses it: `InvalidStream` outside the table of valid
/// streams, for a misaligned arena offset, or past the instruction memory's last slot; `OutOfArena` past the arena.
fn program(
    spec: &StreamSpec,
    arena: u32,
    chain_to: u8,
) -> Result<ChannelConfig, OpResult<'static>> {
    let route = route(spec.from, spec.to, spec.size).ok_or(OpResult::InvalidStream)?;
    if let Endpoint::InstrMem { slot, .. } = spec.to
        && u64::from(slot.get()) + u64::from(spec.count.get()) > SLOTS
    {
        return Err(OpResult::InvalidStream);
    }
    check_arena(route.read, route.read_step, spec, arena)?;
    check_arena(route.write, route.write_step, spec, arena)?;
    let ctrl = regs::Ctrl {
        size: spec.size,
        read: route.read_step,
        write: route.write_step,
        pace: spec.pace,
        chain_to,
    };
    Ok(ChannelConfig {
        read: route.read,
        write: route.write,
        count: spec.count,
        ctrl: regs::dma_ctrl(ctrl),
    })
}

/// The bridge channels a `Stream` configured, each with its programming and the channel it chains to; `Abort` and
/// `StopAll` clear it.
#[derive(Debug, Default)]
pub(super) struct Configured([Slot; BRIDGE_CHANNELS as usize]);

/// What a `Stream` left on one bridge channel.
#[derive(Debug, Clone, Copy, Default)]
enum Slot {
    /// No `Stream` configured it, or an abort undid it.
    #[default]
    Free,
    /// A `Stream` configured it with `config`, chained to `chain_to`, if any.
    Configured {
        /// The programming the `Stream` checked.
        config: ChannelConfig,
        /// The channel it triggers when it finishes.
        chain_to: Option<BridgeChannel>,
    },
}

impl Configured {
    /// The programming of `ch`, if a `Stream` configured it.
    fn config(&self, ch: BridgeChannel) -> Option<ChannelConfig> {
        match self.0[ch.index()] {
            Slot::Configured { config, .. } => Some(config),
            Slot::Free => None,
        }
    }

    /// Whether a `Stream` configured `ch`.
    fn has(&self, ch: BridgeChannel) -> bool {
        self.config(ch).is_some()
    }

    /// The channel `ch` chains to, if a `Stream` configured it with one.
    fn target(&self, ch: BridgeChannel) -> Option<BridgeChannel> {
        match self.0[ch.index()] {
            Slot::Configured { chain_to, .. } => chain_to,
            Slot::Free => None,
        }
    }

    /// `channels` and every channel a chain from them reaches.
    fn with_targets(&self, channels: Set) -> Set {
        let mut all = channels.0;
        loop {
            let reached = Set(all)
                .iter()
                .filter_map(|ch| self.target(ch))
                .fold(all, |all, target| all | bit(target));
            if reached == all {
                return Set(all);
            }
            all = reached;
        }
    }

    /// Whether `ch` may not chain to `target`: `target` is `ch` itself, a chain from `target` reaches `ch` (a
    /// cycle), or another configured channel already chains to `target` (fan-in). So every channel is the chain
    /// target of at most one other, and no chain returns to where it started.
    fn chain_invalid(&self, ch: BridgeChannel, target: BridgeChannel) -> bool {
        let cycle = self.with_targets(Set(bit(target))).contains(ch);
        let fan_in =
            BridgeChannel::all().any(|other| other != ch && self.target(other) == Some(target));
        cycle || fan_in
    }

    /// `Stream`: configures `ch` without starting it.
    pub(super) fn stream(
        &mut self,
        hw: &mut impl Hardware,
        arena: u32,
        ch: Channel,
        spec: StreamSpec,
    ) -> Answer {
        let ch = bridge(ch)?;
        let target = spec.chain_to.map(bridge).transpose()?;
        if target.is_some_and(|target| self.chain_invalid(ch, target)) {
            return Err(OpResult::InvalidStream);
        }
        let chain_to = target.unwrap_or(ch).get();
        let config = program(&spec, arena, chain_to)?;
        if target.is_some_and(|target| !self.has(target)) {
            return Err(OpResult::NotConfigured);
        }
        if busy(hw, ch) {
            return Err(OpResult::ChannelBusy);
        }
        hw.dma_configure(ch, &config);
        self.0[ch.index()] = Slot::Configured {
            config,
            chain_to: target,
        };
        Ok(OpResult::Done)
    }

    /// `Start`: programs `channels` and every channel their chains reach again from their `Stream`, since a finished
    /// channel's addresses moved past the range its `Stream` checked and only `TRANS_COUNT` reloads (RP2350 Datasheet
    /// r8 §12.6.2.1 and §12.6.2.2, p. 1011 to 1012); then starts `channels` at once. `ChainConflict` if a channel it reaches would be
    /// triggered twice.
    pub(super) fn start(&self, hw: &mut impl Hardware, channels: Channels) -> Answer {
        let started = Set::of(channels)?;
        let reached = self.with_targets(started);
        let mut configs = [None; BRIDGE_CHANNELS as usize];
        for ch in reached.iter() {
            let config = self.config(ch).ok_or(OpResult::NotConfigured)?;
            if busy(hw, ch) {
                return Err(OpResult::ChannelBusy);
            }
            configs[ch.index()] = Some((ch, config));
        }
        if self.triggered_twice(hw, started, reached) {
            return Err(OpResult::ChainConflict);
        }
        for (ch, config) in configs.iter().flatten() {
            hw.dma_configure(*ch, config);
        }
        hw.dma_trigger(channels);
        Ok(OpResult::Done)
    }

    /// Whether a `Start` of `started`, which reaches `reached`, would trigger a channel twice: a started channel is
    /// the chain target of a channel it reaches, or a chain from a running channel reaches it.
    fn triggered_twice(&self, hw: &mut impl Hardware, started: Set, reached: Set) -> bool {
        let started_is_target = reached
            .iter()
            .filter_map(|ch| self.target(ch))
            .any(|target| started.contains(target));
        let running = BridgeChannel::all()
            .filter(|&ch| busy(hw, ch))
            .fold(0, |running, ch| running | bit(ch));
        started_is_target || self.with_targets(Set(running)).0 & reached.0 != 0
    }

    /// `Abort`: the RP2350-E5 sequence on `channels` and their chain targets.
    pub(super) fn abort_op(&mut self, hw: &mut impl Hardware, channels: Channels) -> Answer {
        self.abort(hw, Set::of(channels)?);
        Ok(OpResult::Done)
    }

    /// `StopAll`'s part: the abort sequence on every bridge channel.
    pub(super) fn abort_all(&mut self, hw: &mut impl Hardware) {
        self.abort(hw, Set(BRIDGE_MASK));
    }

    /// The abort sequence on `channels` and the channels they chain to (RP2350 Datasheet r8 §12.6.8.3, p. 1021 to
    /// 1022, and erratum RP2350-E5, p. 1357): clear `EN` and disable `CHAIN_TO` on each, write `CHAN_ABORT` with all of
    /// them, and poll it until their bits clear. None of them stays configured.
    fn abort(&mut self, hw: &mut impl Hardware, channels: Set) {
        let targets = channels.iter().filter_map(|ch| self.target(ch));
        let all = Set(targets.fold(channels.0, |all, target| all | bit(target)));
        for ch in all.iter() {
            let ctrl = hw.read(ReadReg::DmaCtrl(ch));
            let cleared = regs::DMA_EN | regs::CHAIN_TO | regs::READ_ERROR | regs::WRITE_ERROR;
            let alone = u32::from(ch.get()) << regs::CHAIN_TO_SHIFT;
            hw.write(WriteReg::DmaCtrl(ch), ctrl & !cleared | alone);
            self.0[ch.index()] = Slot::Free;
        }
        hw.write(WriteReg::DmaChanAbort, u32::from(all.0));
        while hw.read(ReadReg::DmaChanAbort) & u32::from(all.0) != 0 {}
    }
}

/// `Wait`: waits until `channels` finish, reading them every 100 µs, for at most `timeout`.
pub(super) async fn wait<H: Hardware, D: DelayNs>(
    ports: &mut Ports<'_, H, D>,
    channels: Channels,
    timeout: Micros,
) -> Answer {
    let set = Set::of(channels)?;
    if timeout > MAX_WAIT {
        return Err(OpResult::TimeoutTooLong);
    }
    let mut waited = 0;
    while set.iter().any(|ch| busy(ports.hw, ch)) {
        if waited >= timeout.get() {
            let remaining = set.iter().map(|ch| ChannelCount {
                channel: ch.into(),
                remaining: remaining(ports.hw, ch),
            });
            return Err(OpResult::Timeout {
                remaining: remaining.collect(),
            });
        }
        let step = POLL_US.min(timeout.get() - waited);
        ports.delay.delay_us(step).await;
        waited += step;
    }
    Ok(OpResult::Done)
}

/// `PaceTimer`: sets `timer` to the fraction `x`/`y` of `clk_sys`, or `InvalidTimer` unless y is at least 1 and x at
/// most y.
pub(super) fn pace_timer(hw: &mut impl Hardware, timer: Timer, x: u16, y: u16) -> Answer {
    if y == 0 || x > y {
        return Err(OpResult::InvalidTimer);
    }
    hw.write(WriteReg::DmaTimer(timer), regs::timer(x, y));
    Ok(OpResult::Done)
}

/// `PioStatus`: the report of `block` from its registers.
pub(super) fn pio_status(hw: &mut impl Hardware, block: Block) -> OpResult<'static> {
    let ctrl = hw.read(ReadReg::PioCtrl(block));
    let mut sms = [SmStatus {
        pc: 0,
        state: SmState::Disabled,
        exec: Exec::Clear,
    }; 4];
    for (status, sm) in sms.iter_mut().zip(Sm::all()) {
        *status = sm_status(hw, block, sm, ctrl);
    }
    OpResult::PioStatus(PioStatus {
        flevel: hw.read(ReadReg::PioFlevel(block)),
        fdebug: hw.read(ReadReg::PioFdebug(block)),
        irq: (hw.read(ReadReg::PioIrq(block)) & regs::IRQ_FLAGS) as u8,
        sms,
    })
}

/// The status of one state machine of `block`, whose `CTRL` reads `ctrl`.
fn sm_status(hw: &mut impl Hardware, block: Block, sm: Sm, ctrl: u32) -> SmStatus {
    let state = if ctrl >> sm.get() & 1 == 1 {
        SmState::Enabled
    } else {
        SmState::Disabled
    };
    let exec = if hw.read(ReadReg::PioSmExecCtrl(block, sm)) & regs::EXEC_STALLED == 0 {
        Exec::Clear
    } else {
        Exec::Stalled
    };
    SmStatus {
        pc: (hw.read(ReadReg::PioSmAddr(block, sm)) & regs::SM_ADDR) as u8,
        state,
        exec,
    }
}

/// `DmaStatus`: the report of `channels` from their registers.
pub(super) fn dma_status(hw: &mut impl Hardware, channels: Channels) -> Answer {
    let report = Set::of(channels)?
        .iter()
        .map(|ch| channel_status(hw, ch))
        .collect();
    Ok(OpResult::DmaStatus(report))
}

/// The status of one bridge channel.
fn channel_status(hw: &mut impl Hardware, ch: BridgeChannel) -> ChannelStatus {
    let ctrl = hw.read(ReadReg::DmaCtrl(ch));
    let flag = |bit| {
        if ctrl & bit == 0 {
            ErrorFlag::Clear
        } else {
            ErrorFlag::Set
        }
    };
    ChannelStatus {
        channel: ch.into(),
        state: if ctrl & regs::DMA_BUSY == 0 {
            ChannelState::Idle
        } else {
            ChannelState::Busy
        },
        remaining: remaining(hw, ch),
        read_error: flag(regs::READ_ERROR),
        write_error: flag(regs::WRITE_ERROR),
    }
}
