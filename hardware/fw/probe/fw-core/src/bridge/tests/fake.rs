//! The fakes of both ports on one fake clock, and the executor that drives a future on it.
//!
//! A scripted I2C op finishes at the time of its first poll plus its duration, and a delay at the time of its first
//! poll plus its length. Each registers its deadline at its first poll and removes it when dropped, so an abandoned
//! op neither stalls the executor nor moves the clock. The executor polls once with a no-op waker; while the future
//! is pending, it advances the clock to the earliest deadline after now.

use crate::bridge::{
    BridgeChannel, ChannelConfig, Function, Hardware, I2cFailure, I2cSpeed, I2cTransfer,
    PadControl, ReadReg, WriteReg, regs,
};
use core::cell::{Cell, RefCell};
use core::pin::{Pin as Pinned, pin};
use core::task::{Context, Poll, Waker};
use embedded_hal_async::delay::DelayNs;
use fw_protocol::{Block, Channels, Pin};
use std::collections::{BTreeMap, VecDeque};
use std::vec::Vec;

/// The fake clock, in nanoseconds, with the deadlines that pending futures registered.
#[derive(Debug, Default)]
pub(crate) struct Clock {
    now: Cell<u64>,
    next: Cell<u64>,
    deadlines: RefCell<BTreeMap<u64, u64>>,
}

impl Clock {
    /// The time, in nanoseconds.
    pub(crate) fn now(&self) -> u64 {
        self.now.get()
    }

    /// The time, in microseconds.
    pub(crate) fn now_us(&self) -> u64 {
        self.now() / 1_000
    }

    fn register(&self, deadline: u64) -> u64 {
        let id = self.next.get();
        self.next.set(id + 1);
        self.deadlines.borrow_mut().insert(id, deadline);
        id
    }

    fn remove(&self, id: u64) {
        self.deadlines.borrow_mut().remove(&id);
    }

    /// Whether a future still holds a deadline, passed or not.
    pub(crate) fn has_deadline(&self) -> bool {
        !self.deadlines.borrow().is_empty()
    }

    /// The earliest deadline after now.
    fn earliest(&self) -> Option<u64> {
        let now = self.now();
        self.deadlines
            .borrow()
            .values()
            .copied()
            .filter(|&d| d > now)
            .min()
    }

    /// Moves to the earliest deadline after now.
    fn advance(&self) {
        self.now.set(
            self.earliest()
                .expect("the future is pending without a deadline: it stalls"),
        );
    }
}

/// A sleep on the fake clock: ready `ns` nanoseconds after its first poll.
struct Sleep<'c> {
    clock: &'c Clock,
    ns: u64,
    registered: Option<(u64, u64)>,
}

impl<'c> Sleep<'c> {
    fn new(clock: &'c Clock, ns: u64) -> Self {
        Self {
            clock,
            ns,
            registered: None,
        }
    }
}

impl Future for Sleep<'_> {
    type Output = ();

    fn poll(mut self: Pinned<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        let (clock, ns) = (self.clock, self.ns);
        let (_, deadline) = *self.registered.get_or_insert_with(|| {
            let deadline = clock.now() + ns;
            (clock.register(deadline), deadline)
        });
        if clock.now() >= deadline {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

impl Drop for Sleep<'_> {
    fn drop(&mut self) {
        if let Some((id, _)) = self.registered {
            self.clock.remove(id);
        }
    }
}

/// Polls `fut` once with a no-op waker.
pub(crate) fn poll_once<F: Future>(fut: Pinned<&mut F>) -> Poll<F::Output> {
    fut.poll(&mut Context::from_waker(Waker::noop()))
}

/// Runs `fut` to its end on `clock`.
pub(crate) fn block_on<F: Future>(clock: &Clock, fut: F) -> F::Output {
    let mut fut = pin!(fut);
    loop {
        if let Poll::Ready(output) = poll_once(fut.as_mut()) {
            return output;
        }
        clock.advance();
    }
}

/// Runs `fut` on `clock` through every deadline up to `until_ns`, then drops it unfinished.
pub(crate) fn run_until<F: Future>(clock: &Clock, fut: F, until_ns: u64) {
    let mut fut = pin!(fut);
    assert!(
        poll_once(fut.as_mut()).is_pending(),
        "the future ended before it was dropped"
    );
    while clock.earliest().is_some_and(|next| next <= until_ns) {
        clock.advance();
        assert!(
            poll_once(fut.as_mut()).is_pending(),
            "the future ended before it was dropped"
        );
    }
}

/// The fake time port.
#[derive(Debug)]
pub(crate) struct FakeDelay<'c> {
    clock: &'c Clock,
    /// The length of each delay, in nanoseconds.
    pub(crate) delays: Vec<u64>,
}

impl<'c> FakeDelay<'c> {
    pub(crate) fn new(clock: &'c Clock) -> Self {
        Self {
            clock,
            delays: Vec::new(),
        }
    }
}

impl DelayNs for FakeDelay<'_> {
    async fn delay_ns(&mut self, ns: u32) {
        self.delays.push(u64::from(ns));
        Sleep::new(self.clock, u64::from(ns)).await;
    }

    async fn delay_us(&mut self, us: u32) {
        self.delays.push(u64::from(us) * 1_000);
        Sleep::new(self.clock, u64::from(us) * 1_000).await;
    }
}

/// One I2C op of the script: its duration and its outcome, with the bytes it reads.
#[derive(Debug, Clone)]
pub(crate) struct Script {
    pub(crate) us: u64,
    pub(crate) outcome: Result<Vec<u8>, I2cFailure>,
}

/// What the I2C driver saw of one transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Seen {
    Write(u8, Vec<u8>),
    Read(u8, usize),
    WriteRead(u8, Vec<u8>, usize),
}

/// One call of the hardware port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    I2c(Seen),
    I2cConfigure(u32),
    CopyIn(u32, Vec<u8>),
    CopyOut(u32, usize),
    Read(ReadReg),
    Write(WriteReg, u32),
    DmaConfigure(u8, ChannelConfig),
    DmaTrigger(u16),
    Pad(u8, PadControl),
    Funcsel(u8, Function),
}

/// One bridge channel of the fake DMA.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FakeChannel {
    /// `CTRL`, without `BUSY`.
    pub(crate) ctrl: u32,
    /// When a started stream begins, in nanoseconds: a chained channel's when the channel before it ends.
    pub(crate) busy_from: u64,
    /// When a started stream ends, in nanoseconds; `None` while idle.
    pub(crate) busy_until: Option<u64>,
    /// The transfer count left while busy.
    pub(crate) remaining: u32,
}

/// A channel's `CTRL` after a write of `value` over `old`: `READ_ERROR` and `WRITE_ERROR` clear where `value` has a 1
/// and stay otherwise (DS §12.6.10, p. 1041), and every other bit takes `value`'s.
fn written_ctrl(old: u32, value: u32) -> u32 {
    let errors = regs::READ_ERROR | regs::WRITE_ERROR;
    value & !errors | old & errors & !value
}

/// The fake hardware: it records every call with its time, keeps an arena, the DMA channels, and each block's `CTRL`,
/// and runs scripted I2C ops.
#[derive(Debug)]
pub(crate) struct FakeHardware<'c> {
    clock: &'c Clock,
    pub(crate) log: Vec<(u64, Event)>,
    pub(crate) arena: Vec<u8>,
    pub(crate) i2c: VecDeque<Script>,
    pub(crate) channels: [FakeChannel; 8],
    /// How long a started stream runs, in nanoseconds.
    pub(crate) stream_ns: u64,
    pub(crate) pio_ctrl: [u32; 3],
    /// The reads of `CHAN_ABORT` that still see the bits of the last write.
    pub(crate) abort_reads: u32,
    abort_bits: u32,
    /// The value of every other register read; a register not listed reads 0.
    pub(crate) regs: Vec<(ReadReg, u32)>,
}

impl<'c> FakeHardware<'c> {
    pub(crate) fn new(clock: &'c Clock, arena: usize) -> Self {
        Self {
            clock,
            log: Vec::new(),
            arena: std::vec![0; arena],
            i2c: VecDeque::new(),
            channels: [FakeChannel::default(); 8],
            stream_ns: 0,
            pio_ctrl: [0; 3],
            abort_reads: 0,
            abort_bits: 0,
            regs: Vec::new(),
        }
    }

    fn record(&mut self, event: Event) {
        self.log.push((self.clock.now(), event));
    }

    /// The events since the log was last taken.
    pub(crate) fn take(&mut self) -> Vec<Event> {
        self.log.drain(..).map(|(_, event)| event).collect()
    }

    fn channel(&self, ch: BridgeChannel) -> FakeChannel {
        self.channels[usize::from(ch.get())]
    }

    fn busy(&self, ch: BridgeChannel) -> bool {
        let channel = self.channel(ch);
        channel
            .busy_until
            .is_some_and(|end| (channel.busy_from..end).contains(&self.clock.now()))
    }

    /// A write of `bits` to `CHAN_ABORT`: the channels stop at once.
    fn abort(&mut self, bits: u32) {
        self.abort_bits = bits;
        let aborted = self
            .channels
            .iter_mut()
            .enumerate()
            .filter(|(n, _)| bits >> n & 1 == 1);
        for (_, channel) in aborted {
            channel.busy_until = None;
        }
    }

    /// Starts channel `n` at `at`; when it finishes, it starts the channel its `CHAIN_TO` names, unless that's itself
    /// (DS §12.6.3.2 and §12.6.10). The bridge refuses a chain that leaves the bridge channels or closes a cycle, so
    /// the walk ends.
    fn start(&mut self, n: usize, at: u64) {
        let mut next = Some((n, at));
        while let Some((n, at)) = next {
            let end = at + self.stream_ns;
            let channel = &mut self.channels[n];
            channel.busy_from = at;
            channel.busy_until = Some(end);
            let target = ((channel.ctrl & regs::CHAIN_TO) >> regs::CHAIN_TO_SHIFT) as usize;
            next = (target != n).then_some((target, end));
        }
    }

    fn block(block: Block) -> usize {
        match block {
            Block::Pio0 => 0,
            Block::Pio1 => 1,
            Block::Pio2 => 2,
        }
    }

    fn register(&self, reg: ReadReg) -> u32 {
        self.regs
            .iter()
            .find(|(listed, _)| *listed == reg)
            .map_or(0, |&(_, value)| value)
    }

    fn seen(transfer: &I2cTransfer<'_>) -> Seen {
        match transfer {
            I2cTransfer::Write { addr, bytes } => Seen::Write(addr.get(), bytes.get().to_vec()),
            I2cTransfer::Read { addr, buf } => Seen::Read(addr.get(), buf.len()),
            I2cTransfer::WriteRead { addr, bytes, buf } => {
                Seen::WriteRead(addr.get(), bytes.get().to_vec(), buf.len())
            }
        }
    }
}

impl Hardware for FakeHardware<'_> {
    async fn i2c(&mut self, transfer: I2cTransfer<'_>) -> Result<(), I2cFailure> {
        self.record(Event::I2c(Self::seen(&transfer)));
        let script = self.i2c.pop_front().expect("an I2C op without a script");
        Sleep::new(self.clock, script.us * 1_000).await;
        let read = script.outcome?;
        if let I2cTransfer::Read { buf, .. } | I2cTransfer::WriteRead { buf, .. } = transfer {
            buf.copy_from_slice(&read);
        }
        Ok(())
    }

    fn i2c_configure(&mut self, speed: I2cSpeed) {
        self.record(Event::I2cConfigure(speed.get().get()));
    }

    fn copy_in(&mut self, offset: u32, bytes: &[u8]) {
        self.record(Event::CopyIn(offset, bytes.to_vec()));
        let start = offset as usize;
        self.arena[start..start + bytes.len()].copy_from_slice(bytes);
    }

    fn copy_out(&mut self, offset: u32, out: &mut [u8]) {
        self.record(Event::CopyOut(offset, out.len()));
        let start = offset as usize;
        out.copy_from_slice(&self.arena[start..start + out.len()]);
    }

    fn read(&mut self, reg: ReadReg) -> u32 {
        self.record(Event::Read(reg));
        match reg {
            ReadReg::DmaCtrl(ch) => {
                let busy = if self.busy(ch) { regs::DMA_BUSY } else { 0 };
                self.channel(ch).ctrl | busy
            }
            ReadReg::DmaTransCount(ch) if self.busy(ch) => self.channel(ch).remaining,
            ReadReg::DmaChanAbort if self.abort_reads > 0 => {
                self.abort_reads -= 1;
                self.abort_bits
            }
            ReadReg::PioCtrl(block) => self.pio_ctrl[Self::block(block)],
            other => self.register(other),
        }
    }

    fn write(&mut self, reg: WriteReg, value: u32) {
        self.record(Event::Write(reg, value));
        match reg {
            WriteReg::DmaCtrl(ch) => {
                let channel = &mut self.channels[usize::from(ch.get())];
                channel.ctrl = written_ctrl(channel.ctrl, value);
            }
            WriteReg::DmaChanAbort => self.abort(value),
            WriteReg::PioCtrl(block) => self.pio_ctrl[Self::block(block)] = value,
            WriteReg::DmaTimer(_) | WriteReg::PioGpioBase(_) => {}
        }
    }

    fn dma_configure(&mut self, ch: BridgeChannel, config: &ChannelConfig) {
        self.record(Event::DmaConfigure(ch.get(), *config));
        let channel = &mut self.channels[usize::from(ch.get())];
        channel.ctrl = written_ctrl(channel.ctrl, config.ctrl);
        channel.remaining = config.count.get();
    }

    fn dma_trigger(&mut self, channels: Channels) {
        self.record(Event::DmaTrigger(u16::from(channels)));
        let now = self.clock.now();
        for ch in channels.iter() {
            self.start(usize::from(ch.get()), now);
        }
    }

    fn pad(&mut self, pin: Pin, pad: PadControl) {
        self.record(Event::Pad(pin.get(), pad));
    }

    fn funcsel(&mut self, pin: Pin, function: Function) {
        self.record(Event::Funcsel(pin.get(), function));
    }
}
