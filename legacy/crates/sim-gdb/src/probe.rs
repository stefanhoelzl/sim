//! [`Gdb`]: a GDB stub as a debug probe (debug.md). It speaks the GDB Remote Serial
//! Protocol on the host requests addressed to it (the host-input inbox) and writes its replies to a sink; it
//! reaches the machine only as a real probe does, through the debug access port: memory as debug-master bus
//! accesses, registers through `DCRSR`/`DCRDR`, run control through `DHCSR` (`C_HALT`, `C_STEP`), breakpoints
//! through the FPB, the stop reason from `DFSR` [DDI0553 rB.z §D1.2.38-39]. A plain state machine: the target
//! runs or is halted between events, and a packet may arrive in pieces.
//!
//! On `Attached` it halts the core, as a debugger connecting expects a stopped target; with [`Gdb::no_wait`] the core
//! runs instead, until the front end tells that a debugger connected by sending `0x03` (see below). `c` and `s`
//! resume the core and the next halt (`Halted`) sends the stop reply. A halt the debugger did not ask for with `c`,
//! `s` or `0x03` while it ran (a connect) sends none: the debugger's first `?` gets the stop reply, as an
//! unsolicited packet would be taken for the reply to another request.

use std::io::Write;

use sim_types::{Addr, DebugAccess, DebugEvent, MemFault, Probe, ProbeAction};

use crate::breakpoints::{Breakpoints, InsertError};
use crate::packet::{self, Decoder, Frame};
use crate::target::{self, DFSR, DHCSR, PC};

/// `DHCSR` writes: `DBGKEY` [31:16], `C_DEBUGEN` [0], `C_HALT` [1], `C_STEP` [2] [DDI0553 rB.z §D1.2.39 p.1531].
const DEBUG: u32 = 0xA05F_0001;
const C_HALT: u32 = 1 << 1;
const C_STEP: u32 = 1 << 2;
/// `DHCSR.S_HALT` [17]: the core is in Debug state [DDI0553 rB.z §D1.2.39 p.1531].
const S_HALT: u32 = 1 << 17;
/// `DFSR.HALTED` [0] (a halt request or a step) [DDI0553 rB.z §D1.2.38 p.1529].
const DFSR_HALTED: u32 = 1 << 0;
/// Signals of the stop replies [GDB manual, Stop Reply Packets].
const SIGINT: u8 = 2;
const SIGTRAP: u8 = 5;
/// The largest packet the stub takes (`PacketSize`), and so the most bytes one `m` reads.
const PACKET_SIZE: usize = 0x1000;
/// Error replies: errno values [GDB manual, Packets].
const EFAULT: u8 = 14;
const EBUSY: u8 = 16;
const EINVAL: u8 = 22;
const ENOSPC: u8 = 28;

/// What the debugger and the target are doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run {
    /// The core is halted (or halting) and the debugger issues commands.
    Halted,
    /// The core runs after `c` or `s`; its halt gets a stop reply.
    Running,
    /// The core runs and the debugger asked to stop it (`0x03`).
    Interrupted,
    /// The debugger detached (`D`) or has not connected yet ([`Gdb::no_wait`]): the core runs, its halts are not
    /// this probe's.
    Detached,
    /// The core runs and a debugger connected (`0x03` while [`Run::Detached`]): its halt gets no reply.
    Connecting,
}

/// What the stub could not do outside a packet's reply.
#[derive(Debug, thiserror::Error)]
pub enum GdbError {
    /// A reply could not be written to the sink.
    #[error("GDB reply not delivered: {0}")]
    Sink(#[from] std::io::Error),
    /// A debug register access faulted while connecting or serving a halt.
    #[error(transparent)]
    Memory(#[from] MemFault),
}

/// Why a packet failed: its error reply.
#[derive(Debug)]
enum Fail {
    /// Malformed, or no such register.
    Invalid,
    /// The register set is reachable only while the core is halted.
    Busy,
    /// A hardware breakpoint without a free comparator.
    NoSpace,
    /// The access port faulted.
    Fault,
}

impl From<MemFault> for Fail {
    fn from(_: MemFault) -> Self {
        Self::Fault
    }
}

impl From<InsertError> for Fail {
    fn from(e: InsertError) -> Self {
        match e {
            InsertError::NoComparator => Self::NoSpace,
            InsertError::Memory(_) => Self::Fault,
        }
    }
}

impl Fail {
    /// The `E nn` reply.
    fn reply(self) -> Vec<u8> {
        let errno = match self {
            Self::Invalid => EINVAL,
            Self::Busy => EBUSY,
            Self::NoSpace => ENOSPC,
            Self::Fault => EFAULT,
        };
        let mut out = vec![b'E'];
        packet::push_hex(&mut out, &[errno]);
        out
    }
}

/// A packet's reply payload, or the failure that is its reply.
type Reply = Result<Vec<u8>, Fail>;

/// The GDB stub, writing its replies (with the acknowledgments) to the sink `W` (e.g. a `Vec<u8>` in tests,
/// the connection's writer in the GDB server).
#[derive(Debug)]
pub struct Gdb<W> {
    sink: W,
    rx: Decoder,
    /// The last reply sent, for a retransmission on `-`.
    last: Vec<u8>,
    run: Run,
    /// The signal of the last stop.
    signal: u8,
    breakpoints: Breakpoints,
    /// `k` was received: the run ends.
    killed: bool,
    error: Option<GdbError>,
    /// `Attached` halts the core (the default).
    wait: bool,
}

impl<W: Write + Send + 'static> Gdb<W> {
    /// A stub writing to `sink`.
    #[must_use]
    pub fn new(sink: W) -> Self {
        Self {
            sink,
            rx: Decoder::default(),
            last: Vec::new(),
            run: Run::Halted,
            signal: SIGTRAP,
            breakpoints: Breakpoints::default(),
            killed: false,
            error: None,
            wait: true,
        }
    }

    /// The stub does not halt the core when it attaches: the core runs until the front end sends `0x03` to
    /// tell that a debugger connected, which halts it.
    #[must_use]
    pub const fn no_wait(mut self) -> Self {
        self.wait = false;
        self
    }

    /// The sink (e.g. the replies a `Vec<u8>` collected).
    #[must_use]
    pub const fn sink(&self) -> &W {
        &self.sink
    }

    /// The first failure outside a packet's reply, if any (the stub carries on).
    #[must_use]
    pub const fn error(&self) -> Option<&GdbError> {
        self.error.as_ref()
    }

    fn note<T>(&mut self, r: Result<T, impl Into<GdbError>>) -> Option<T> {
        r.map_err(|e| {
            self.error.get_or_insert(e.into());
        })
        .ok()
    }

    /// Writes `bytes` to the sink.
    fn send(&mut self, bytes: &[u8]) {
        let sent = self.sink.write_all(bytes).and_then(|()| self.sink.flush());
        self.note(sent);
    }

    /// Attach: enable halting debug and halt the core (unless it runs until a debugger connects), set up the FPB.
    /// A restore attaches the probe again (snapshots.md "Restoring") while the debugger may wait for the stop of a `c`,
    /// `s` or Ctrl-C: the machine is another one now, so this halt is that stop and its `Halted` sends the reply
    /// (also for a stub that does not wait for a connect: the debugger is connected). Else nobody waits, and the
    /// debugger asks (`?`) when it needs the stop.
    fn attach(&mut self, t: &mut dyn DebugAccess) {
        self.signal = SIGTRAP;
        let waiting = matches!(self.run, Run::Running | Run::Interrupted);
        let dhcsr = if waiting {
            self.run = Run::Running;
            DEBUG | C_HALT
        } else if self.wait {
            self.run = Run::Halted;
            DEBUG | C_HALT
        } else {
            self.run = Run::Detached;
            DEBUG
        };
        let halted = t.write_word(DHCSR, dhcsr);
        self.note(halted);
        let fpb = self.breakpoints.attach(t);
        self.note(fpb);
    }

    /// The core halted: clear the reason in `DFSR` and send the stop reply the debugger waits for.
    fn halted(&mut self, t: &mut dyn DebugAccess) -> ProbeAction {
        if self.run == Run::Detached {
            return ProbeAction::Pass;
        }
        let dfsr = t
            .read_word(DFSR)
            .and_then(|v| t.write_word(DFSR, v).map(|()| v));
        let dfsr = self.note(dfsr).unwrap_or(0);
        let waiting = matches!(self.run, Run::Running | Run::Interrupted);
        self.signal = if self.run == Run::Interrupted && dfsr == DFSR_HALTED {
            SIGINT
        } else {
            SIGTRAP
        };
        self.run = Run::Halted;
        if waiting {
            self.reply(&stop_reply(self.signal));
        }
        ProbeAction::Continue
    }

    /// Sends the reply `payload` (kept for a retransmission).
    fn reply(&mut self, payload: &[u8]) {
        let framed = packet::frame(payload);
        self.send(&framed);
        self.last = framed;
    }

    /// One frame from the debugger.
    fn frame(&mut self, f: Frame, t: &mut dyn DebugAccess) {
        match f {
            Frame::Ack => {}
            Frame::Nak => {
                let last = std::mem::take(&mut self.last);
                self.send(&last);
                self.last = last;
            }
            Frame::BadChecksum => self.send(b"-"),
            Frame::Interrupt => self.interrupt(t),
            Frame::Packet(p) => {
                self.send(b"+");
                if let Some(reply) = self.packet(&p, t) {
                    self.reply(&reply.unwrap_or_else(Fail::reply));
                }
            }
        }
    }

    /// `0x03`: halt a running core; its halt sends the stop reply. While no debugger is connected (detached) it
    /// is the front end's sign of a new connection: the halt sends none, and a core that halted on its own while
    /// nobody was connected (its halt was not this probe's) is taken as halted now.
    fn interrupt(&mut self, t: &mut dyn DebugAccess) {
        match self.run {
            Run::Running => self.run = Run::Interrupted,
            Run::Detached => {
                self.run = Run::Connecting;
                let status = t.read_word(DHCSR);
                if self.note(status).is_some_and(|s| s & S_HALT != 0) {
                    self.halted(t);
                    return;
                }
            }
            _ => return,
        }
        let halt = t.write_word(DHCSR, DEBUG | C_HALT);
        self.note(halt);
    }

    /// One packet: its reply, `None` for the packets without one (`c`, `s` reply when the core halts; `k`).
    fn packet(&mut self, p: &[u8], t: &mut dyn DebugAccess) -> Option<Reply> {
        let Some((&cmd, args)) = p.split_first() else {
            return Some(Ok(Vec::new()));
        };
        let reply = match cmd {
            b'?' => Ok(stop_reply(self.signal)),
            b'g' | b'G' | b'p' | b'P' => self.registers(cmd, args, t),
            b'm' => read_memory(args, t),
            b'M' => write_memory(args, t),
            b'Z' | b'z' => self.breakpoint(cmd == b'Z', args, t),
            b'c' | b's' => return self.resume(cmd == b's', args, t).err().map(Err),
            b'D' => self.detach(t),
            b'k' => {
                self.killed = true;
                return None;
            }
            b'q' => Ok(query(args)),
            _ => Ok(Vec::new()),
        };
        Some(reply)
    }

    /// `g`, `G`, `p`, `P`: the register set, while the core is halted (`DCRSR` transfers need Debug state).
    fn registers(&self, cmd: u8, args: &[u8], t: &mut dyn DebugAccess) -> Reply {
        if self.run != Run::Halted {
            return Err(Fail::Busy);
        }
        match cmd {
            b'g' => Ok(hex(&target::read_all(t)?)),
            b'G' => {
                let data = packet::parse_bytes(args).ok_or(Fail::Invalid)?;
                ok_if(target::write_all(t, &data)?)
            }
            b'p' => {
                let n = number(args)?;
                Ok(hex(&target::read_register(t, n)?.ok_or(Fail::Invalid)?))
            }
            _ => {
                let (n, value) = split(args, b'=')?;
                let data = packet::parse_bytes(value).ok_or(Fail::Invalid)?;
                ok_if(target::write_register(t, number(n)?, &data)?)
            }
        }
    }

    /// `Z0`/`Z1` (`type,addr,kind`) set, `z0`/`z1` remove a breakpoint; other types are not supported. The kind
    /// (the instruction's size) does not matter: comparator and `BKPT` both act at the first halfword.
    fn breakpoint(&mut self, insert: bool, args: &[u8], t: &mut dyn DebugAccess) -> Reply {
        let (ty, rest) = split(args, b',')?;
        let hardware = match ty {
            b"0" => false,
            b"1" => true,
            _ => return Ok(Vec::new()),
        };
        let (addr, _kind) = split(rest, b',')?;
        let addr = packet::parse_u32(addr).ok_or(Fail::Invalid)?;
        if insert {
            self.breakpoints.insert(t, addr, hardware)?;
        } else {
            self.breakpoints.remove(t, addr)?;
        }
        Ok(b"OK".to_vec())
    }

    /// `c [addr]` / `s [addr]`: resume (stepping one instruction) at `addr` or where the core stopped.
    fn resume(&mut self, step: bool, args: &[u8], t: &mut dyn DebugAccess) -> Result<(), Fail> {
        if self.run != Run::Halted {
            return Err(Fail::Busy);
        }
        if !args.is_empty() {
            let pc = packet::parse_u32(args).ok_or(Fail::Invalid)?;
            target::write_register(t, PC, &pc.to_le_bytes())?;
        }
        t.write_word(DHCSR, if step { DEBUG | C_STEP } else { DEBUG })?;
        self.run = Run::Running;
        Ok(())
    }

    /// `D`: remove the breakpoints and let the core run (halting debug stays enabled for other probes).
    fn detach(&mut self, t: &mut dyn DebugAccess) -> Reply {
        self.breakpoints.clear(t)?;
        t.write_word(DHCSR, DEBUG)?;
        self.run = Run::Detached;
        Ok(b"OK".to_vec())
    }

    /// Bytes from the debugger, frame by frame; `k` ends the run.
    fn receive(&mut self, bytes: &[u8], t: &mut dyn DebugAccess) -> ProbeAction {
        for &b in bytes {
            if let Some(f) = self.rx.push(b) {
                self.frame(f, t);
            }
        }
        if self.killed {
            ProbeAction::Exit(0)
        } else {
            ProbeAction::Continue
        }
    }
}

impl<W: Write + Send + 'static> Probe for Gdb<W> {
    /// `Attached`: halts the core (unless [`Gdb::no_wait`]) and passes the event on. `Halted`: the stop reply (passed
    /// on after `D`).
    /// `HostRequest`: RSP bytes; `k` ends the run (exit code 0). No wakeups.
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => {
                self.attach(t);
                ProbeAction::Pass
            }
            DebugEvent::Halted => self.halted(t),
            DebugEvent::Wake => ProbeAction::Pass,
            DebugEvent::HostRequest(bytes) => self.receive(bytes, t),
        }
    }
}

/// `S nn`.
fn stop_reply(signal: u8) -> Vec<u8> {
    let mut out = vec![b'S'];
    packet::push_hex(&mut out, &[signal]);
    out
}

fn hex(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 * data.len());
    packet::push_hex(&mut out, data);
    out
}

fn ok_if(done: bool) -> Reply {
    if done {
        Ok(b"OK".to_vec())
    } else {
        Err(Fail::Invalid)
    }
}

/// The two parts of `s` around the first `sep`.
fn split(s: &[u8], sep: u8) -> Result<(&[u8], &[u8]), Fail> {
    let i = s.iter().position(|&b| b == sep).ok_or(Fail::Invalid)?;
    Ok((&s[..i], &s[i + 1..]))
}

/// A register number.
fn number(s: &[u8]) -> Result<usize, Fail> {
    packet::parse_hex(s)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(Fail::Invalid)
}

/// `addr,length`.
fn range(s: &[u8]) -> Result<(u32, usize), Fail> {
    let (addr, len) = split(s, b',')?;
    let addr = packet::parse_u32(addr).ok_or(Fail::Invalid)?;
    let len = packet::parse_u32(len).ok_or(Fail::Invalid)?;
    Ok((addr, usize::try_from(len).unwrap_or(usize::MAX)))
}

/// `m addr,length`: at most half a packet of bytes (a stub may return fewer than asked).
fn read_memory(args: &[u8], t: &mut dyn DebugAccess) -> Reply {
    let (addr, len) = range(args)?;
    let mut buf = vec![0; len.min(PACKET_SIZE / 2)];
    t.read(Addr::new(addr), &mut buf)?;
    Ok(hex(&buf))
}

/// `M addr,length:XX..`.
fn write_memory(args: &[u8], t: &mut dyn DebugAccess) -> Reply {
    let (head, data) = split(args, b':')?;
    let (addr, len) = range(head)?;
    let data = packet::parse_bytes(data).ok_or(Fail::Invalid)?;
    if data.len() != len {
        return Err(Fail::Invalid);
    }
    t.write(Addr::new(addr), &data)?;
    Ok(b"OK".to_vec())
}

/// The reply to `qSupported`: the largest packet the stub takes and the target description it offers.
pub(crate) fn supported_reply() -> String {
    format!("PacketSize={PACKET_SIZE:x};qXfer:features:read+")
}

/// `q` packets: `qSupported`, `qXfer:features:read`, `qAttached`; others are not supported (empty reply).
fn query(args: &[u8]) -> Vec<u8> {
    if args.starts_with(b"Supported") {
        supported_reply().into_bytes()
    } else if let Some(xfer) = args.strip_prefix(b"Xfer:features:read:") {
        features(xfer).unwrap_or_else(Fail::reply)
    } else if args == b"Attached" {
        b"1".to_vec()
    } else {
        Vec::new()
    }
}

/// `qXfer:features:read:target.xml:offset,length`: `m` and a part of the description, `l` with its last part.
fn features(args: &[u8]) -> Reply {
    let (annex, window) = split(args, b':')?;
    if annex != b"target.xml" {
        return Err(Fail::Invalid);
    }
    let (offset, len) = range(window)?;
    let xml = target::description();
    let start = usize::try_from(offset).unwrap_or(usize::MAX).min(xml.len());
    let end = start.saturating_add(len).min(xml.len());
    let mut out = vec![if end < xml.len() { b'm' } else { b'l' }];
    packet::push_escaped(&mut out, &xml.as_bytes()[start..end]);
    Ok(out)
}

#[cfg(test)]
#[path = "probe/tests.rs"]
mod tests;
