use std::num::NonZeroU32;

use super::*;
use crate::config::HeapInfo;
use crate::console::MemConsole;
use crate::exit::StopReason;
use crate::files::MemFiles;
use crate::mem::testing::FlatMem;

const RAM: u32 = 0x2000_0000;
const BLOCK: u32 = RAM;
const PATH: u32 = RAM + 0x100;
const BUF: u32 = RAM + 0x200;
const RAM_SIZE: usize = 0x4000;

/// One machine's worth of semihosting: host state, guest RAM and the ports.
struct Rig {
    sh: Semihost,
    mem: FlatMem,
    console: MemConsole,
    files: MemFiles,
    with_files: bool,
    broken_console: bool,
    now: Instant,
}

impl Rig {
    fn new() -> Self {
        Self::with_config(Config::default())
    }

    fn with_config(config: Config) -> Self {
        Self {
            sh: Semihost::new(config),
            mem: FlatMem::new(RAM, RAM_SIZE),
            console: MemConsole::new(),
            files: MemFiles::new(),
            with_files: true,
            broken_console: false,
            now: Instant::ZERO,
        }
    }

    fn call(&mut self, op: u32, param: u32) -> Result<Outcome, SemihostError> {
        let files: Option<&mut dyn Files> = self.with_files.then_some(&mut self.files);
        let console: &mut dyn Console = if self.broken_console {
            &mut Broken
        } else {
            &mut self.console
        };
        let mut host = Host { console, files };
        let call = Call {
            op,
            param,
            now: self.now,
        };
        self.sh.handle(call, &mut self.mem, &mut host)
    }

    /// The r0 of a call that must return.
    fn ret(&mut self, op: u32, param: u32) -> u32 {
        r0(self.call(op, param).unwrap()).unwrap()
    }

    /// The error text of a call that must fail.
    fn err(&mut self, op: u32, param: u32) -> String {
        self.call(op, param).unwrap_err().to_string()
    }

    /// Calls `op` with an argument block holding `fields`.
    fn ret_block(&mut self, op: u32, fields: &[u32]) -> u32 {
        self.mem.put_words(BLOCK, fields);
        self.ret(op, BLOCK)
    }

    fn open(&mut self, path: &[u8], mode: u32) -> u32 {
        self.mem.put(PATH, path);
        self.ret_block(op::SYS_OPEN, &[PATH, mode, len(path)])
    }

    /// Runs `(op, block fields, expected r0)` steps in order.
    fn script(&mut self, steps: &[(u32, &[u32], u32)]) {
        for (i, &(op, fields, expected)) in steps.iter().enumerate() {
            assert_eq!(
                self.ret_block(op, fields),
                expected,
                "step {i} (op {op:#x})"
            );
        }
    }

    fn errno(&mut self) -> u32 {
        self.ret(op::SYS_ERRNO, 0)
    }
}

/// r0 of a returning call; `None` for an exit.
fn r0(out: Outcome) -> Option<u32> {
    match out {
        Outcome::Return(r0) => Some(r0),
        Outcome::Exit(_) => None,
    }
}

fn len(b: &[u8]) -> u32 {
    u32::try_from(b.len()).unwrap()
}

#[test]
fn debug_of_the_ports_shows_only_whether_there_are_files() {
    let mut console = MemConsole::new();
    let mut files = MemFiles::new();
    let with = Host {
        console: &mut console,
        files: Some(&mut files),
    };
    assert_eq!(format!("{with:?}"), "Host { files: true, .. }");
    let without = Host {
        console: &mut console,
        files: None,
    };
    assert_eq!(format!("{without:?}"), "Host { files: false, .. }");
}

const EBADF: u32 = 9;
const ENOENT: u32 = 2;
const EINVAL: u32 = 22;
const ESPIPE: u32 = 29;
const EIO: u32 = 5;

#[test]
fn tt_opens_stdin_stdout_and_stderr_by_mode() {
    let mut r = Rig::new();
    let (stdin, stdout, stderr) = (r.open(b":tt", 0), r.open(b":tt", 4), r.open(b":tt", 8));
    assert_eq!((stdin, stdout, stderr), (1, 2, 3));
    r.mem.put(BUF, b"out");
    assert_eq!(r.ret_block(op::SYS_WRITE, &[stdout, BUF, 3]), 0);
    assert_eq!(r.ret_block(op::SYS_WRITE, &[stderr, BUF, 2]), 0);
    assert_eq!(r.console.stdout, b"out");
    assert_eq!(r.console.stderr, b"ou");
    for h in [stdin, stdout, stderr] {
        assert_eq!(r.ret_block(op::SYS_ISTTY, &[h]), 1);
    }
}

#[test]
fn feature_bytes_report_exit_extended_and_stdout_stderr() {
    let mut r = Rig::new();
    let h = r.open(b":semihosting-features", 0);
    r.script(&[
        (op::SYS_FLEN, &[h], 5),
        (op::SYS_ISTTY, &[h], 0),
        (op::SYS_READ, &[h, BUF, 10], 5),
        (op::SYS_READ, &[h, BUF + 8, 10], 10),
    ]);
    assert_eq!(r.mem.get(BUF, 5), b"SHFB\x03");
}

#[test]
fn feature_bytes_are_seekable_and_reopenable() {
    let mut r = Rig::new();
    let h = r.open(b":semihosting-features", 0);
    r.script(&[
        (op::SYS_SEEK, &[h, 4], 0),
        (op::SYS_READ, &[h, BUF, 1], 0),
        (op::SYS_SEEK, &[h, 100], 0),
        (op::SYS_READ, &[h, BUF + 1, 1], 1),
        (op::SYS_CLOSE, &[h], 0),
    ]);
    assert_eq!(r.mem.get(BUF, 1), [0b11]);
    assert_eq!(r.open(b":semihosting-features", 1), h);
}

#[test]
fn feature_bytes_cannot_be_opened_for_writing_or_update() {
    let mut r = Rig::new();
    for mode in [2, 3, 4, 8] {
        assert_eq!(r.open(b":semihosting-features", mode), FAIL);
        assert_eq!(r.errno(), EINVAL);
    }
}

#[test]
fn invalid_mode_or_overlong_path_fails() {
    let mut r = Rig::new();
    assert_eq!(r.open(b":tt", 12), FAIL);
    assert_eq!(r.errno(), EINVAL);
    assert_eq!(r.ret_block(op::SYS_OPEN, &[PATH, 0, MAX_PATH + 1]), FAIL);
}

#[test]
fn ordinary_paths_need_the_files_port() {
    let mut r = Rig::new();
    r.with_files = false;
    assert_eq!(r.open(b"data.bin", 0), FAIL);
    assert_eq!(r.errno(), ENOENT);
    r.with_files = true;
    assert_eq!(r.open(b"data.bin", 0), FAIL);
    assert_eq!(r.errno(), ENOENT);
}

#[test]
fn files_read_seek_and_length_through_the_port() {
    let mut r = Rig::new();
    r.files.insert(b"in.txt", b"hello world");
    let h = r.open(b"in.txt", 1);
    r.script(&[
        (op::SYS_ISTTY, &[h], 0),
        (op::SYS_FLEN, &[h], 11),
        (op::SYS_SEEK, &[h, 6], 0),
        (op::SYS_READ, &[h, BUF, 16], 11),
        // Read-only: the port refuses, nothing is written.
        (op::SYS_WRITE, &[h, BUF, 3], 3),
        (op::SYS_ERRNO, &[], EBADF),
        (op::SYS_CLOSE, &[h], 0),
    ]);
    assert_eq!(r.mem.get(BUF, 5), b"world");
}

#[test]
fn files_write_through_the_port() {
    let mut r = Rig::new();
    let out = r.open(b"out.txt", 5);
    r.mem.put(BUF, b"result");
    r.script(&[
        (op::SYS_WRITE, &[out, BUF, 6], 0),
        (op::SYS_READ, &[out, BUF, 1], FAIL),
        (op::SYS_ERRNO, &[], EBADF),
    ]);
    assert_eq!(r.files.contents(b"out.txt"), Some(&b"result"[..]));
}

#[test]
fn file_handles_without_the_files_port_are_bad() {
    let mut r = Rig::new();
    r.files.insert(b"f", b"x");
    let h = r.open(b"f", 0);
    r.with_files = false;
    for op in [op::SYS_READ, op::SYS_SEEK, op::SYS_FLEN] {
        assert_eq!(r.ret_block(op, &[h, BUF, 1]), FAIL, "op {op:#x}");
        assert_eq!(r.errno(), EBADF);
    }
    assert_eq!(r.ret_block(op::SYS_WRITE, &[h, BUF, 1]), 1);
    assert_eq!(r.ret_block(op::SYS_CLOSE, &[h]), FAIL);
    assert_eq!(r.errno(), EBADF);
    assert_eq!(r.ret_block(op::SYS_ISTTY, &[h]), FAIL, "released anyway");
}

/// A files port whose writes are short and whose other operations fail.
struct Stingy;

impl Files for Stingy {
    fn open(&mut self, _: &[u8], _: OpenMode) -> Result<FileId, Errno> {
        Ok(FileId(0))
    }
    fn close(&mut self, _: FileId) -> Result<(), Errno> {
        Err(Errno::Io)
    }
    fn read(&mut self, _: FileId, _: &mut [u8]) -> Result<usize, Errno> {
        Err(Errno::Io)
    }
    fn write(&mut self, _: FileId, data: &[u8]) -> Result<usize, Errno> {
        Ok(data.len() / 2)
    }
    fn seek(&mut self, _: FileId, _: u32) -> Result<(), Errno> {
        Err(Errno::Acces)
    }
    fn len(&mut self, _: FileId) -> Result<u32, Errno> {
        Err(Errno::Io)
    }
}

#[test]
fn port_errors_and_short_writes_reach_the_guest() {
    let mut sh = Semihost::new(Config::default());
    let mut mem = FlatMem::new(RAM, RAM_SIZE);
    let mut console = MemConsole::new();
    let mut stingy = Stingy;
    let mut call = |op, fields: &[u32]| {
        mem.put_words(BLOCK, fields);
        let mut host = Host {
            console: &mut console,
            files: Some(&mut stingy),
        };
        let call = Call {
            op,
            param: BLOCK,
            now: Instant::ZERO,
        };
        r0(sh.handle(call, &mut mem, &mut host).unwrap()).unwrap()
    };
    let h = call(op::SYS_OPEN, &[PATH, 0, 0]);
    let steps: [(u32, &[u32]); 10] = [
        (op::SYS_WRITE, &[h, BUF, 10]),
        (op::SYS_WRITE, &[h, BUF, 600]), // one port write: half of it
        (op::SYS_READ, &[h, BUF, 10]),
        (op::SYS_ERRNO, &[]),
        (op::SYS_SEEK, &[h, 0]),
        (op::SYS_ERRNO, &[]),
        (op::SYS_FLEN, &[h]),
        (op::SYS_CLOSE, &[h]),
        (op::SYS_ERRNO, &[]),
        (op::SYS_CLOSE, &[h]), // the handle was released
    ];
    let results: Vec<u32> = steps.iter().map(|(op, f)| call(*op, f)).collect();
    assert_eq!(
        results,
        [5, 300, FAIL, EIO, FAIL, 13, FAIL, FAIL, EIO, FAIL]
    );
}

#[test]
fn handles_run_out_and_are_reused_lowest_first() {
    let mut r = Rig::new();
    for expected in 1..=u32::try_from(MAX_HANDLES).unwrap() {
        assert_eq!(r.open(b":tt", 4), expected);
    }
    assert_eq!(r.open(b":tt", 4), FAIL);
    assert_eq!(r.errno(), 24);
    assert_eq!(r.ret_block(op::SYS_CLOSE, &[7]), 0);
    assert_eq!(r.open(b":tt", 0), 7);
}

#[test]
fn bad_handles_are_rejected() {
    let mut r = Rig::new();
    for h in [0, 1, 65, u32::MAX] {
        assert_eq!(r.ret_block(op::SYS_CLOSE, &[h]), FAIL);
        assert_eq!(r.ret_block(op::SYS_ISTTY, &[h]), FAIL);
        assert_eq!(r.ret_block(op::SYS_SEEK, &[h, 0]), FAIL);
        assert_eq!(r.ret_block(op::SYS_FLEN, &[h]), FAIL);
        assert_eq!(r.ret_block(op::SYS_READ, &[h, BUF, 1]), FAIL);
        assert_eq!(r.ret_block(op::SYS_WRITE, &[h, BUF, 1]), FAIL);
        assert_eq!(r.errno(), EBADF);
    }
}

#[test]
fn console_streams_are_one_way_and_not_seekable() {
    let mut r = Rig::new();
    let (stdin, stdout) = (r.open(b":tt", 0), r.open(b":tt", 4));
    assert_eq!(r.ret_block(op::SYS_WRITE, &[stdin, BUF, 1]), FAIL);
    assert_eq!(r.ret_block(op::SYS_READ, &[stdout, BUF, 1]), FAIL);
    for h in [stdin, stdout] {
        assert_eq!(r.ret_block(op::SYS_SEEK, &[h, 0]), FAIL);
        assert_eq!(r.errno(), ESPIPE);
        assert_eq!(r.ret_block(op::SYS_FLEN, &[h]), FAIL);
        assert_eq!(r.errno(), ESPIPE);
    }
    let features = r.open(b":semihosting-features", 0);
    assert_eq!(r.ret_block(op::SYS_WRITE, &[features, BUF, 1]), FAIL);
}

#[test]
fn write_passes_large_buffers_in_one_operation() {
    let mut r = Rig::new();
    let stdout = r.open(b":tt", 4);
    let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    r.mem.put(BUF, &data);
    assert_eq!(r.ret_block(op::SYS_WRITE, &[stdout, BUF, 5000]), 0);
    assert_eq!(r.console.stdout, data);
    assert_eq!(r.ret_block(op::SYS_WRITE, &[stdout, BUF, 0]), 0);
}

#[test]
fn read_from_stdin_stops_at_a_short_read() {
    let mut r = Rig::new();
    let stdin = r.open(b":tt", 0);
    r.console.push_input(b"abc");
    assert_eq!(r.ret_block(op::SYS_READ, &[stdin, BUF, 10]), 7);
    assert_eq!(r.mem.get(BUF, 3), b"abc");
    let long = vec![b'z'; 300];
    r.console.push_input(&long);
    assert_eq!(r.ret_block(op::SYS_READ, &[stdin, BUF, 300]), 0);
    assert_eq!(r.mem.get(BUF, 300), long.as_slice());
    assert_eq!(
        r.ret_block(op::SYS_READ, &[stdin, BUF, 4]),
        4,
        "end of input"
    );
    assert_eq!(
        r.ret_block(op::SYS_READ, &[stdin, BUF, 0x20_0000]),
        0x20_0000,
        "a huge length asks the port for at most MAX_READ bytes"
    );
}

#[test]
fn readc_returns_a_byte_or_minus_one() {
    let mut r = Rig::new();
    r.console.push_input(b"x");
    assert_eq!(r.ret(op::SYS_READC, 0), u32::from(b'x'));
    assert_eq!(r.ret(op::SYS_READC, 0), FAIL);
}

#[test]
fn writec_and_write0_go_to_stdout() {
    let mut r = Rig::new();
    r.mem.put(BUF, b"!");
    assert_eq!(r.ret(op::SYS_WRITEC, BUF), 0);
    let mut s = vec![b'a'; 300];
    s.push(0);
    r.mem.put(BUF, &s);
    assert_eq!(r.ret(op::SYS_WRITE0, BUF), 0);
    assert_eq!(r.console.stdout.len(), 301);
    assert_eq!(r.console.stdout[0], b'!');
    assert!(r.console.stdout[1..].iter().all(|&b| b == b'a'));
}

#[test]
fn write0_without_terminator_before_the_top_of_memory_is_an_error() {
    let mut sh = Semihost::new(Config::default());
    let mut mem = FlatMem::new(0xFFFF_FF00, 0x100);
    mem.put(0xFFFF_FFF0, &[b'x'; 16]);
    let mut console = MemConsole::new();
    let mut host = Host {
        console: &mut console,
        files: None,
    };
    let call = Call {
        op: op::SYS_WRITE0,
        param: 0xFFFF_FFF0,
        now: Instant::ZERO,
    };
    let err = sh.handle(call, &mut mem, &mut host).unwrap_err();
    assert_eq!(
        err.to_string(),
        "SYS_WRITE0 string at 0xfffffff0 has no terminator"
    );
}

const BAD: u32 = 0x1000;
const BAD_FAULT: &str = "guest memory fault at 0x00001000";

#[test]
fn unreadable_argument_blocks_are_memory_faults() {
    let mut r = Rig::new();
    for op in [
        op::SYS_OPEN,
        op::SYS_CLOSE,
        op::SYS_WRITEC,
        op::SYS_WRITE0,
        op::SYS_WRITE,
        op::SYS_READ,
        op::SYS_ISERROR,
        op::SYS_ISTTY,
        op::SYS_SEEK,
        op::SYS_FLEN,
        op::SYS_GET_CMDLINE,
        op::SYS_HEAPINFO,
        op::SYS_ELAPSED,
        op::SYS_EXIT_EXTENDED,
    ] {
        assert_eq!(r.err(op, BAD), BAD_FAULT, "op {op:#x}");
    }
}

#[test]
fn unreachable_buffers_are_memory_faults() {
    let mut r = Rig::new();
    r.mem.put_words(BLOCK, &[BAD, 0, 3]);
    assert_eq!(r.err(op::SYS_OPEN, BLOCK), BAD_FAULT);
    let stdout = r.open(b":tt", 4);
    r.mem.put_words(BLOCK, &[stdout, BAD, 3]);
    assert_eq!(r.err(op::SYS_WRITE, BLOCK), BAD_FAULT);
    let stdin = r.open(b":tt", 0);
    r.console.push_input(b"abc");
    r.mem.put_words(BLOCK, &[stdin, BAD, 3]);
    assert_eq!(r.err(op::SYS_READ, BLOCK), BAD_FAULT);
    r.mem.put_words(BLOCK, &[BAD]);
    assert_eq!(r.err(op::SYS_HEAPINFO, BLOCK), BAD_FAULT);
}

#[test]
fn cmdline_write_faults_are_memory_faults() {
    let mut r = Rig::with_config(Config {
        cmdline: b"prog -v".to_vec(),
        ..Config::default()
    });
    r.mem.put_words(BLOCK, &[BAD, 80]);
    assert_eq!(r.err(op::SYS_GET_CMDLINE, BLOCK), BAD_FAULT);
    let end = RAM + u32::try_from(RAM_SIZE).unwrap();
    r.mem.put_words(BLOCK, &[end - 7, 80]);
    assert_eq!(
        r.err(op::SYS_GET_CMDLINE, BLOCK),
        "guest memory fault at 0x20004000"
    );
    r.mem.put_words(BLOCK, &[BUF, 80]);
    r.mem.protect(BLOCK + 4);
    assert_eq!(
        r.err(op::SYS_GET_CMDLINE, BLOCK),
        "guest memory fault at 0x20000004"
    );
}

#[test]
fn iserror_flags_negative_status_words() {
    let mut r = Rig::new();
    assert_eq!(r.ret_block(op::SYS_ISERROR, &[0]), 0);
    assert_eq!(r.ret_block(op::SYS_ISERROR, &[5]), 0);
    assert_eq!(r.ret_block(op::SYS_ISERROR, &[FAIL]), 1);
    assert_eq!(r.ret_block(op::SYS_ISERROR, &[0x8000_0000]), 1);
}

#[test]
fn errno_starts_at_zero_and_keeps_the_last_failure() {
    let mut r = Rig::new();
    assert_eq!(r.errno(), 0);
    r.ret_block(op::SYS_CLOSE, &[9]);
    let _ = r.open(b":tt", 0);
    assert_eq!(r.errno(), EBADF);
}

#[test]
fn time_comes_from_simulated_time_only() {
    let mut r = Rig::with_config(Config {
        epoch_seconds: 1_700_000_000,
        ..Config::default()
    });
    r.now = Instant::from_ps(12_345_678_901_234); // 12.345678901234 s
    assert_eq!(r.ret(op::SYS_CLOCK, 0), 1234);
    assert_eq!(r.ret(op::SYS_TIME, 0), 1_700_000_012);
    assert_eq!(r.ret(op::SYS_TICKFREQ, 0), 1_000_000);
    assert_eq!(r.ret(op::SYS_ELAPSED, BUF), 0);
    assert_eq!((r.mem.word(BUF), r.mem.word(BUF + 4)), (12_345_678, 0));
}

#[test]
fn elapsed_is_a_64_bit_tick_count() {
    let mut r = Rig::with_config(Config {
        tick_hz: NonZeroU32::new(4_000_000_000).unwrap(),
        ..Config::default()
    });
    r.now = Instant::from_ps(5_000 * 1_000_000_000_000);
    assert_eq!(r.ret(op::SYS_TICKFREQ, 0), 4_000_000_000);
    assert_eq!(r.ret(op::SYS_ELAPSED, BUF), 0);
    let ticks = 5_000u64 * 4_000_000_000;
    assert_eq!(
        (r.mem.word(BUF), r.mem.word(BUF + 4)),
        ((ticks & 0xFFFF_FFFF) as u32, (ticks >> 32) as u32)
    );
    r.now = Instant::MAX;
    assert_eq!(r.ret(op::SYS_ELAPSED, BUF), 0);
}

#[test]
fn time_wraps_like_an_unsigned_32_bit_time_t() {
    let mut r = Rig::with_config(Config {
        epoch_seconds: u32::MAX,
        ..Config::default()
    });
    r.now = Instant::from_ps(2_000_000_000_000);
    assert_eq!(r.ret(op::SYS_TIME, 0), 1);
}

#[test]
fn cmdline_is_copied_with_terminator_and_length() {
    let mut r = Rig::with_config(Config {
        cmdline: b"prog -v".to_vec(),
        ..Config::default()
    });
    r.mem.put(BUF, &[0xEE; 16]);
    assert_eq!(r.ret_block(op::SYS_GET_CMDLINE, &[BUF, 80]), 0);
    assert_eq!(r.mem.get(BUF, 9), b"prog -v\0\xEE");
    assert_eq!(r.mem.word(BLOCK + 4), 7);
    assert_eq!(r.ret_block(op::SYS_GET_CMDLINE, &[BUF, 7]), FAIL);
    assert_eq!(r.errno(), EINVAL);
    assert_eq!(r.ret_block(op::SYS_GET_CMDLINE, &[BUF, 8]), 0);
}

#[test]
fn heapinfo_fills_the_block_behind_the_pointer() {
    let heap = HeapInfo {
        heap_base: Addr::new(0x2000_1000),
        heap_limit: Addr::new(0x2003_0000),
        stack_base: Addr::new(0x2004_0000),
        stack_limit: Addr::new(0x2003_F000),
    };
    let mut r = Rig::with_config(Config {
        heap,
        ..Config::default()
    });
    assert_eq!(r.ret_block(op::SYS_HEAPINFO, &[BUF]), 0);
    let words: Vec<u32> = (0..4).map(|i| r.mem.word(BUF + 4 * i)).collect();
    assert_eq!(words, [0x2000_1000, 0x2003_0000, 0x2004_0000, 0x2003_F000]);
}

#[test]
fn exit_reports_application_exit_and_other_reasons() {
    let mut r = Rig::new();
    let exit = r.call(op::SYS_EXIT, 0x2_0026).unwrap();
    assert_eq!(exit, Outcome::Exit(Exit::Application { status: 0 }));
    assert_eq!(r0(exit), None);
    assert_eq!(
        r.call(op::SYS_EXIT, 0x2_0023).unwrap(),
        Outcome::Exit(Exit::Stopped {
            reason: StopReason::RunTimeErrorUnknown,
            subcode: None
        })
    );
    r.mem.put_words(BLOCK, &[0x2_0026, 3]);
    assert_eq!(
        r.call(op::SYS_EXIT_EXTENDED, BLOCK).unwrap(),
        Outcome::Exit(Exit::Application { status: 3 })
    );
}

#[test]
fn unsupported_operations_are_errors() {
    let mut r = Rig::new();
    for op in [0x14, 0x17, 0x19, 0x21, 0x32, 0x100] {
        let expected = format!("semihosting operation {op:#x} is not supported");
        assert_eq!(r.err(op, 0), expected);
    }
}

#[test]
fn host_changing_operations_are_refused_at_guest_level() {
    let mut r = Rig::new();
    for op in [
        op::SYS_TMPNAM,
        op::SYS_REMOVE,
        op::SYS_RENAME,
        op::SYS_SYSTEM,
    ] {
        assert_eq!(r.ret(op, BLOCK), FAIL, "op {op:#x}");
        assert_eq!(r.errno(), 13);
    }
}

/// A console whose host side always fails.
struct Broken;

impl Console for Broken {
    fn write(&mut self, _: Stream, _: &[u8]) -> io::Result<()> {
        Err(io::Error::other("closed"))
    }
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("closed"))
    }
}

#[test]
fn console_failures_are_errors() {
    let mut r = Rig::new();
    let (stdin, stdout) = (r.open(b":tt", 0), r.open(b":tt", 4));
    let mut long = vec![b'a'; 300];
    long.push(0);
    r.mem.put(BUF, &long);
    r.mem.put(PATH, b"a\0");
    r.broken_console = true;
    let closed = "semihosting console: closed";
    assert_eq!(r.err(op::SYS_WRITEC, BUF), closed);
    assert_eq!(r.err(op::SYS_READC, 0), closed);
    assert_eq!(r.err(op::SYS_WRITE0, BUF), closed, "chunk flush");
    assert_eq!(r.err(op::SYS_WRITE0, PATH), closed, "final flush");
    r.mem.put_words(BLOCK, &[stdout, BUF, 3]);
    assert_eq!(r.err(op::SYS_WRITE, BLOCK), closed);
    r.mem.put_words(BLOCK, &[stdin, BUF, 3]);
    assert_eq!(r.err(op::SYS_READ, BLOCK), closed);
}

#[test]
fn only_clock_time_and_elapsed_read_the_time() {
    let reads = |op| {
        Call {
            op,
            param: 0,
            now: Instant::ZERO,
        }
        .reads_time()
    };
    let timed: Vec<u32> = (0..=0x31).filter(|&op| reads(op)).collect();
    assert_eq!(timed, [op::SYS_CLOCK, op::SYS_TIME, op::SYS_ELAPSED]);
}
