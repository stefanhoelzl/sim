//! The `load-elf` binary end to end.

use std::process::{Command, Stdio};

use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

fn load_elf(args: &[&std::path::Path], stdout: Stdio) -> std::io::Result<std::process::Output> {
    Command::new(env!("CARGO_BIN_EXE_load-elf"))
        .args(args)
        .stdout(stdout)
        .output()
}

#[test]
fn loads_files_and_reports_one_line_each() {
    let dir = std::env::temp_dir().join(format!("load-elf-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ok.elf");
    let mut elf = ElfBuilder::new(EM_ARM);
    elf.entry = 0x0800_0001;
    elf.phs = vec![Ph::load(0x0800_0000, 0x0800_0000, &[0; 8], 8)];
    std::fs::write(&path, elf.build()).unwrap();
    let ok = load_elf(&[&path], Stdio::piped()).unwrap();
    let missing = load_elf(&[&dir.join("missing.elf")], Stdio::piped()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(ok.status.code(), Some(0));
    let line = String::from_utf8(ok.stdout).unwrap();
    let image =
        r#""image":{"entry":134217729,"segments":[{"paddr":134217728,"filesz":8,"size":8}]}}"#;
    assert!(line.ends_with(&format!("{image}\n")), "{line}");
    assert_eq!(missing.status.code(), Some(1));
}

#[test]
fn a_failing_stdout_is_an_error() {
    // /dev/full: every write fails with ENOSPC.
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let out = load_elf(&[std::path::Path::new("missing.elf")], full.into()).unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("load-elf: "));
}
