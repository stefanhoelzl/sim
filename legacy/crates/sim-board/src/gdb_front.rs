//! The GDB socket front end of the board binaries (`--gdb=PORT`, A-machine-1b S3): a thread listens on
//! `127.0.0.1:PORT` and serves one GDB connection at a time; the run loop ([`GdbSocket::drive`]) forwards the bytes
//! it reads into the machine as host requests of the [`sim_gdb::Gdb`] probe and writes the probe's replies back to
//! the socket after every run. A message ends the run that is going: the socket thread (for an event) and the probe's sink (for a reply) ask the
//! machine's [`StopHandle`] (the one mechanism for stopping a run from another thread, crates/sim-machine/README.md
//! "Stopping a run") after they have told the driver, so the driver delivers it or writes it at the next stop
//! granule.
//! While the core is halted (the debugger holds it) the loop blocks until the next input instead of spinning on
//! `Exit::Halted`.
//!
//! The probe sees the connection's life as bytes: a new connection is announced with `0x03` (it halts a core that
//! runs: `--gdb-no-wait`, or after a detach), a closed one as the detach packet `D` (breakpoints removed, the core
//! runs). Everything the machine does depends on the bytes and their order only, never on how a run is split into
//! stop granules, except the instant a Ctrl-C reaches a running core, which is wall-clock input by nature.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SendError, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use sim_machine::{Exit, Machine, ProbeId, StopHandle};
use sim_types::SimDuration;

use crate::cli::{INTERRUPTED, Interrupt, ended};

/// How often the socket thread looks at the stop flag and the driver at the interrupt flag (no input waits for
/// this: reads, accepts and the driver's wait return at once when there is something).
const POLL: Duration = Duration::from_millis(20);
/// A reply that the debugger does not take within this time ends its connection.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// The interrupt byte: Ctrl-C of the debugger, and the probe's sign of a new connection.
const INTERRUPT: u8 = 0x03;
/// The packet `D` (detach), framed: the probe's end of a connection.
const DETACH: &[u8] = b"$D#44";

/// What the socket thread tells the driver, in the order it happened.
#[derive(Debug)]
enum Event {
    /// A debugger connected; the stream is for the replies.
    Connected(TcpStream),
    /// Bytes from the debugger.
    Bytes(Vec<u8>),
    /// The debugger's connection ended (closed, reset or shut down).
    Closed,
}

/// A channel to the driver whose messages end the run that is going: sends, then stops the run (once the driver has
/// given the machine's [`StopHandle`]), so that the driver comes back to handle the message (an event of the socket
/// thread to deliver, a reply of the probe to write).
#[derive(Debug)]
struct Wake<T> {
    tx: Sender<T>,
    run: Arc<OnceLock<StopHandle>>,
}

impl<T> Wake<T> {
    fn send(&self, message: T) -> Result<(), SendError<T>> {
        self.tx.send(message)?;
        if let Some(run) = self.run.get() {
            run.stop();
        }
        Ok(())
    }
}

/// The sink of the [`sim_gdb::Gdb`] probe: the replies go to the driver, which writes them to the connection.
#[derive(Debug)]
pub struct Replies(Wake<Vec<u8>>);

impl Write for Replies {
    #[expect(
        clippy::map_err_ignore,
        reason = "the send error only returns the unsent bytes; BrokenPipe says the receiver has ended"
    )]
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.send(buf.to_vec()).map_err(|_| {
            io::Error::new(io::ErrorKind::BrokenPipe, "the GDB front end has ended")
        })?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The listening socket, its thread and the connection of the debugger that is attached. Dropping it stops
/// the thread, closes the connection and joins the thread.
#[derive(Debug)]
pub struct GdbSocket {
    port: u16,
    events: Receiver<Event>,
    replies: Receiver<Vec<u8>>,
    /// The connection the replies go to; none between connections.
    stream: Option<TcpStream>,
    /// The stop handle of the driven machine, shared with the socket thread; set by the first [`GdbSocket::drive`].
    run: Arc<OnceLock<StopHandle>>,
    /// A connection ended and the probe has not yet answered its detach: the events after it wait, so that the
    /// replies of the detach are dropped with the connection and do not reach the next debugger.
    held: bool,
    stop: Arc<AtomicBool>,
    /// The socket thread, until it is joined.
    thread: Option<JoinHandle<io::Result<()>>>,
}

impl GdbSocket {
    /// Listens on `127.0.0.1:port` (0: any free port, see [`GdbSocket::port`]); the sink for the probe.
    ///
    /// # Errors
    /// The address is taken, or the thread cannot start.
    pub fn listen(port: u16) -> io::Result<(Self, Replies)> {
        let (events_tx, events) = mpsc::channel();
        let (replies_tx, replies) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let run = Arc::new(OnceLock::new());
        let notify = Wake {
            tx: events_tx,
            run: Arc::clone(&run),
        };
        let (port, thread) = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .and_then(|listener| nonblocking_port(&listener).map(|port| (port, listener)))
            .and_then(|(port, listener)| {
                std::thread::Builder::new()
                    .name("gdb-socket".to_owned())
                    .spawn(move || accept(&listener, &notify, &flag))
                    .map(|thread| (port, thread))
            })?;
        let socket = Self {
            port,
            events,
            replies,
            stream: None,
            run: Arc::clone(&run),
            held: false,
            stop,
            thread: Some(thread),
        };
        Ok((
            socket,
            Replies(Wake {
                tx: replies_tx,
                run,
            }),
        ))
    }

    /// The port that is listened on.
    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }

    /// Runs `m` until the run ends like [`crate::cli`]'s (the exit status, or the message), serving the debugger of
    /// probe `id` between the runs: every event of the socket thread and every reply of the probe end the run that is going, through the
    /// machine's [`StopHandle`], at its next stop granule. Blocks while the core is halted and nothing resumes it,
    /// until input comes. `interrupt` ends the run (status 130) at the next stop granule or poll.
    ///
    /// # Errors
    /// The run's host-side failure, or the end of the socket thread (with its failure, if any).
    pub fn drive(
        &mut self,
        m: &mut Machine,
        id: ProbeId,
        interrupt: &Interrupt,
    ) -> Result<i32, String> {
        self.run.get_or_init(|| m.stop_handle());
        loop {
            let step = self
                .deliver(m, id)
                .and_then(|()| self.run_once(m, id, interrupt));
            if let Some(code) = step? {
                return Ok(code);
            }
        }
    }

    /// One run until it ends or is stopped, its replies to the debugger; if the core is halted, waits for the
    /// debugger. The exit code, if the run ends.
    fn run_once(
        &mut self,
        m: &mut Machine,
        id: ProbeId,
        interrupt: &Interrupt,
    ) -> Result<Option<i32>, String> {
        let exit = m.run_for(SimDuration::from_ps(u64::MAX));
        self.flush();
        match exit {
            Ok(Exit::Halted) => self
                .wait(m, id, interrupt)
                .map(|stopped| stopped.then_some(INTERRUPTED)),
            Ok(Exit::Stopped) => Ok(interrupt.is_raised().then_some(INTERRUPTED)),
            exit => ended(m, exit).transpose(),
        }
    }

    /// Every event that is there, as host requests.
    fn deliver(&mut self, m: &mut Machine, id: ProbeId) -> Result<(), String> {
        while !self.held {
            match self.events.try_recv() {
                Ok(event) => self.handle(m, id, event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(self.gone()),
            }
        }
        Ok(())
    }

    /// Blocks until an event is handled (false) or `interrupt` is raised (true). The poll is for the raise only:
    /// no input waits for it.
    fn wait(
        &mut self,
        m: &mut Machine,
        id: ProbeId,
        interrupt: &Interrupt,
    ) -> Result<bool, String> {
        while !interrupt.is_raised() {
            // A timeout is no branch of its own: the loop looks at `interrupt` again.
            let polled = self.events.recv_timeout(POLL);
            if matches!(polled, Err(RecvTimeoutError::Disconnected)) {
                return Err(self.gone());
            }
            if let Ok(event) = polled {
                self.handle(m, id, event);
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn handle(&mut self, m: &mut Machine, id: ProbeId, event: Event) {
        match event {
            Event::Bytes(bytes) => m.host_request(id, &bytes),
            Event::Connected(stream) => {
                self.stream = Some(stream);
                m.host_request(id, &[INTERRUPT]);
            }
            Event::Closed => {
                self.stream = None;
                self.held = true;
                m.host_request(id, DETACH);
            }
        }
    }

    /// Writes the replies of the last run to the connection (none: dropped, its debugger is gone). A reply
    /// that cannot be written ends the connection: its reader sees the end and tells the probe.
    fn flush(&mut self) {
        while let Ok(bytes) = self.replies.try_recv() {
            let failed = self
                .stream
                .as_mut()
                .is_some_and(|s| s.write_all(&bytes).is_err());
            if failed {
                self.close();
            }
        }
        self.held = false;
    }

    /// Shuts the connection down (its reader ends), if there is one. A shutdown that fails leaves a connection
    /// that is gone anyway.
    fn close(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// The thread ended while the run needed it: why.
    fn gone(&mut self) -> String {
        self.end()
            .err()
            .unwrap_or_else(|| "GDB socket thread ended".to_owned())
    }

    /// Stops the thread, closes the connection and joins the thread (once): the thread's failure, if any.
    fn end(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::SeqCst);
        self.close();
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(done)) => done.map_err(|e| format!("GDB socket: {e}")),
            Some(Err(_)) => Err("GDB socket thread panicked".to_owned()),
            None => Ok(()),
        }
    }
}

impl Drop for GdbSocket {
    /// A run leaves no thread behind; its failure was reported by [`GdbSocket::drive`] if the run needed the
    /// thread, and nobody is left to tell it otherwise.
    fn drop(&mut self) {
        let _ = self.end();
    }
}

/// Makes `listener` non-blocking (the thread polls it for `stop`): the port it listens on.
fn nonblocking_port(listener: &TcpListener) -> io::Result<u16> {
    listener
        .set_nonblocking(true)
        .and_then(|()| listener.local_addr())
        .map(|addr| addr.port())
}

/// The socket thread: accepts a connection, serves it until it ends, accepts the next, until `stop` or until the
/// driver is gone (`Ok`), or a socket fails (the error).
fn accept(listener: &TcpListener, events: &Wake<Event>, stop: &AtomicBool) -> io::Result<()> {
    while !stop.load(Ordering::SeqCst) {
        if !accept_one(listener, events, stop)? {
            break;
        }
    }
    Ok(())
}

/// One look at the listener: serves the connection that is there, or waits a poll for one. False if the driver
/// is gone.
fn accept_one(listener: &TcpListener, events: &Wake<Event>, stop: &AtomicBool) -> io::Result<bool> {
    match listener
        .accept()
        .and_then(|(stream, _)| serve(&stream, events, stop))
    {
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
            std::thread::sleep(POLL);
            Ok(true)
        }
        served => served,
    }
}

/// One connection: tells the driver, forwards what it reads until it ends. False if the driver is gone.
fn serve(stream: &TcpStream, events: &Wake<Event>, stop: &AtomicBool) -> io::Result<bool> {
    let writer = stream
        .set_nonblocking(false)
        .and(stream.set_nodelay(true))
        .and(stream.set_read_timeout(Some(POLL)))
        .and(stream.set_write_timeout(Some(WRITE_TIMEOUT)))
        .and_then(|()| stream.try_clone())?;
    if events.send(Event::Connected(writer)).is_err() {
        return Ok(false);
    }
    Ok(forward(stream, events, stop))
}

/// Forwards what `reader` reads to the driver until the connection ends (closed, reset or shut down) or `stop` is
/// set, then tells it so. False if the driver is gone.
fn forward(mut reader: impl Read, events: &Wake<Event>, stop: &AtomicBool) -> bool {
    let mut buf = [0; 4096];
    while !stop.load(Ordering::SeqCst) {
        let sent = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => events.send(Event::Bytes(buf[..n].to_vec())),
            Err(e) if is_retry(e.kind()) => continue,
            // A reset, an abort, a closed pipe: the connection is over.
            Err(_) => break,
        };
        if sent.is_err() {
            return false;
        }
    }
    events.send(Event::Closed).is_ok()
}

/// A read that timed out or was interrupted: try again.
fn is_retry(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

#[cfg(test)]
#[path = "gdb_front/tests.rs"]
mod tests;
