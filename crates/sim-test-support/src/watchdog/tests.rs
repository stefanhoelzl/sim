use std::ffi::OsStr;
use std::fs::{self, File};
use std::hint::black_box;
use std::io::Read as _;
use std::os::fd::AsRawFd as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use super::message::{self, CAPACITY};
use super::{
    LIFTED, LIMITS, Limits, MARKS, MEMCHECK, Over, Reading, Stat, limits, mark, parse_stat,
    prepare, report, step, watch, write_all,
};

/// An empty directory of the test `name` of this process, below the workspace's `target/`.
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sim-test-support-tests")
        .join(format!("{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("the scratch directory is created");
    dir
}

/// The thread `tid` at `cpu` ms of CPU and `wall` ms of wall time.
fn reading(tid: i32, cpu: u64, wall: u64) -> Reading {
    Reading {
        tid,
        cpu: Duration::from_millis(cpu),
        wall: Duration::from_millis(wall),
    }
}

/// The main thread is 1, the watchdog 2.
const SKIP: [i32; 2] = [1, 2];

#[test]
fn the_limits_are_300_ms_of_cpu_and_30_s_of_wall_time() {
    assert_eq!(
        LIMITS,
        Limits {
            cpu: Duration::from_millis(300),
            wall: Duration::from_secs(30),
        }
    );
}

#[test]
fn the_limits_hold_unless_the_memcheck_switch_is_set() {
    assert_eq!(limits(None), Some(LIMITS));
    assert_eq!(limits(Some(OsStr::new("1"))), None);
    assert_eq!(limits(Some(OsStr::new(""))), None);
}

#[test]
fn a_watch_without_limits_returns() {
    watch(1, 2, None);
}

#[test]
fn a_thread_at_300_ms_of_cpu_is_stopped_and_one_at_299_is_not() {
    assert_eq!(step(&[reading(3, 299, 299)], SKIP, LIMITS), None);
    assert_eq!(
        step(&[reading(3, 299, 400), reading(4, 300, 300)], SKIP, LIMITS),
        Some((4, Over::Cpu))
    );
}

#[test]
fn a_thread_at_30_s_of_wall_time_is_stopped_and_one_short_of_it_is_not() {
    assert_eq!(step(&[reading(3, 10, 29_999)], SKIP, LIMITS), None);
    assert_eq!(
        step(&[reading(3, 10, 30_000)], SKIP, LIMITS),
        Some((3, Over::Wall))
    );
}

#[test]
fn a_thread_past_both_limits_is_stopped_for_its_cpu() {
    assert_eq!(
        step(&[reading(3, 400, 40_000)], SKIP, LIMITS),
        Some((3, Over::Cpu))
    );
}

#[test]
fn the_main_thread_and_the_watchdog_are_never_stopped() {
    let over = [reading(1, 5_000, 60_000), reading(2, 5_000, 60_000)];
    assert_eq!(step(&over, SKIP, LIMITS), None);
    assert_eq!(
        step(&[over[0], over[1], reading(3, 300, 0)], SKIP, LIMITS),
        Some((3, Over::Cpu))
    );
}

/// A line of `/proc/<pid>/task/<tid>/stat` of a thread named `a) b(c`: 120 + 31 clock ticks of CPU, started 7777 ticks
/// after boot.
const STAT: &str = "4242 (a) b(c) R 1 2 3 4 5 6 7 8 9 10 120 31 11 12 13 14 15 16 7777 17 18";

#[test]
fn a_stat_line_gives_the_name_the_cpu_and_the_start() {
    let stat = parse_stat(STAT).expect("the stat line parses");
    assert_eq!(stat.comm, "a) b(c");
    assert_eq!(stat.cpu, Duration::from_millis(1510));
    assert_eq!(stat.start, 7777);
}

#[test]
fn a_malformed_stat_line_gives_nothing() {
    let cut = |fields: usize| -> String {
        let (head, tail) = STAT.split_at(STAT.rfind(')').expect("the line has a ')'") + 1);
        let kept: Vec<&str> = tail.split_whitespace().take(fields).collect();
        format!("{head} {}", kept.join(" "))
    };
    for line in [
        "4242 a R 1".to_owned(),
        "4242 a) R 1".to_owned(),
        cut(11),
        cut(12),
        cut(19),
        STAT.replace(" 120 ", " x "),
    ] {
        assert!(parse_stat(&line).is_none(), "{line}");
    }
}

#[test]
fn write_all_writes_every_part_and_stops_on_an_error() {
    let dir = scratch("write");
    let path = dir.join("out");
    let file = File::create(&path).expect("the output file is created");
    write_all(file.as_raw_fd(), &[b"one, ", b"", b"two"]);
    drop(file);
    let mut text = String::new();
    File::open(&path)
        .expect("the output file opens")
        .read_to_string(&mut text)
        .expect("the output file reads as text");
    assert_eq!(text, "one, two");
    write_all(-1, &[b"nowhere"]);
    fs::remove_dir_all(&dir).expect("the scratch directory is removed");
}

#[test]
fn the_mark_is_the_binarys_file_name_in_the_marks_directory() {
    let dir = scratch("marks");
    mark(Some(dir.as_os_str()));
    mark(None);
    let name = std::env::current_exe().expect("the test binary has a path");
    let marks: Vec<_> = fs::read_dir(&dir)
        .expect("the marks directory reads")
        .map(|entry| entry.expect("each mark reads").file_name())
        .collect();
    assert_eq!(
        marks,
        [name.file_name().expect("the test binary has a file name")]
    );
    fs::remove_dir_all(&dir).expect("the scratch directory is removed");
}

/// Under `./x memcheck` the watch thread ends at once, so this binary has none.
#[test]
fn the_watchdog_runs_in_this_binary() {
    let limited = limits(std::env::var_os(MEMCHECK).as_deref()).is_some();
    // The thread names itself once it runs, which can be after this test starts: it has a second to.
    let names = || -> Vec<String> {
        fs::read_dir("/proc/self/task")
            .expect("the task directory reads")
            .filter_map(|entry| {
                fs::read_to_string(entry.expect("each task entry reads").path().join("comm")).ok()
            })
            .collect()
    };
    let has_watchdog = |names: &[String]| names.iter().any(|name| name.trim() == "sim-watchdog");
    let found = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        has_watchdog(&names())
    });
    assert_eq!(found, limited, "{:?}", names());
}

/// The calling thread's CPU time, to the nanosecond: the first field of its `schedstat`.
fn cpu() -> Duration {
    let text = fs::read_to_string("/proc/thread-self/schedstat").expect("the schedstat file reads");
    Duration::from_nanos(
        text.split_whitespace()
            .next()
            .expect("the schedstat has a first field")
            .parse()
            .expect("the CPU time is a number"),
    )
}

/// The test the re-run below runs: 350 ms of CPU, a name longer than the 15 bytes the kernel keeps.
#[test]
#[ignore = "it fails by design: the re-run test runs it in a process of its own"]
fn a_test_of_350_ms_of_cpu_with_a_long_name() {
    let end = cpu() + Duration::from_millis(350);
    while cpu() < end {
        for i in 0..10_000_u32 {
            black_box(i);
        }
    }
}

/// The name of the test above.
const OVER: &str = "watchdog::tests::a_test_of_350_ms_of_cpu_with_a_long_name";

/// This binary, run again on the test above, with `SIM_WATCHDOG_MEMCHECK` set to `memcheck` or not set.
fn rerun(memcheck: Option<&str>) -> std::process::Output {
    let mut command = Command::new(std::env::current_exe().expect("the test binary has a path"));
    command
        .args([
            "--ignored",
            "--exact",
            OVER,
            "--test-threads=1",
            "--nocapture",
        ])
        .env_remove(MARKS)
        .env_remove(MEMCHECK);
    if let Some(value) = memcheck {
        command.env(MEMCHECK, value);
    }
    command.output().expect("the test binary runs again")
}

/// The re-run aborts, and its standard error names the test in full.
#[test]
fn a_test_past_300_ms_of_cpu_aborts_its_binary_with_its_full_name() {
    let name = OVER;
    let output = rerun(None);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.signal(), Some(libc::SIGABRT), "{stderr}");
    assert!(
        stderr.contains(&format!("the test `{name}` passed its 300 ms of CPU")),
        "{stderr}"
    );
}

/// With `SIM_WATCHDOG_MEMCHECK` set, the re-run passes past 300 ms of CPU, and its standard error says why.
#[test]
fn the_memcheck_switch_lifts_the_limit() {
    let output = rerun(Some("1"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains(LIFTED), "{stderr}");
}

#[test]
fn a_message_names_the_test_its_limit_and_its_time() {
    let cpu = message::message(b"a::test", Over::Cpu, 310, true);
    assert_eq!(
        cpu.as_bytes(),
        b"sim-test-support watchdog: the test `a::test` passed its 300 ms of CPU: 310 ms\n"
    );
    let wall = message::message(b"a::test_of_a_", Over::Wall, 30_002, false);
    assert_eq!(
        wall.as_bytes(),
        &b"sim-test-support watchdog: the thread `a::test_of_a_` passed its 30 s of wall time: 30002 ms; it didn't \
           answer the watchdog's signal\n"[..]
    );
}

#[test]
fn a_message_past_its_capacity_is_cut() {
    let long = [b'x'; 2 * CAPACITY];
    let cut = message::message(&long, Over::Cpu, 1, true);
    assert_eq!(cut.as_bytes().len(), CAPACITY);
    assert!(cut.as_bytes().ends_with(b"xxx"));
}

#[test]
fn a_thread_is_named_by_its_rust_name_else_by_its_comm() {
    assert_eq!(
        message::name(Some("a::long_test"), b"a::long_te"),
        b"a::long_test"
    );
    assert_eq!(message::name(None, b"a::long_te"), b"a::long_te");
}

/// One test, since the held thread is the process's: the watchdog holds the thread at a limit, and the handler's report
/// and the watchdog's own read it.
#[test]
fn the_held_thread_is_the_one_found_and_its_report_names_it() {
    let stat = |comm: &str| Stat {
        comm: comm.to_owned(),
        cpu: Duration::ZERO,
        start: 0,
    };
    let threads = [
        (3, stat("a::test_of_thre")),
        (4, stat("b::test_of_four_and_more")),
    ];
    let readings = [reading(3, 320, 10), reading(4, 10, 30_500)];
    assert_eq!(prepare(None, &readings, &threads), None);
    assert_eq!(prepare(Some((3, Over::Cpu)), &readings, &threads), Some(3));
    let held = message::held();
    assert_eq!(
        (held.over, held.millis, held.comm()),
        (Over::Cpu, 320, &b"a::test_of_thre"[..])
    );
    assert_eq!(prepare(Some((4, Over::Wall)), &readings, &threads), Some(4));
    let held = message::held();
    assert_eq!(
        (held.over, held.millis, held.comm()),
        (Over::Wall, 30_500, &b"b::test_of_four_"[..])
    );
    assert_eq!(prepare(Some((5, Over::Cpu)), &readings, &threads), Some(5));
    assert_eq!(
        (message::held().millis, message::held().comm()),
        (0, &b""[..])
    );

    prepare(Some((3, Over::Cpu)), &readings, &threads);
    let dir = scratch("report");
    let path = dir.join("out");
    let file = File::create(&path).expect("the output file is created");
    report(file.as_raw_fd(), Some("a::test_of_three"), true);
    report(file.as_raw_fd(), Some("a::test_of_three"), false);
    drop(file);
    assert_eq!(
        fs::read_to_string(&path).expect("the report file reads"),
        "sim-test-support watchdog: the test `a::test_of_three` passed its 300 ms of CPU: 320 ms\n\
         sim-test-support watchdog: the thread `a::test_of_thre` passed its 300 ms of CPU: 320 ms; it didn't answer \
         the watchdog's signal\n"
    );
    fs::remove_dir_all(&dir).expect("the scratch directory is removed");
}
