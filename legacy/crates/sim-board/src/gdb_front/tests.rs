//! The socket front end with the `Gdb` probe on the real board: a counting loop (`movs r0, #0` / `adds r0, #1` /
//! `b`) as the reset handler at [`LOOP`] in flash, a driver thread, and a client that speaks to it over TCP.

use std::fs::File;
use std::os::fd::OwnedFd;

use sim_gdb::Gdb;
use sim_machine::EngineConfig;
use sim_semihost::MemConsole;

use super::*;
use crate::Board;
use crate::tiny::Tiny;

const FLASH: u32 = 0x0800_0000;
const LOOP: u32 = FLASH + 0x10;
const CODE: [u16; 3] = [0x2000, 0x3001, 0xE7FD];
/// How long a test waits for the other side before it fails.
const PATIENCE: Duration = Duration::from_secs(10);

struct Rig {
    board: Board<MemConsole>,
    id: ProbeId,
    socket: GdbSocket,
}

/// The board with the loop as the reset handler, the probe on a socket of a free port.
fn rig(wait: bool) -> Rig {
    let (socket, replies) = GdbSocket::listen(0).unwrap();
    let probe = Gdb::new(replies);
    let probe = if wait { probe } else { probe.no_wait() };
    let (mut board, id) = Board::with_probe(
        Tiny::default(),
        MemConsole::new(),
        EngineConfig::default(),
        probe,
    );
    let vectors: Vec<u8> = [0x2001_0000, LOOP | 1, LOOP | 1, LOOP | 1]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    let code: Vec<u8> = CODE.iter().flat_map(|h| h.to_le_bytes()).collect();
    assert!(board.machine().write_memory(FLASH, &vectors));
    assert!(board.machine().write_memory(LOOP, &code));
    Rig { board, id, socket }
}

/// Raises the interrupt when dropped, so that a failed test does not leave the driver running.
struct Stop(Interrupt);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.raise();
    }
}

/// The socket thread's end over `events`, with no machine to stop.
fn notify(events: Sender<Event>) -> Wake<Event> {
    Wake {
        tx: events,
        run: Arc::default(),
    }
}

/// Runs a driver thread on a [`rig`] and `client` with its port; then stops the driver (if it is still running)
/// and gives the driver's end.
fn session(wait: bool, client: impl FnOnce(u16)) -> Result<i32, String> {
    let (port_tx, port_rx) = mpsc::channel();
    std::thread::scope(|s| {
        let driver = s.spawn(|| {
            let mut r = rig(wait);
            let interrupt = Interrupt::of(r.board.machine());
            port_tx.send((r.socket.port(), interrupt.clone())).unwrap();
            r.socket.drive(r.board.machine(), r.id, &interrupt)
        });
        let (port, interrupt) = port_rx.recv_timeout(PATIENCE).unwrap();
        let stop = Stop(interrupt);
        client(port);
        drop(stop);
        driver.join().unwrap()
    })
}

/// `$payload#cs`.
fn frame(payload: &str) -> Vec<u8> {
    let sum = payload.bytes().fold(0_u8, u8::wrapping_add);
    format!("${payload}#{sum:02x}").into_bytes()
}

/// A debugger: the connection, and what it has read and not taken yet.
struct Client {
    stream: TcpStream,
    read: Vec<u8>,
}

impl Client {
    fn connect(port: u16) -> Self {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        Self {
            stream,
            read: Vec::new(),
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    /// Reads until `n` bytes are there past `skip`, and takes them all.
    fn take(&mut self, skip: &str, n: usize) -> String {
        loop {
            let text = String::from_utf8_lossy(&self.read).into_owned();
            if let Some(i) = text.find(skip).filter(|i| text.len() >= i + skip.len() + n) {
                self.read.drain(..i + skip.len() + n);
                return text[..i + skip.len() + n].to_owned();
            }
            let mut buf = [0; 256];
            let got = self.stream.read(&mut buf).unwrap();
            assert_ne!(got, 0, "the server closed the connection: {text:?}");
            self.read.extend_from_slice(&buf[..got]);
        }
    }

    /// The next packet with its acknowledgment and checksum, e.g. `+$OK#9a`.
    fn packet(&mut self) -> String {
        self.take("#", 2)
    }

    /// The payload of the reply to `payload`.
    fn ask(&mut self, payload: &str) -> String {
        self.send(&frame(payload));
        let reply = self.packet();
        let body = reply
            .strip_prefix("+$")
            .unwrap_or_else(|| panic!("{reply}"));
        body[..body.len() - 3].to_owned()
    }

    /// The PC, as the hex of the word in the target's byte order.
    fn pc(&mut self) -> String {
        self.ask("pf")
    }
}

fn le_hex(word: u32) -> String {
    format!("{:08x}", word.swap_bytes())
}

#[test]
fn a_debugger_holds_the_core_at_the_reset_handler_and_runs_it_to_a_breakpoint() {
    let end = session(true, |port| {
        let mut c = Client::connect(port);
        // An idle connection stays: the reader's poll for the stop flag times out and goes on.
        std::thread::sleep(POLL * 3);
        assert_eq!(c.ask("?"), "S05");
        assert_eq!(c.pc(), le_hex(LOOP));
        assert_eq!(c.ask(&format!("Z1,{:x},2", LOOP + 2)), "OK");
        c.send(&frame("c"));
        assert_eq!(c.packet(), "+$S05#b8");
        assert_eq!(c.pc(), le_hex(LOOP + 2));
        c.send(&frame("k"));
        c.take("+", 0);
    });
    assert_eq!(end, Ok(0), "k ends the run");
}

#[test]
fn without_waiting_the_core_runs_until_the_debugger_connects_and_ctrl_c_stops_it() {
    let end = session(false, |port| {
        let mut c = Client::connect(port);
        assert_eq!(c.ask("?"), "S05", "halted by the connection");
        c.send(&frame("c"));
        c.take("+", 0);
        c.send(&[0x03]);
        assert_eq!(c.packet(), "$S02#b5");
        c.send(&frame("k"));
        c.take("+", 0);
    });
    assert_eq!(end, Ok(0));
}

#[test]
fn a_new_connection_gets_no_replies_meant_for_the_one_before() {
    let end = session(true, |port| {
        let mut a = Client::connect(port);
        assert_eq!(a.ask("?"), "S05");
        a.send(&frame("c"));
        a.take("+", 0);
        drop(a);
        let mut b = Client::connect(port);
        b.send(&frame("?"));
        assert_eq!(b.packet(), "+$S05#b8", "the first thing it reads");
        b.send(&frame("k"));
        b.take("+", 0);
    });
    assert_eq!(end, Ok(0));
}

#[test]
fn a_connection_that_is_reset_is_a_closed_one() {
    let end = session(true, |port| {
        let mut a = Client::connect(port);
        a.send(&frame("g"));
        a.stream.peek(&mut [0]).unwrap();
        drop(a);
        let mut b = Client::connect(port);
        assert_eq!(b.ask("?"), "S05");
        b.send(&frame("k"));
        b.take("+", 0);
    });
    assert_eq!(end, Ok(0));
}

#[test]
fn the_interrupt_flag_ends_a_wait_for_the_debugger_and_a_running_core() {
    for wait in [true, false] {
        assert_eq!(session(wait, |_| ()), Ok(INTERRUPTED), "wait: {wait}");
    }
}

/// A rig whose socket thread has ended.
fn rig_without_thread() -> Rig {
    let mut r = rig(true);
    r.socket.stop.store(true, Ordering::SeqCst);
    r.socket.thread.take().unwrap().join().unwrap().unwrap();
    r
}

#[test]
fn the_end_of_the_socket_thread_ends_the_run() {
    let ended = "GDB socket thread ended".to_owned();
    let mut r = rig_without_thread();
    assert_eq!(
        r.socket.deliver(r.board.machine(), r.id),
        Err(ended.clone())
    );
    let never = Interrupt::of(r.board.machine());
    assert_eq!(
        r.socket.wait(r.board.machine(), r.id, &never),
        Err(ended.clone())
    );
    assert_eq!(r.socket.drive(r.board.machine(), r.id, &never), Err(ended));
}

/// A socket whose thread is `thread`, ended or about to.
fn socket_of(thread: impl FnOnce() -> io::Result<()> + Send + 'static) -> GdbSocket {
    let (_, events) = mpsc::channel();
    let (_, replies) = mpsc::channel();
    GdbSocket {
        port: 0,
        events,
        replies,
        stream: None,
        run: Arc::default(),
        held: false,
        stop: Arc::default(),
        thread: Some(std::thread::Builder::new().spawn(thread).unwrap()),
    }
}

#[test]
fn the_failure_of_the_socket_thread_is_reported() {
    assert_eq!(socket_of(|| Ok(())).gone(), "GDB socket thread ended");
    assert_eq!(
        socket_of(|| Err(io::Error::other("boom"))).gone(),
        "GDB socket: boom"
    );
    assert_eq!(
        socket_of(|| panic!("test: the socket thread panics")).gone(),
        "GDB socket thread panicked"
    );
}

#[test]
fn a_port_that_is_taken_cannot_be_listened_on() {
    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    assert!(GdbSocket::listen(port).is_err());
}

/// A listener and a stream that are no sockets (`/dev/null`): every socket call on them fails.
fn not_sockets() -> (TcpListener, TcpStream) {
    let fd = || OwnedFd::from(File::open("/dev/null").unwrap());
    (TcpListener::from(fd()), TcpStream::from(fd()))
}

#[test]
fn socket_failures_end_the_thread_with_the_error() {
    let (listener, stream) = not_sockets();
    let (events, _keep) = mpsc::channel();
    let events = notify(events);
    let go = AtomicBool::new(false);
    assert!(nonblocking_port(&listener).is_err());
    assert!(accept(&listener, &events, &go).is_err(), "accept");
    assert!(serve(&stream, &events, &go).is_err(), "the stream's setup");
}

#[test]
fn a_driver_that_is_gone_ends_the_thread_at_the_next_event() {
    let (mut socket, _replies) = GdbSocket::listen(0).unwrap();
    socket.events = mpsc::channel().1;
    let _client = TcpStream::connect((Ipv4Addr::LOCALHOST, socket.port())).unwrap();
    let thread = socket.thread.take().unwrap();
    assert!(thread.join().unwrap().is_ok(), "no connection was told of");

    let (mut socket, _replies) = GdbSocket::listen(0).unwrap();
    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, socket.port())).unwrap();
    assert!(matches!(
        socket.events.recv_timeout(PATIENCE),
        Ok(Event::Connected(_))
    ));
    socket.events = mpsc::channel().1;
    client.write_all(b"+").unwrap();
    assert!(socket.thread.take().unwrap().join().unwrap().is_ok());
}

#[test]
fn replies_to_a_connection_that_failed_close_it() {
    let (mut socket, mut replies) = GdbSocket::listen(0).unwrap();
    let client = TcpStream::connect((Ipv4Addr::LOCALHOST, socket.port())).unwrap();
    let Ok(Event::Connected(server)) = socket.events.recv_timeout(PATIENCE) else {
        panic!("the connection is announced");
    };
    socket.stream = Some(server);
    drop(client);
    for _ in 0..1000 {
        replies.write_all(&vec![0; 65536]).unwrap();
        socket.flush();
        if socket.stream.is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the reply to a closed connection was written");
}

#[test]
fn the_events_after_a_closed_connection_wait_for_its_detach_to_be_answered() {
    let mut r = rig(true);
    let (events_tx, events) = mpsc::channel();
    r.socket.events = events;
    events_tx.send(Event::Closed).unwrap();
    events_tx.send(Event::Bytes(b"+".to_vec())).unwrap();
    r.socket.deliver(r.board.machine(), r.id).unwrap();
    assert!(r.socket.held);
    assert!(matches!(r.socket.events.try_recv(), Ok(Event::Bytes(_))));
    r.socket.flush();
    assert!(!r.socket.held);
}

#[test]
fn the_sink_fails_once_the_front_end_has_ended() {
    let (socket, mut replies) = GdbSocket::listen(0).unwrap();
    replies.flush().unwrap();
    assert_eq!(replies.write(b"x").unwrap(), 1);
    drop(socket);
    let e = replies.write(b"x").unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::BrokenPipe);
}

#[test]
fn a_listener_without_a_connection_is_looked_at_again_after_a_poll() {
    // Nothing pending: the accept cannot succeed, whatever the thread's timing (no race with a client that
    // connects before the thread first looks).
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    nonblocking_port(&listener).unwrap();
    let (events, _keep) = mpsc::channel();
    let events = notify(events);
    let go = AtomicBool::new(false);
    assert!(accept_one(&listener, &events, &go).unwrap());
}

/// A connection that reads what it is told to, in order, and then ends: no sockets, no timing.
struct Scripted(std::collections::VecDeque<io::Result<Vec<u8>>>);

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.pop_front() {
            Some(Ok(bytes)) => {
                buf[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
            Some(Err(e)) => Err(e),
            None => Ok(0),
        }
    }
}

/// What `forward` tells a driver that is there, for a connection that reads `script`.
fn forwarded(script: Vec<io::Result<Vec<u8>>>, stop: &AtomicBool) -> (bool, Vec<String>) {
    let (events, seen) = mpsc::channel();
    let events = notify(events);
    let done = forward(Scripted(script.into()), &events, stop);
    drop(events);
    let seen = seen
        .iter()
        .map(|e| match e {
            Event::Bytes(b) => String::from_utf8_lossy(&b).into_owned(),
            other => format!("{other:?}"),
        })
        .collect();
    (done, seen)
}

#[test]
fn a_read_that_times_out_or_is_interrupted_is_tried_again() {
    let go = AtomicBool::new(false);
    let script = vec![
        Err(io::ErrorKind::WouldBlock.into()),
        Err(io::ErrorKind::TimedOut.into()),
        Err(io::ErrorKind::Interrupted.into()),
        Ok(b"+".to_vec()),
    ];
    assert_eq!(
        forwarded(script, &go),
        (true, vec!["+".into(), "Closed".into()])
    );
}

#[test]
fn a_read_that_fails_otherwise_is_a_closed_connection() {
    let go = AtomicBool::new(false);
    let script = vec![
        Ok(b"+".to_vec()),
        Err(io::ErrorKind::ConnectionReset.into()),
    ];
    assert_eq!(
        forwarded(script, &go),
        (true, vec!["+".into(), "Closed".into()])
    );
}

#[test]
fn a_set_stop_flag_ends_the_forwarding_with_the_close() {
    let stop = AtomicBool::new(true);
    let script = vec![Ok(b"+".to_vec())];
    assert_eq!(forwarded(script, &stop), (true, vec!["Closed".into()]));
}

#[test]
fn forwarding_to_a_driver_that_is_gone_ends() {
    let go = AtomicBool::new(false);
    let (events, seen) = mpsc::channel();
    drop(seen);
    let events = notify(events);
    let script = Scripted(vec![Ok(b"+".to_vec())].into());
    assert!(!forward(script, &events, &go), "bytes");
    let script = Scripted(vec![].into());
    assert!(!forward(script, &events, &go), "close");
}

#[test]
fn a_message_stops_the_run_once_the_driver_has_given_the_machines_stop_handle() {
    let m = Machine::build(&Tiny::default()).unwrap();
    let (tx, _keep) = mpsc::channel();
    let wake = Wake {
        tx,
        run: Arc::default(),
    };
    wake.send(1).unwrap();
    assert!(!m.stop_handle().is_requested(), "no machine to stop yet");
    wake.run.get_or_init(|| m.stop_handle());
    wake.send(2).unwrap();
    assert!(m.stop_handle().is_requested());
}

#[test]
fn a_reply_of_the_probe_stops_the_run_so_that_the_driver_writes_it() {
    let m = Machine::build(&Tiny::default()).unwrap();
    let (socket, mut replies) = GdbSocket::listen(0).unwrap();
    socket.run.get_or_init(|| m.stop_handle());
    replies.write_all(b"+").unwrap();
    assert!(m.stop_handle().is_requested());
    assert_eq!(socket.replies.try_recv().unwrap(), b"+");
}
