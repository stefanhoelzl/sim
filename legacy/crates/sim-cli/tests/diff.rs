//! `sim profile show <file> --diff <other>` (profiling.md "Command line and library"): the command line, and a diff
//! of two written profiles in which the memory figures are subtracted, not added.

use std::io;

use sim_cli::sim;
use sim_profile::{Frame, Profile, Stack};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| (*a).to_owned()).collect()
}

/// A written profile with `jit_ns` of guest time and `ram` bytes of guest memory.
fn file(jit_ns: i64, ram: u64) -> io::Result<Vec<u8>> {
    let mut p = Profile::new();
    let stack = Stack {
        frames: vec![Frame::at("guest:main", 0x0800_0000), Frame::named("jit")],
        labels: Vec::new(),
    };
    p.add(stack, &[jit_ns, 1, jit_ns, 0, 0, 0])
        .map_err(io::Error::other)?;
    p.add_memory("guest ram", None, ram)
        .map_err(io::Error::other)?;
    let mut bytes = Vec::new();
    p.write(&mut bytes)?;
    Ok(bytes)
}

/// The text with every run of blanks as one space.
fn squash(text: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.join("\n")
}

fn run(list: &[&str]) -> sim_cli::Output {
    let read = |name: &str| match name {
        "a.pb.gz" => file(2_000_000, 4096),
        "b.pb.gz" => file(3_000_000, 2048),
        _ => Err(io::Error::other("no such file")),
    };
    sim(&args(list), &read)
}

#[test]
fn diff_shows_the_second_file_against_the_first() {
    let out = run(&["profile", "show", "a.pb.gz", "--diff", "b.pb.gz"]);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert!(
        out.stdout
            .starts_with("sim profile diff  a.pb.gz -> b.pb.gz   (Δ = other - base)\n"),
        "{}",
        out.stdout
    );
    for expected in [
        "guest:main 2.0 3.0 +1.0 +50.0",
        "guest ram 4.0 2.0 -2.0 -50.0",
    ] {
        assert!(squash(&out.stdout).contains(expected), "{}", out.stdout);
    }
    assert_eq!(
        run(&[
            "profile",
            "show",
            "a.pb.gz",
            "--view=diff",
            "--diff=b.pb.gz"
        ]),
        out
    );
    assert_eq!(
        run(&[
            "profile", "show", "--view", "diff", "--diff", "b.pb.gz", "a.pb.gz"
        ]),
        out
    );
}

#[test]
fn a_diff_with_itself_shows_no_change() {
    let out = run(&["profile", "show", "a.pb.gz", "--diff", "a.pb.gz"]);
    assert_eq!(out.code, 0);
    assert!(squash(&out.stdout).contains("guest ram 4.0 4.0 0.0 0.0"));
}

#[test]
fn a_bad_diff_command_line_is_a_usage_error() {
    let usage = "usage: sim profile show <file> [--view <view>] [--diff <other>]\n";
    let failed = |list: &[&str]| {
        let out = run(list);
        assert_eq!((out.code, out.stdout.as_str()), (2, ""));
        out.stderr
    };
    assert_eq!(
        failed(&["profile", "show", "a.pb.gz", "--view", "diff"]),
        format!("sim: --view diff needs --diff <other>\n{usage}")
    );
    assert_eq!(
        failed(&[
            "profile", "show", "a.pb.gz", "--view", "mmio", "--diff", "b.pb.gz"
        ]),
        "sim: --diff shows the diff view, not 'mmio'\n"
    );
    for name in ["--viewer", "--diffs"] {
        assert_eq!(
            failed(&["profile", "show", "a.pb.gz", name]),
            format!("sim: unknown option {name}\n{usage}")
        );
    }
    assert_eq!(
        failed(&["profile", "show", "a.pb.gz", "--diff", "missing"]),
        "sim: missing: no such file\n"
    );
    assert_eq!(
        failed(&["profile", "show", "missing", "--diff", "a.pb.gz"]),
        "sim: missing: no such file\n"
    );
}
