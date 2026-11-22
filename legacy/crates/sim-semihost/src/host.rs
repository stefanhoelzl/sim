//! The semihosting host: decodes one call and performs it against guest memory and the host ports.

use std::{fmt, io};

use sim_types::{Addr, Instant, MemFault};

use crate::config::Config;
use crate::console::{Console, Stream};
use crate::exit::Exit;
use crate::files::{Access, Errno, FileId, Files, OpenMode};
use crate::mem::{GuestMemory, read_bytes, read_fields, write_fields};

/// Operation numbers ([SEMIHOST] "Semihosting operations").
mod op {
    /// [SEMIHOST] `SYS_OPEN (0x01)`.
    pub(super) const SYS_OPEN: u32 = 0x01;
    /// [SEMIHOST] `SYS_CLOSE (0x02)`.
    pub(super) const SYS_CLOSE: u32 = 0x02;
    /// [SEMIHOST] `SYS_WRITEC (0x03)`.
    pub(super) const SYS_WRITEC: u32 = 0x03;
    /// [SEMIHOST] `SYS_WRITE0 (0x04)`.
    pub(super) const SYS_WRITE0: u32 = 0x04;
    /// [SEMIHOST] `SYS_WRITE (0x05)`.
    pub(super) const SYS_WRITE: u32 = 0x05;
    /// [SEMIHOST] `SYS_READ (0x06)`.
    pub(super) const SYS_READ: u32 = 0x06;
    /// [SEMIHOST] `SYS_READC (0x07)`.
    pub(super) const SYS_READC: u32 = 0x07;
    /// [SEMIHOST] `SYS_ISERROR (0x08)`.
    pub(super) const SYS_ISERROR: u32 = 0x08;
    /// [SEMIHOST] `SYS_ISTTY (0x09)`.
    pub(super) const SYS_ISTTY: u32 = 0x09;
    /// [SEMIHOST] `SYS_SEEK (0x0A)`.
    pub(super) const SYS_SEEK: u32 = 0x0A;
    /// [SEMIHOST] `SYS_FLEN (0x0C)`.
    pub(super) const SYS_FLEN: u32 = 0x0C;
    /// [SEMIHOST] `SYS_TMPNAM (0x0D)`: refused, returns -1 ("–1 if an error occurs").
    pub(super) const SYS_TMPNAM: u32 = 0x0D;
    /// [SEMIHOST] `SYS_REMOVE (0x0E)`: refused, returns -1 (a "nonzero, host-specific error code").
    pub(super) const SYS_REMOVE: u32 = 0x0E;
    /// [SEMIHOST] `SYS_RENAME (0x0F)`: refused, returns -1 (a "nonzero, host-specific error code").
    pub(super) const SYS_RENAME: u32 = 0x0F;
    /// [SEMIHOST] `SYS_CLOCK (0x10)`.
    pub(super) const SYS_CLOCK: u32 = 0x10;
    /// [SEMIHOST] `SYS_TIME (0x11)`.
    pub(super) const SYS_TIME: u32 = 0x11;
    /// [SEMIHOST] `SYS_SYSTEM (0x12)`: refused, returns -1 as the command's status; nothing ever runs on
    /// the host.
    pub(super) const SYS_SYSTEM: u32 = 0x12;
    /// [SEMIHOST] `SYS_ERRNO (0x13)`.
    pub(super) const SYS_ERRNO: u32 = 0x13;
    /// [SEMIHOST] `SYS_GET_CMDLINE (0x15)`.
    pub(super) const SYS_GET_CMDLINE: u32 = 0x15;
    /// [SEMIHOST] `SYS_HEAPINFO (0x16)`.
    pub(super) const SYS_HEAPINFO: u32 = 0x16;
    /// [SEMIHOST] `SYS_EXIT (0x18)`.
    pub(super) const SYS_EXIT: u32 = 0x18;
    /// [SEMIHOST] `SYS_EXIT_EXTENDED (0x20)`.
    pub(super) const SYS_EXIT_EXTENDED: u32 = 0x20;
    /// [SEMIHOST] `SYS_ELAPSED (0x30)`.
    pub(super) const SYS_ELAPSED: u32 = 0x30;
    /// [SEMIHOST] `SYS_TICKFREQ (0x31)`.
    pub(super) const SYS_TICKFREQ: u32 = 0x31;
}

/// Most guest handles open at once.
const MAX_HANDLES: usize = 64;
/// Longest `SYS_OPEN` path accepted, in bytes.
const MAX_PATH: u32 = 1024;
/// Contents of `:semihosting-features` ([SEMIHOST] "Semihosting feature bit reporting sequence format"):
/// magic `SHFB`, then feature byte 0 with `SH_EXT_EXIT_EXTENDED` (bit 0) and `SH_EXT_STDOUT_STDERR` (bit 1).
const FEATURES: [u8; 5] = [0x53, 0x48, 0x46, 0x42, 0b11];

/// Guest-visible failure value (-1).
const FAIL: u32 = u32::MAX;
/// Bytes `SYS_WRITE0` buffers before passing them to the console.
const CHUNK: u32 = 256;
/// Most bytes one `SYS_READ` asks a port for (bounds the host buffer a guest length can request).
const MAX_READ: u32 = 1 << 20;
const PS_PER_CENTISECOND: u64 = 10_000_000_000;
const PS_PER_SECOND: u64 = 1_000_000_000_000;

/// One semihosting call: the trapping core's registers and the simulated time of the trap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// Operation number (OPERATION NUMBER REGISTER, r0).
    pub op: u32,
    /// Parameter (PARAMETER REGISTER, r1).
    pub param: u32,
    /// Simulated time of the call; the only time source of `SYS_CLOCK`, `SYS_TIME` and `SYS_ELAPSED`.
    pub now: Instant,
}

impl Call {
    /// Whether the result depends on [`Call::now`]: `SYS_CLOCK`, `SYS_TIME` and `SYS_ELAPSED`. A caller
    /// without a time base refuses these instead of passing a made-up time.
    #[must_use]
    pub fn reads_time(&self) -> bool {
        matches!(self.op, op::SYS_CLOCK | op::SYS_TIME | op::SYS_ELAPSED)
    }
}

/// The host ports one call may use (low call rate, so `dyn`).
pub struct Host<'a> {
    /// Console for `:tt`, `SYS_WRITEC`, `SYS_WRITE0`, `SYS_READC`.
    pub console: &'a mut dyn Console,
    /// Host files for ordinary `SYS_OPEN` paths; `None` (the default choice) makes them fail with `ENOENT`.
    pub files: Option<&'a mut dyn Files>,
}

impl fmt::Debug for Host<'_> {
    /// The ports are trait objects without `Debug`; only whether there are host files shows.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Host")
            .field("files", &self.files.is_some())
            .finish_non_exhaustive()
    }
}

/// What the caller does after a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Write this value to the RETURN REGISTER (r0) and continue after the trap instruction. For
    /// `SYS_WRITEC`/`SYS_WRITE0`, whose r0 is "corrupted" by specification, the value is 0.
    Return(u32),
    /// Stop the simulation.
    Exit(Exit),
}

/// A call the host could not perform. Guest state may be partly updated (e.g. a buffer partly written).
#[derive(Debug, thiserror::Error)]
pub enum SemihostError {
    /// An argument block or buffer is not accessible.
    #[error(transparent)]
    Memory(#[from] MemFault),
    /// The operation number is not one the specification defines (reserved, user-defined or unknown).
    #[error("semihosting operation {0:#x} is not supported")]
    Unsupported(u32),
    /// A `SYS_WRITE0` string has no terminator before the end of the address space.
    #[error("SYS_WRITE0 string at {:#010x} has no terminator", .0.get())]
    UnterminatedString(Addr),
    /// The host console failed.
    #[error("semihosting console: {0}")]
    Console(#[from] io::Error),
}

type OpResult = Result<u32, SemihostError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handle {
    Stdin,
    Out(Stream),
    Features { pos: u32 },
    File(FileId),
}

/// Semihosting host state: open handles and `errno`. One per machine; time comes from the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Semihost {
    config: Config,
    handles: [Option<Handle>; MAX_HANDLES],
    errno: u32,
}

impl Semihost {
    /// A host with no open handles and `errno` 0.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config,
            handles: [None; MAX_HANDLES],
            errno: 0,
        }
    }

    /// Performs `call`.
    ///
    /// Data blocks use 32-bit little-endian fields ([SEMIHOST] "The semihosting interface"). Guest-level
    /// failures (bad handle, missing file) are not errors: they return -1 or the documented failure value
    /// and set `SYS_ERRNO`.
    ///
    /// # Errors
    /// [`SemihostError`] if guest memory faults, the operation is unsupported, a `SYS_WRITE0` string is
    /// unterminated or the console fails.
    pub fn handle<M: GuestMemory + ?Sized>(
        &mut self,
        call: Call,
        mem: &mut M,
        host: &mut Host<'_>,
    ) -> Result<Outcome, SemihostError> {
        let Call { op, param, now } = call;
        let p = Addr::new(param);
        let r0: OpResult = match op {
            op::SYS_OPEN => self.open(p, mem, host),
            op::SYS_CLOSE => self.close(p, mem, host),
            op::SYS_WRITEC => write_c(p, mem, host.console),
            op::SYS_WRITE0 => write_0(p, mem, host.console),
            op::SYS_WRITE => self.write(p, mem, host),
            op::SYS_READ => self.read(p, mem, host),
            op::SYS_READC => read_c(host.console),
            op::SYS_ISERROR => is_error(p, mem),
            op::SYS_ISTTY => self.is_tty(p, mem),
            op::SYS_SEEK => self.seek(p, mem, host),
            op::SYS_FLEN => self.flen(p, mem, host),
            op::SYS_CLOCK => Ok(clock(now)),
            op::SYS_TIME => Ok(self.time(now)),
            op::SYS_ERRNO => Ok(self.errno),
            op::SYS_GET_CMDLINE => self.cmdline(p, mem),
            op::SYS_HEAPINFO => self.heap_info(p, mem),
            op::SYS_ELAPSED => self.elapsed(p, mem, now),
            op::SYS_TICKFREQ => Ok(self.config.tick_hz.get()),
            // Host file-system changes and host commands are never performed: guest-level failure.
            op::SYS_TMPNAM | op::SYS_REMOVE | op::SYS_RENAME | op::SYS_SYSTEM => {
                Ok(self.fail(Errno::Acces))
            }
            op::SYS_EXIT => return Ok(Outcome::Exit(Exit::from_call(param, None))),
            op::SYS_EXIT_EXTENDED => return exit_extended(p, mem),
            other => Err(SemihostError::Unsupported(other)),
        };
        r0.map(Outcome::Return)
    }

    fn fail(&mut self, e: Errno) -> u32 {
        self.errno = e.code();
        FAIL
    }

    fn get(&self, h: u32) -> Option<Handle> {
        self.handles
            .get((h as usize).wrapping_sub(1))
            .copied()
            .flatten()
    }

    fn set(&mut self, h: u32, handle: Option<Handle>) {
        self.handles[h as usize - 1] = handle;
    }

    fn free_handle(&self) -> Option<u32> {
        (1u32..)
            .zip(&self.handles)
            .find(|(_, slot)| slot.is_none())
            .map(|(h, _)| h)
    }

    /// [SEMIHOST] `SYS_OPEN (0x01)`: `{path, mode, length}`. `:tt` opens the console (read → stdin,
    /// write → stdout, append → stderr); `:semihosting-features` the feature bytes (modes `r`/`rb` only,
    /// "Requirements for semihosting implementations"); other paths go to the files port, if any.
    fn open<M: GuestMemory + ?Sized>(
        &mut self,
        p: Addr,
        mem: &mut M,
        host: &mut Host<'_>,
    ) -> OpResult {
        let [ptr, mode, len] = read_fields(mem, p)?;
        let Some(mode) = OpenMode::from_number(mode).filter(|_| len <= MAX_PATH) else {
            return Ok(self.fail(Errno::Inval));
        };
        let mut path = vec![0u8; len as usize];
        mem.read(Addr::new(ptr), &mut path)?;
        let Some(h) = self.free_handle() else {
            return Ok(self.fail(Errno::MFile));
        };
        let handle = match (path.as_slice(), mode.access) {
            (b":tt", Access::Read) => Handle::Stdin,
            (b":tt", Access::Write) => Handle::Out(Stream::Stdout),
            (b":tt", Access::Append) => Handle::Out(Stream::Stderr),
            (b":semihosting-features", Access::Read) if !mode.update => Handle::Features { pos: 0 },
            (b":semihosting-features", _) => return Ok(self.fail(Errno::Inval)),
            _ => match host
                .files
                .as_deref_mut()
                .ok_or(Errno::NoEnt)
                .and_then(|f| f.open(&path, mode))
            {
                Ok(id) => Handle::File(id),
                Err(e) => return Ok(self.fail(e)),
            },
        };
        self.set(h, Some(handle));
        Ok(h)
    }

    /// [SEMIHOST] `SYS_CLOSE (0x02)`: `{handle}`. The handle is released even if the files port fails.
    fn close<M: GuestMemory + ?Sized>(
        &mut self,
        p: Addr,
        mem: &mut M,
        host: &mut Host<'_>,
    ) -> OpResult {
        let [h] = read_fields(mem, p)?;
        let Some(handle) = self.get(h) else {
            return Ok(self.fail(Errno::BadF));
        };
        self.set(h, None);
        if let Handle::File(id) = handle
            && let Err(e) = files(host).and_then(|f| f.close(id))
        {
            return Ok(self.fail(e));
        }
        Ok(0)
    }

    /// [SEMIHOST] `SYS_WRITE (0x05)`: `{handle, buffer, length}`; returns the number of bytes not written.
    /// The buffer goes to the port in one operation ("Perform the file operation as a single action").
    /// An invalid or read-only handle returns -1 (as newlib and QEMU expect).
    fn write<M: GuestMemory + ?Sized>(
        &mut self,
        p: Addr,
        mem: &mut M,
        host: &mut Host<'_>,
    ) -> OpResult {
        let [h, ptr, len] = read_fields(mem, p)?;
        let sink = match self.get(h) {
            Some(Handle::Out(stream)) => Sink::Console(stream),
            Some(Handle::File(id)) => Sink::File(id),
            _ => return Ok(self.fail(Errno::BadF)),
        };
        let data = read_bytes(mem, Addr::new(ptr), len)?;
        let written = match sink {
            Sink::Console(stream) => host.console.write(stream, &data).map(|()| data.len())?,
            Sink::File(id) => match files(host).and_then(|f| f.write(id, &data)) {
                Ok(n) => n,
                Err(e) => {
                    self.errno = e.code();
                    0
                }
            },
        };
        Ok(len.saturating_sub(chunk_len(written)))
    }

    /// [SEMIHOST] `SYS_READ (0x06)`: `{handle, buffer, length}`; returns the number of bytes not read
    /// (`length` at end of file). One port read of up to `MAX_READ` bytes ("as a single action"); fewer
    /// bytes is a partial read, as is usual for interactive input. An invalid or write-only handle, or a
    /// files-port error, returns -1.
    fn read<M: GuestMemory + ?Sized>(
        &mut self,
        p: Addr,
        mem: &mut M,
        host: &mut Host<'_>,
    ) -> OpResult {
        let [h, ptr, len] = read_fields(mem, p)?;
        let mut buf = vec![0u8; len.min(MAX_READ) as usize];
        let got = match self.get(h) {
            Some(Handle::Stdin) => host.console.read(&mut buf)?,
            Some(Handle::Features { pos }) => {
                let n = read_features(pos, &mut buf);
                self.set(
                    h,
                    Some(Handle::Features {
                        pos: pos + chunk_len(n),
                    }),
                );
                n
            }
            Some(Handle::File(id)) => match files(host).and_then(|f| f.read(id, &mut buf)) {
                Ok(n) => n,
                Err(e) => return Ok(self.fail(e)),
            },
            _ => return Ok(self.fail(Errno::BadF)),
        };
        let got = got.min(buf.len());
        mem.write(Addr::new(ptr), &buf[..got])?;
        Ok(len - chunk_len(got))
    }

    /// [SEMIHOST] `SYS_ISTTY (0x09)`: `{handle}`; 1 for the console, 0 for files, -1 for a bad handle.
    fn is_tty<M: GuestMemory + ?Sized>(&mut self, p: Addr, mem: &mut M) -> OpResult {
        let [h] = read_fields(mem, p)?;
        Ok(match self.get(h) {
            Some(Handle::Stdin | Handle::Out(_)) => 1,
            Some(Handle::Features { .. } | Handle::File(_)) => 0,
            None => self.fail(Errno::BadF),
        })
    }

    /// [SEMIHOST] `SYS_SEEK (0x0A)`: `{handle, position}`; 0 or -1. The console is not seekable.
    fn seek<M: GuestMemory + ?Sized>(
        &mut self,
        p: Addr,
        mem: &mut M,
        host: &mut Host<'_>,
    ) -> OpResult {
        let [h, pos] = read_fields(mem, p)?;
        Ok(match self.get(h) {
            Some(Handle::Features { .. }) => {
                self.set(h, Some(Handle::Features { pos }));
                0
            }
            Some(Handle::File(id)) => match files(host).and_then(|f| f.seek(id, pos)) {
                Ok(()) => 0,
                Err(e) => self.fail(e),
            },
            Some(Handle::Stdin | Handle::Out(_)) => self.fail(Errno::SPipe),
            None => self.fail(Errno::BadF),
        })
    }

    /// [SEMIHOST] `SYS_FLEN (0x0C)`: `{handle}`; the length or -1. The console has no length.
    fn flen<M: GuestMemory + ?Sized>(
        &mut self,
        p: Addr,
        mem: &mut M,
        host: &mut Host<'_>,
    ) -> OpResult {
        let [h] = read_fields(mem, p)?;
        Ok(match self.get(h) {
            Some(Handle::Features { .. }) => chunk_len(FEATURES.len()),
            Some(Handle::File(id)) => match files(host).and_then(|f| f.len(id)) {
                Ok(len) => len,
                Err(e) => self.fail(e),
            },
            Some(Handle::Stdin | Handle::Out(_)) => self.fail(Errno::SPipe),
            None => self.fail(Errno::BadF),
        })
    }

    /// [SEMIHOST] `SYS_TIME (0x11)`: seconds since 1970 as an unsigned 32-bit value: the configured epoch
    /// plus simulated seconds (wrapping like a 32-bit unsigned `time_t`).
    fn time(&self, now: Instant) -> u32 {
        let secs = u32::try_from(now.as_ps() / PS_PER_SECOND).unwrap_or(u32::MAX);
        self.config.epoch_seconds.wrapping_add(secs)
    }

    /// [SEMIHOST] `SYS_GET_CMDLINE (0x15)`: `{buffer, size}`; writes the NUL-terminated command line and
    /// its length into field 2, or returns -1 if it does not fit.
    fn cmdline<M: GuestMemory + ?Sized>(&mut self, p: Addr, mem: &mut M) -> OpResult {
        let [buf, size] = read_fields(mem, p)?;
        let len = self.config.cmdline.len();
        if len >= size as usize {
            return Ok(self.fail(Errno::Inval));
        }
        mem.write(Addr::new(buf), &self.config.cmdline)?;
        mem.write(Addr::new(buf).wrapping_add(chunk_len(len)), &[0])?;
        write_fields(mem, p.wrapping_add(4), &[chunk_len(len)])?;
        Ok(0)
    }

    /// [SEMIHOST] `SYS_HEAPINFO (0x16)`: r1 points to a pointer to the four-field block, which is filled
    /// from the configuration.
    fn heap_info<M: GuestMemory + ?Sized>(&self, p: Addr, mem: &mut M) -> OpResult {
        let [block] = read_fields(mem, p)?;
        let h = self.config.heap;
        let fields = [h.heap_base, h.heap_limit, h.stack_base, h.stack_limit].map(Addr::get);
        write_fields(mem, Addr::new(block), &fields)?;
        Ok(0)
    }

    /// [SEMIHOST] `SYS_ELAPSED (0x30)`, 32-bit entry: writes the 64-bit tick count since start as
    /// `{low, high}` and returns 0. Ticks are simulated time at the configured `tick_hz`.
    fn elapsed<M: GuestMemory + ?Sized>(&self, p: Addr, mem: &mut M, now: Instant) -> OpResult {
        let ticks = u128::from(now.as_ps()) * u128::from(self.config.tick_hz.get())
            / u128::from(PS_PER_SECOND);
        // At most 2^64 ps × 2^32 Hz / 10^12 < 2^57 ticks: always fits.
        let ticks = u64::try_from(ticks).unwrap_or(u64::MAX);
        let [lo, hi] = [ticks, ticks >> 32].map(|w| u32::try_from(w & 0xFFFF_FFFF).unwrap_or(0));
        write_fields(mem, p, &[lo, hi])?;
        Ok(0)
    }
}

fn files<'h>(host: &'h mut Host<'_>) -> Result<&'h mut dyn Files, Errno> {
    match host.files.as_deref_mut() {
        Some(f) => Ok(f),
        None => Err(Errno::BadF),
    }
}

/// Where `SYS_WRITE` bytes go.
#[derive(Clone, Copy)]
enum Sink {
    Console(Stream),
    File(FileId),
}

/// A length known to fit 32 bits (bounded by a guest `u32` length or `CHUNK`) as `u32`.
fn chunk_len(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn read_features(pos: u32, buf: &mut [u8]) -> usize {
    let src = FEATURES.get(pos as usize..).unwrap_or(&[]);
    let n = src.len().min(buf.len());
    buf[..n].copy_from_slice(&src[..n]);
    n
}

/// [SEMIHOST] `SYS_WRITEC (0x03)`: r1 points to the character, written to the debug channel (stdout).
fn write_c<M: GuestMemory + ?Sized>(p: Addr, mem: &mut M, console: &mut dyn Console) -> OpResult {
    let mut b = [0u8];
    mem.read(p, &mut b)?;
    console.write(Stream::Stdout, &b)?;
    Ok(0)
}

/// [SEMIHOST] `SYS_WRITE0 (0x04)`: r1 points to a NUL-terminated string, written to the debug channel.
fn write_0<M: GuestMemory + ?Sized>(
    start: Addr,
    mem: &mut M,
    console: &mut dyn Console,
) -> OpResult {
    let mut buf = [0u8; CHUNK as usize];
    let mut n = 0;
    let mut addr = start;
    loop {
        let mut b = [0u8];
        mem.read(addr, &mut b)?;
        if b[0] == 0 {
            break;
        }
        buf[n] = b[0];
        n += 1;
        if n == buf.len() {
            console.write(Stream::Stdout, &buf)?;
            n = 0;
        }
        addr = addr
            .checked_add(1)
            .ok_or(SemihostError::UnterminatedString(start))?;
    }
    console.write(Stream::Stdout, &buf[..n])?;
    Ok(0)
}

/// [SEMIHOST] `SYS_READC (0x07)`: one byte of console input; -1 at end of input.
fn read_c(console: &mut dyn Console) -> OpResult {
    let mut b = [0u8];
    Ok(match console.read(&mut b)? {
        0 => FAIL,
        _ => u32::from(b[0]),
    })
}

/// [SEMIHOST] `SYS_ISERROR (0x08)`: `{status}`; 1 if the status is negative (an error indication).
fn is_error<M: GuestMemory + ?Sized>(p: Addr, mem: &mut M) -> OpResult {
    let [status] = read_fields(mem, p)?;
    Ok(u32::from(status & 0x8000_0000 != 0))
}

/// [SEMIHOST] `SYS_CLOCK (0x10)`: centiseconds of simulated time since start.
fn clock(now: Instant) -> u32 {
    // u64::MAX ps is about 1.8e9 cs: always fits.
    u32::try_from(now.as_ps() / PS_PER_CENTISECOND).unwrap_or(u32::MAX)
}

/// [SEMIHOST] `SYS_EXIT_EXTENDED (0x20)`: `{reason, subcode}`.
fn exit_extended<M: GuestMemory + ?Sized>(p: Addr, mem: &mut M) -> Result<Outcome, SemihostError> {
    let [reason, subcode] = read_fields(mem, p)?;
    Ok(Outcome::Exit(Exit::from_call(reason, Some(subcode))))
}

#[cfg(test)]
mod tests;
