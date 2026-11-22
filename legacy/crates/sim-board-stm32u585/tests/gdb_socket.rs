//! L4: a GDB over TCP against the real board (`GdbSocket`, A-machine-1b S3). A scripted client and the real
//! `arm-none-eabi-gdb` in batch mode debug a counting loop (`movs r0, #0` / `adds r0, #1` / `b`) at [`LOOP`] in
//! flash.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use sim_board_stm32u585::{Bench, Board, GdbSocket, Interrupt};
use sim_gdb::Gdb;
use sim_machine::EngineConfig;
use sim_semihost::MemConsole;

const FLASH: u32 = 0x0800_0000;
/// The reset handler: `movs r0, #0` at `LOOP`, `adds r0, #1` at `LOOP + 2`, `b LOOP + 2` at `LOOP + 4`.
const LOOP: u32 = FLASH + 0x10;
const CODE: [u16; 3] = [0x2000, 0x3001, 0xE7FD];
/// How long a test waits for the other side before it fails.
const PATIENCE: Duration = Duration::from_secs(20);

/// Raises the interrupt when dropped: a failed client must not leave the driver running.
struct Stop(Interrupt);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.raise();
    }
}

/// Runs the loop on a board with the `Gdb` probe behind a socket, while `client` talks to it
/// on the port; the driver's end.
fn debug(client: impl FnOnce(u16)) -> Result<i32, String> {
    let (port_tx, port_rx) = mpsc::channel();
    std::thread::scope(|s| {
        let driver = s.spawn(|| {
            let (mut socket, replies) = GdbSocket::listen(0).unwrap();
            let (mut board, id) = Board::with_probe(
                Bench::new(),
                MemConsole::new(),
                EngineConfig::default(),
                Gdb::new(replies),
            );
            let vectors: Vec<u8> = [0x2001_0000, LOOP | 1, LOOP | 1, LOOP | 1]
                .iter()
                .flat_map(|w: &u32| w.to_le_bytes())
                .collect();
            let code: Vec<u8> = CODE.iter().flat_map(|h| h.to_le_bytes()).collect();
            assert!(board.machine().write_memory(FLASH, &vectors));
            assert!(board.machine().write_memory(LOOP, &code));
            let interrupt = Interrupt::of(board.machine());
            port_tx.send((socket.port(), interrupt.clone())).unwrap();
            socket.drive(board.machine(), id, &interrupt)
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

/// A scripted debugger: its requests and the replies it read, as a transcript.
struct Client {
    stream: TcpStream,
    read: Vec<u8>,
    log: String,
}

impl Client {
    fn connect(port: u16, log: String) -> Self {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        Self {
            stream,
            read: Vec::new(),
            log,
        }
    }

    /// Sends `payload` and reads the acknowledgment and the reply packet (for `c` and `s`: the stop reply, which
    /// comes when the core halts): the payload of the reply.
    fn ask(&mut self, payload: &str) -> String {
        self.stream.write_all(&frame(payload)).unwrap();
        let mut text = String::new();
        while text.split_once('#').is_none_or(|(_, sum)| sum.len() < 2) {
            let mut buf = [0; 4096];
            let n = self.stream.read(&mut buf).unwrap();
            assert_ne!(n, 0, "{payload}: the server closed the connection");
            self.read.extend_from_slice(&buf[..n]);
            text = String::from_utf8_lossy(&self.read).into_owned();
        }
        self.read.clear();
        let body = text.strip_prefix("+$").unwrap_or_else(|| panic!("{text}"));
        let body = body[..body.len() - 3].to_owned();
        writeln!(self.log, "{payload} -> {body}").unwrap();
        body
    }
}

/// A debugging session of the loop; the transcript.
fn session(port: u16) -> String {
    let mut c = Client::connect(port, String::new());
    c.ask("qSupported:multiprocess+;swbreak+;hwbreak+");
    assert_eq!(c.ask("?"), "S05", "the core waits at the reset handler");
    c.ask("qXfer:features:read:target.xml:0,3ff");
    c.ask("g");
    c.ask(&format!("m{LOOP:x},6"));
    assert_eq!(c.ask(&format!("Z1,{:x},2", LOOP + 2)), "OK");
    for cmd in ["c", "p0", "c", "p0", "s", "p0f", "p0", "c", "g"] {
        c.ask(cmd);
    }
    assert_eq!(c.ask(&format!("z1,{:x},2", LOOP + 2)), "OK");
    assert_eq!(c.ask("D"), "OK");
    // The server serves one connection at a time: the first debugger leaves (the detach), a second connects. It
    // gets the stop reply to its first `?`; where the free-running core is
    // depends on when the connection arrives, so only the reply to `?` is part of the transcript.
    let log = c.log.clone();
    drop(c);
    let mut c = Client::connect(port, log);
    assert_eq!(c.ask("?"), "S05");
    assert_eq!(c.ask("qAttached"), "1");
    let transcript = c.log.clone();
    let registers = c.ask("g");
    assert!(!registers.starts_with('E'), "halted: {registers}");
    // `k` is acknowledged once the stub has it; the run ends with its exit status, not the test's interrupt.
    c.stream.write_all(&frame("k")).unwrap();
    c.stream.read_exact(&mut [0]).unwrap();
    transcript
}

#[test]
fn a_scripted_debugger_sees_the_session_of_the_loop() {
    let mut transcript = String::new();
    let end = debug(|port| transcript = session(port));
    assert_eq!(end, Ok(0), "k ends the run");
    for stop in ["p0 -> 00000000", "p0 -> 01000000", "p0f -> 14000008"] {
        assert!(transcript.contains(stop), "{stop} in\n{transcript}");
    }
}

/// The GDB script: connect, break in the loop, run to it twice, step, detach.
fn gdb_script(port: u16) -> String {
    format!(
        "set pagination off\n\
         set confirm off\n\
         set remotetimeout 20\n\
         target remote 127.0.0.1:{port}\n\
         info registers pc\n\
         break *{bp:#x}\n\
         continue\n\
         print $r0\n\
         continue\n\
         print $r0\n\
         stepi\n\
         print $pc\n\
         x/2i $pc\n\
         delete\n\
         detach\n\
         quit\n",
        bp = LOOP + 2,
    )
}

/// What `arm-none-eabi-gdb` prints (stdout and stderr, the port removed) for [`gdb_script`] against the board.
fn gdb_output(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let mut output = None;
    let end = debug(|port| {
        let script = dir.join(format!("{name}-{port}.gdb"));
        std::fs::write(&script, gdb_script(port)).unwrap();
        let out = Command::new("arm-none-eabi-gdb")
            .args(["-batch", "-nx", "-x"])
            .arg(&script)
            .output()
            .unwrap();
        std::fs::remove_file(&script).unwrap();
        let text = format!(
            "{}\n--- stderr\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        output = Some((
            text.replace(&port.to_string(), "PORT"),
            out.status.success(),
        ));
    });
    assert_eq!(end, Ok(130), "gdb detached and the test ended the run");
    let (text, success) = output.unwrap();
    assert!(success, "gdb failed:\n{text}");
    text
}

#[test]
fn arm_none_eabi_gdb_debugs_the_loop() {
    let o = gdb_output("loop");
    for line in [
        "Breakpoint 1, 0x08000012",
        "$1 = 0",
        "$2 = 1",
        "$3 = (void (*)()) 0x8000014",
    ] {
        assert!(o.contains(line), "{line} in\n{o}");
    }
}
