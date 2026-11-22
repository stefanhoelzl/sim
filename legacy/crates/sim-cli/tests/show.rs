//! `sim profile show` (profiling.md "Command line and library"): the summary view against golden text, the command
//! line, and the binary.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use sim_cli::{Output, sim};
use sim_profile::{
    Aggregate, Calibration, Counter, Frame, Label, LabelValue, Mapping, Names, Profile,
    ProfileError, Stack, Values,
};

/// A profile written by Go's `runtime/pprof` (sources/manifest.toml): not a simulator's.
fn go_cpu() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim-profile/testdata/go-sample.cpu.pb.gz")
}

fn golden(name: &str) -> std::io::Result<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/profile");
    std::fs::read_to_string(path.join(name))
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| (*a).to_owned()).collect()
}

/// A simulator's profile with fixed values, one stack per row of the summary's table.
fn simulator_profile() -> Result<Profile, ProfileError> {
    let mut p = Profile::new();
    p.mapping = Mapping {
        file: "s3_timer.elf".into(),
        build_id: "3f9c1e".into(),
        start: 0x0800_0000,
        limit: 0x0800_9608,
    };
    let context = [
        ("sim-version", "0.4.0"),
        ("commit", "a6a812c"),
        ("host-cpu", "AMD Ryzen 7 7840U"),
        ("cores", "16"),
        ("engine", "production"),
        ("models", "0:core,1:soc.usart1,2:soc.tim2"),
        ("emulated-ns", "2000000000"),
        ("idle-ns", "5800000"),
        ("overhead-ns", "12700000"),
    ];
    for (key, value) in context {
        p.set_context(key, value);
    }
    p.time_nanos = 1_761_609_600_000_000_000;
    p.duration_nanos = 412_000_000;
    for (stack, ns) in time_samples() {
        p.add(stack, &[ns, 1, 0, 0, 0, 0])?;
    }
    let mut counters = Aggregate::default();
    for (counter, calls) in [
        (Counter::Blocks, 21_400_000),
        (Counter::Interpreted, 310_000),
        (Counter::Translations, 1_912),
        (Counter::Flushes, 1),
    ] {
        let values = Values {
            calls,
            ..Values::default()
        };
        counters.add(counter.key(), values);
    }
    p.merge(&counters.to_profile(Calibration::measured(1, 1), &Unnamed))?;
    Ok(p)
}

/// The names of a profile without models (the counters' keys name none).
struct Unnamed;

impl Names for Unnamed {
    fn slot(&self, _: u16) -> String {
        String::new()
    }
    fn register(&self, _: u16, _: u16) -> String {
        String::new()
    }
    fn output(&self, _: u16, _: u16) -> String {
        String::new()
    }
}

/// One stack per row of the table, with its host time in ns.
fn time_samples() -> [(Stack, i64); 10] {
    let stack = |root: Frame, frames: &[&str]| {
        let mut all = vec![root];
        all.extend(frames.iter().copied().map(Frame::named));
        Stack {
            frames: all,
            labels: Vec::new(),
        }
    };
    let guest = |function: &str, pc, frames: &[&str]| {
        stack(Frame::at(format!("guest:{function}"), pc), frames)
    };
    let time = |frames: &[&str]| stack(Frame::named("guest:(time)"), frames);
    let mut irq = guest("TIM2_IRQHandler", 0x0800_0200, &["nvic", "entry"]);
    irq.labels.push(Label {
        key: "exception".into(),
        value: LabelValue::Num(61),
    });
    [
        (guest("main_loop", 0x0800_0400, &["jit"]), 196_900_000),
        (guest("main_loop", 0x0800_0400, &["interp"]), 9_300_000),
        (guest("main_loop", 0x0800_0400, &["helper"]), 4_800_000),
        (guest("SystemInit", 0x0800_0100, &["translate"]), 12_000_000),
        (guest("uart_send", 0x0800_03a8, &["mmio"]), 61_200_000),
        (
            guest("uart_send", 0x0800_03a8, &["mmio", "model:soc.usart1::#0"]),
            70_400_000,
        ),
        (time(&["timers"]), 18_100_000),
        (irq, 23_600_000),
        (time(&["reconcile"]), 9_900_000),
        (stack(Frame::named("idle"), &[]), 5_800_000),
    ]
}

fn show(options: &[&str], file: &[u8]) -> Output {
    let mut list = vec!["profile", "show", "out.pb.gz"];
    list.extend_from_slice(options);
    sim(&args(&list), &|_| Ok(file.to_vec()))
}

#[test]
fn the_summary_of_a_simulator_profile_matches_its_golden_text() {
    let mut bytes = Vec::new();
    simulator_profile().unwrap().write(&mut bytes).unwrap();
    let out = show(&[], &bytes);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert_eq!(out.stdout, golden("summary.txt").unwrap());
    assert_eq!(show(&["--view", "summary"], &bytes), out);
    assert_eq!(show(&["--view=summary"], &bytes), out);
}

#[test]
fn the_summary_of_a_profile_of_another_writer_matches_its_golden_text() {
    let bytes = std::fs::read(go_cpu()).unwrap();
    let out = show(&[], &bytes);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert_eq!(out.stdout, golden("go_cpu_summary.txt").unwrap());
}

#[test]
fn a_bad_command_line_or_file_is_a_usage_or_read_error() {
    const USAGE: &str = "usage: sim profile show <file> [--view <view>] [--diff <other>]\n";
    let run = |list: &[&str]| sim(&args(list), &|_| Err(io::Error::other("no such file")));
    for list in [
        &[][..],
        &["profile"],
        &["run", "show", "x"],
        &["profile", "show"],
        &["profile", "show", "a", "b"],
    ] {
        assert_eq!(
            run(list),
            Output {
                code: 2,
                stdout: String::new(),
                stderr: USAGE.into()
            }
        );
    }
    assert_eq!(
        run(&["profile", "show", "x", "--top=3"]).stderr,
        format!("sim: unknown option --top=3\n{USAGE}")
    );
    let unknown =
        "sim: unknown view 'hotspots' (known: summary, mmio, models, irq, memory, diff)\n";
    assert_eq!(
        run(&["profile", "show", "x", "--view", "hotspots"]).stderr,
        unknown
    );
    assert_eq!(
        run(&["profile", "show", "x", "--view"])
            .stderr
            .lines()
            .next(),
        Some("sim: unknown view '' (known: summary, mmio, models, irq, memory, diff)")
    );
    assert_eq!(
        run(&["profile", "show", "x"]).stderr,
        "sim: x: no such file\n"
    );
    let garbage = sim(&args(&["profile", "show", "x"]), &|_| {
        Ok(b"not pprof".to_vec())
    });
    assert_eq!(garbage.code, 2);
    assert!(garbage.stderr.starts_with("sim: x: "), "{}", garbage.stderr);
}

#[test]
fn the_binary_shows_a_file() {
    let out = Command::new(env!("CARGO_BIN_EXE_sim"))
        .args(["profile", "show"])
        .arg(go_cpu())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("sim profile  "), "{stdout}");
    let usage = Command::new(env!("CARGO_BIN_EXE_sim")).output().unwrap();
    assert_eq!(usage.status.code(), Some(2));
}

#[test]
fn d89a_the_binary_prints_the_help() {
    let out = Command::new(env!("CARGO_BIN_EXE_sim"))
        .arg("--help")
        .output()
        .unwrap();
    let want = show(&["--help"], &[]);
    let got = (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        out.stderr,
    );
    assert_eq!(got, (Some(0), want.stdout, Vec::new()));
    assert_eq!((want.code, want.stderr), (0, String::new()));
}
