//! The `svd2regs` binary and `sim_svd::run`.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn binary_writes_the_stub_models_and_the_board_file() {
    let (models, board) = (out("cli_stub_models.rs"), out("cli_stub_board.rs"));
    let status = Command::new(env!("CARGO_BIN_EXE_svd2regs"))
        .args([
            "--stubs".to_owned(),
            fixture("stubs.svd"),
            fixture("stubs.toml"),
            models.clone(),
            board.clone(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        std::fs::read_to_string(&models).unwrap(),
        std::fs::read_to_string(fixture("stubs_models_v1.rs")).unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(&board).unwrap(),
        std::fs::read_to_string(fixture("stubs_board_v1.rs")).unwrap()
    );
}

#[test]
fn stubs_report_unreadable_files_invalid_documents_and_unwritable_outputs() {
    let args = |svd: &str, list: &str, models: &str| {
        [
            "--stubs".to_owned(),
            svd.to_owned(),
            list.to_owned(),
            models.to_owned(),
            out("cli_bad_board.rs"),
        ]
    };
    let (svd, list) = (fixture("stubs.svd"), fixture("stubs.toml"));
    let models = out("cli_bad_models.rs");
    let missing = fixture("missing.svd");
    let err = sim_svd::run(&args(&missing, &list, &models)).unwrap_err();
    assert!(
        err.to_string().starts_with(&format!("{missing}: ")),
        "{err}"
    );
    let err = sim_svd::run(&args(&svd, &missing, &models)).unwrap_err();
    assert!(
        err.to_string().starts_with(&format!("{missing}: ")),
        "{err}"
    );
    let err =
        sim_svd::run(&args(&blockless("cli_stubs_blockless.svd"), &list, &models)).unwrap_err();
    assert_eq!(
        err.to_string(),
        "DEMO0: a window needs exactly one addressBlock, at offset 0"
    );
    let err = sim_svd::run(&args(&svd, &list, "/")).unwrap_err();
    assert!(err.to_string().starts_with("/: "), "{err}");
}

/// `demo.svd` without its address blocks, written to `name`: no peripheral of it has a window.
#[expect(
    clippy::unwrap_used,
    reason = "test helper: a failed read or write of the fixture is a test failure"
)]
fn blockless(name: &str) -> String {
    let path = out(name);
    let svd = std::fs::read_to_string(fixture("demo.svd")).unwrap();
    let block = "<addressBlock><offset>0x0</offset><size>0x20</size><usage>registers</usage></addressBlock>";
    std::fs::write(&path, svd.replace(block, "")).unwrap();
    path
}

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn out(name: &str) -> String {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(name)
        .to_string_lossy()
        .into_owned()
}

#[test]
fn binary_writes_the_module() {
    let path = out("cli_demo.rs");
    let status = Command::new(env!("CARGO_BIN_EXE_svd2regs"))
        .args([
            fixture("demo.svd"),
            fixture("demo.overrides.toml"),
            path.clone(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
    let module = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        module,
        std::fs::read_to_string(fixture("demo_v1.rs")).unwrap()
    );
}

#[test]
fn binary_writes_the_window_map() {
    let path = out("cli_windows.rs");
    let status = Command::new(env!("CARGO_BIN_EXE_svd2regs"))
        .args(["--map".to_owned(), fixture("windows.svd"), path.clone()])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        std::fs::read_to_string(fixture("windows_v1.rs")).unwrap()
    );
}

#[test]
fn map_reports_unreadable_files_and_invalid_documents() {
    let args = |svd: &str| ["--map".to_owned(), svd.to_owned(), out("cli_bad.rs")];
    let missing = fixture("missing.svd");
    let err = sim_svd::run(&args(&missing)).unwrap_err();
    assert!(
        err.to_string().starts_with(&format!("{missing}: ")),
        "{err}"
    );
    let err = sim_svd::run(&args(&blockless("cli_map_blockless.svd"))).unwrap_err();
    assert_eq!(
        err.to_string(),
        "DEMO0: a window needs exactly one addressBlock, at offset 0"
    );
}

#[test]
fn binary_reports_errors() {
    let output = Command::new(env!("CARGO_BIN_EXE_svd2regs"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "svd2regs: usage: svd2regs <device.svd> <block.overrides.toml> <out.rs> | svd2regs --map <device.svd> <out.rs> | svd2regs --stubs <device.svd> <stubs.toml> <models.rs> <board.rs>\n"
    );
}

#[test]
fn run_reports_unreadable_and_unwritable_files() {
    let args = |a: &str, b: &str, c: &str| [a.to_owned(), b.to_owned(), c.to_owned()];
    let missing = fixture("missing.svd");
    let err = sim_svd::run(&args(&missing, "x", "y")).unwrap_err();
    assert!(
        err.to_string().starts_with(&format!("{missing}: ")),
        "{err}"
    );
    let err = sim_svd::run(&args(&fixture("demo.svd"), &missing, "y")).unwrap_err();
    assert!(
        err.to_string().starts_with(&format!("{missing}: ")),
        "{err}"
    );
    let err = sim_svd::run(&args("/", "x", "y")).unwrap_err();
    assert!(err.to_string().starts_with("/: "), "{err}");
    let err = sim_svd::run(&args(
        &fixture("demo.svd"),
        &fixture("demo.overrides.toml"),
        "/",
    ))
    .unwrap_err();
    assert!(err.to_string().starts_with("/: "), "{err}");
    let err = sim_svd::run(&args(&fixture("demo.svd"), &fixture("demo.svd"), "y")).unwrap_err();
    assert!(err.to_string().starts_with("overrides: "), "{err}");
}
