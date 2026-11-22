//! `--gdb=PORT` and `--gdb-no-wait` of the board command lines (A-machine-1b S3): the options, and runs that a
//! debugger over TCP starts and ends. The program prints `ok` through semihosting and exits.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

use sim_board_stm32u585::{CpuOnly, Outcome, cli, cli_until};
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

const FLASH: u32 = 0x0800_0000;
// movs r0,#4 (SYS_WRITE0); adr r1,msg; bkpt 0xab; movs r0,#0x18 (SYS_EXIT); ldr r1,=0x20026; bkpt 0xab;
// msg: .asciz "ok\n"; literal pool
const OK_PROG: &[u8] = &[
    0x04, 0x20, 0x02, 0xa1, 0xab, 0xbe, 0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, b'o', b'k', b'\n',
    0x00, 0x26, 0x00, 0x02, 0x00,
];
const PATIENCE: Duration = Duration::from_secs(20);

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

fn read(file: &[u8]) -> impl Fn(&str) -> Result<Vec<u8>, String> + '_ {
    |p| {
        if p == "fw.elf" {
            Ok(file.to_vec())
        } else {
            Err(format!("cannot read {p}"))
        }
    }
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| (*a).to_owned()).collect()
}

fn stderr(o: &Outcome) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// A port that nothing listens on.
fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Connects to `port` once the run listens on it.
fn connect(port: u16) -> TcpStream {
    let mut last = None;
    for _ in 0..4000 {
        match TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
            Ok(stream) => {
                stream.set_read_timeout(Some(PATIENCE)).unwrap();
                return stream;
            }
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no server on port {port}: {last:?}");
}

/// `$payload#cs`.
fn frame(payload: &str) -> Vec<u8> {
    let sum = payload.bytes().fold(0_u8, u8::wrapping_add);
    format!("${payload}#{sum:02x}").into_bytes()
}

#[test]
fn bad_gdb_options_are_reported() {
    let file = elf(OK_PROG);
    for (list, message) in [
        (
            &["--gdb=http", "fw.elf"][..],
            "u585-cpu-only: --gdb=http: expected a whole number in range\n",
        ),
        (
            &["--gdb=65536", "fw.elf"],
            "u585-cpu-only: --gdb=65536: expected a whole number in range\n",
        ),
        (
            &["--gdb-no-wait", "fw.elf"],
            "u585-cpu-only: --gdb-no-wait needs --gdb=<port>\n",
        ),
    ] {
        let o = cli::<CpuOnly, _>(&args(list), read(&file));
        assert_eq!((o.code, stderr(&o).as_str()), (2, message), "{list:?}");
    }
}

#[test]
fn a_port_that_is_taken_is_reported_and_a_failed_start_gives_it_back() {
    let file = elf(OK_PROG);
    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let o = cli::<CpuOnly, _>(&args(&[&format!("--gdb={port}"), "fw.elf"]), read(&file));
    assert_eq!(o.code, 2);
    assert!(
        stderr(&o).starts_with(&format!("u585-cpu-only: --gdb={port}: ")),
        "{}",
        stderr(&o)
    );
    drop(taken);
    // The ELF is bad: the run fails after it listened, and no thread is left holding the port.
    let port = free_port();
    let o = cli::<CpuOnly, _>(
        &args(&[&format!("--gdb={port}"), "fw.elf"]),
        read(b"not an ELF"),
    );
    assert_eq!(o.code, 2);
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
}

#[test]
fn a_run_with_gdb_waits_for_the_debugger_and_runs_when_it_continues() {
    let file = elf(OK_PROG);
    let port = free_port();
    let option = format!("--gdb={port}");
    let (o, reply) = std::thread::scope(|s| {
        let run = s.spawn(|| cli::<CpuOnly, _>(&args(&[&option, "fw.elf"]), read(&file)));
        let mut c = connect(port);
        c.write_all(&frame("?")).unwrap();
        let mut buf = [0; 8];
        c.read_exact(&mut buf).unwrap();
        c.write_all(&frame("c")).unwrap();
        (run.join().unwrap(), buf)
    });
    assert_eq!(&reply, b"+$S05#b8", "halted at the reset handler");
    assert_eq!((o.code, o.stdout.as_slice()), (0, b"ok\n".as_slice()));
    assert_eq!(stderr(&o), "");
}

#[test]
fn without_waiting_the_program_runs_to_its_end_with_no_debugger() {
    let file = elf(OK_PROG);
    let port = free_port();
    let option = format!("--gdb={port}");
    let o = cli::<CpuOnly, _>(&args(&["--gdb-no-wait", &option, "fw.elf"]), read(&file));
    assert_eq!((o.code, o.stdout.as_slice()), (0, b"ok\n".as_slice()));
}

#[test]
fn the_interrupt_flag_ends_a_run_that_waits_for_the_debugger() {
    let file = elf(OK_PROG);
    let port = free_port();
    let option = format!("--gdb={port}");
    let o = cli_until::<CpuOnly>(&args(&[&option, "fw.elf"]), &read(&file), &|i| {
        i.raise();
    });
    assert_eq!((o.code, o.stdout.as_slice()), (130, b"".as_slice()));
}
