//! The watchdog's message, built without allocating or locking, as a signal handler must: the thread at a limit, which
//! the watchdog holds for the handler, the name the message gives it, and the message's text.

use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use super::{LIMITS, Over};

/// The longest message in bytes: a longer one is cut.
pub(crate) const CAPACITY: usize = 512;
/// The most bytes of a `comm` that [`hold`] keeps, the rest cut: a `comm` from `/proc` has at most 15.
const COMM: usize = 16;

/// The limit the held thread reached, the wall time's where true.
static WALL: AtomicBool = AtomicBool::new(false);
/// The held thread's time at that limit, in milliseconds.
static MILLIS: AtomicU64 = AtomicU64::new(0);
/// The held thread's `comm` and its length.
static HELD_COMM: [AtomicU8; COMM] = [const { AtomicU8::new(0) }; COMM];
static HELD_COMM_LEN: AtomicUsize = AtomicUsize::new(0);

/// The thread at a limit, as the watchdog holds it for the handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) over: Over,
    pub(crate) millis: u64,
    comm: [u8; COMM],
    comm_len: usize,
}

impl Held {
    /// The held thread's `comm`.
    pub(crate) fn comm(&self) -> &[u8] {
        self.comm.get(..self.comm_len).unwrap_or_default()
    }
}

/// Holds the thread at a limit for the handler: the limit `over`, its `time` there, and its `comm`, cut to 16 bytes.
pub(crate) fn hold(over: Over, time: Duration, comm: &[u8]) {
    let comm = comm.get(..COMM).unwrap_or(comm);
    for (slot, byte) in HELD_COMM.iter().zip(comm) {
        slot.store(*byte, Ordering::SeqCst);
    }
    HELD_COMM_LEN.store(comm.len(), Ordering::SeqCst);
    MILLIS.store(
        u64::try_from(time.as_millis()).unwrap_or(u64::MAX),
        Ordering::SeqCst,
    );
    WALL.store(over == Over::Wall, Ordering::SeqCst);
}

/// The thread [`hold`] held last.
pub(crate) fn held() -> Held {
    let mut comm = [0; COMM];
    for (byte, slot) in comm.iter_mut().zip(&HELD_COMM) {
        *byte = slot.load(Ordering::SeqCst);
    }
    let over = if WALL.load(Ordering::SeqCst) {
        Over::Wall
    } else {
        Over::Cpu
    };
    Held {
        over,
        millis: MILLIS.load(Ordering::SeqCst),
        comm,
        comm_len: HELD_COMM_LEN.load(Ordering::SeqCst),
    }
}

/// The name a message gives a thread: its Rust name, the test's in full, else its `comm`, such as a test's worker's,
/// which is its test's cut to 15 bytes.
pub(crate) fn name<'a>(rust: Option<&'a str>, comm: &'a [u8]) -> &'a [u8] {
    rust.map_or(comm, str::as_bytes)
}

/// A message in a buffer of its own: the bytes past [`CAPACITY`] are cut.
pub(crate) struct Message {
    bytes: [u8; CAPACITY],
    len: usize,
}

impl Message {
    /// The message's bytes.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or_default()
    }

    /// Appends `bytes`, as many as fit.
    fn push(&mut self, bytes: &[u8]) {
        let free = self.bytes.get_mut(self.len..).unwrap_or_default();
        let taken = free.len().min(bytes.len());
        free.iter_mut()
            .zip(bytes)
            .for_each(|(to, from)| *to = *from);
        self.len += taken;
    }
}

impl fmt::Write for Message {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push(text.as_bytes());
        Ok(())
    }
}

/// The message of the thread `name` at the limit `over` after `millis` ms: a test's, written by its handler where
/// `answered`, else the thread's, which the watchdog writes where the thread didn't answer its signal.
pub(crate) fn message(name: &[u8], over: Over, millis: u64, answered: bool) -> Message {
    let mut message = Message {
        bytes: [0; CAPACITY],
        len: 0,
    };
    message.push(if answered {
        b"sim-test-support watchdog: the test `"
    } else {
        b"sim-test-support watchdog: the thread `"
    });
    message.push(name);
    // A `Message` takes every write.
    let _ = match over {
        Over::Cpu => write!(
            message,
            "` passed its {} ms of CPU: {millis} ms",
            LIMITS.cpu.as_millis()
        ),
        Over::Wall => write!(
            message,
            "` passed its {} s of wall time: {millis} ms",
            LIMITS.wall.as_secs()
        ),
    };
    message.push(if answered {
        b"\n"
    } else {
        b"; it didn't answer the watchdog's signal\n"
    });
    message
}
