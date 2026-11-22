//! The front ends end a run through the machine's stop handle (A-machine-2 S7, crates/sim-machine/README.md "Stopping
//! a run"): the stop comes from another thread while the guest runs forever, for the command line (the
//! `Interrupt` a signal handler raises) and for the GDB socket (the interrupt byte `0x03`). The assertions are on
//! the results of the runs; every wait for the other side has a timeout.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

use sim_board_stm32u585::{CpuOnly, Interrupt, Outcome, cli, cli_until};
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

const FLASH: u32 = 0x0800_0000;
/// `b .`: the reset handler never ends.
const ENDLESS: &[u8] = &[0xfe, 0xe7];
/// How long a test waits for the other side before it fails.
const PATIENCE: Duration = Duration::from_secs(60);

/// An ELF with the vector table and `prog` at `0x0800_0010`.
fn elf(prog: &[u8]) -> Vec<u8> {
    let entry = FLASH + 0x10 + 1;
    let mut flash: Vec<u8> = [0x200C_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    flash.extend_from_slice(prog);
    let mut b = ElfBuilder::new(EM_ARM);
    b.phs = vec![Ph::load(FLASH, FLASH, &flash, 0x40)];
    b.build()
}

fn args(list: &[String]) -> Vec<String> {
    list.to_vec()
}

/// A port that nothing listens on.
fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Runs the command line `list` on a thread; the interrupt of its machine, and the outcome when it ends.
fn start(list: &[String]) -> (mpsc::Receiver<Interrupt>, mpsc::Receiver<Outcome>) {
    let (interrupt_tx, interrupt) = mpsc::channel();
    let (outcome_tx, outcome) = mpsc::channel();
    let list = args(list);
    let file = elf(ENDLESS);
    std::thread::Builder::new()
        .name("front-end-run".to_owned())
        .spawn(move || {
            let o = cli_until::<CpuOnly>(&list, &|_| Ok(file.clone()), &|i| {
                interrupt_tx.send(i.clone()).unwrap();
            });
            outcome_tx.send(o).unwrap();
        })
        .unwrap();
    (interrupt, outcome)
}

#[test]
fn an_interrupt_from_another_thread_ends_an_endless_run_with_status_130() {
    let (interrupt, outcome) = start(&["fw.elf".to_owned()]);
    interrupt.recv_timeout(PATIENCE).unwrap().raise();
    let o = outcome.recv_timeout(PATIENCE).unwrap();
    assert_eq!((o.code, o.stdout.as_slice()), (130, b"".as_slice()));
}

#[test]
fn an_interrupt_ends_a_run_with_a_time_limit_that_is_far_away() {
    let (interrupt, outcome) = start(&["--for=3600s".to_owned(), "fw.elf".to_owned()]);
    interrupt.recv_timeout(PATIENCE).unwrap().raise();
    assert_eq!(outcome.recv_timeout(PATIENCE).unwrap().code, 130);
}

#[test]
fn a_time_limit_ends_an_endless_run_with_status_0() {
    let file = elf(ENDLESS);
    let o = cli::<CpuOnly, String>(
        &args(&["--for=5ms".to_owned(), "fw.elf".to_owned()]),
        |_| Ok(file.clone()),
    );
    assert_eq!(o.code, 0);
}

/// `$payload#cs`.
fn frame(payload: &str) -> Vec<u8> {
    let sum = payload.bytes().fold(0_u8, u8::wrapping_add);
    format!("${payload}#{sum:02x}").into_bytes()
}

/// Connects to `port` once the run listens on it (the wait is for the listener to appear, not for the run).
fn connect(port: u16) -> TcpStream {
    for _ in 0..4000 {
        if let Ok(stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
            stream.set_read_timeout(Some(PATIENCE)).unwrap();
            return stream;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no server on port {port}");
}

/// Reads one reply packet (after any acknowledgments): its payload.
fn reply(stream: &mut TcpStream) -> String {
    let mut text = Vec::new();
    let mut byte = [0];
    while !text.ends_with(b"#") || text.len() < 3 {
        stream.read_exact(&mut byte).unwrap();
        text.push(byte[0]);
    }
    let mut sum = [0; 2];
    stream.read_exact(&mut sum).unwrap();
    let start = text.iter().position(|&b| b == b'$').unwrap();
    String::from_utf8_lossy(&text[start + 1..text.len() - 1]).into_owned()
}

#[test]
fn the_debuggers_interrupt_byte_stops_a_core_that_runs_forever_and_the_stop_is_reported() {
    let port = free_port();
    let option = format!("--gdb={port}");
    let (_interrupt, outcome) = start(&["--gdb-no-wait".to_owned(), option, "fw.elf".to_owned()]);
    let mut c = connect(port);
    // The connection halts the core that runs.
    c.write_all(&frame("?")).unwrap();
    assert_eq!(reply(&mut c), "S05");
    // Continue: the core runs forever; the interrupt byte reaches it while it runs.
    c.write_all(&frame("c")).unwrap();
    c.write_all(&[0x03]).unwrap();
    assert_eq!(reply(&mut c), "S02");
    c.write_all(&frame("k")).unwrap();
    assert_eq!(outcome.recv_timeout(PATIENCE).unwrap().code, 0);
}

#[test]
fn a_process_interrupt_ends_a_gdb_run_whose_core_runs_forever() {
    let port = free_port();
    let option = format!("--gdb={port}");
    let (interrupt, outcome) = start(&["--gdb-no-wait".to_owned(), option, "fw.elf".to_owned()]);
    let mut c = connect(port);
    c.write_all(&frame("?")).unwrap();
    assert_eq!(reply(&mut c), "S05");
    c.write_all(&frame("c")).unwrap();
    interrupt.recv_timeout(PATIENCE).unwrap().raise();
    assert_eq!(outcome.recv_timeout(PATIENCE).unwrap().code, 130);
}
