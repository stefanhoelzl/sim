//! Compile-time rule (`usb_identity::BUILD_ID`): a build ID of `MAX_BUILD_ID` bytes builds `fw-core`, and one byte
//! more fails its build. Each case checks `fw-core` with its `FW_BUILD_ID`, in a target directory under the test's
//! temporary directory, so the outer build stays as it is.

use fw_protocol::MAX_BUILD_ID;
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::Duration;

/// How often the test looks whether the check ended.
const POLL: Duration = Duration::from_millis(100);

/// The polls before the test ends a check: 150 s, below the gate's wall bound of 180 s on a compile binary; the first
/// check builds the dependencies.
const POLLS: u32 = 1_500;

/// The exit status and the output of `cargo check` of `fw-core` with the build ID `id`, logged to `name`.log, or
/// `None` if it ran past `POLLS`; both cases share one target directory, which cargo locks while a check runs.
fn check(name: &str, id: &str) -> io::Result<Option<(ExitStatus, String)>> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("build-id");
    fs::create_dir_all(&dir)?;
    let log = dir.join(format!("{name}.log"));
    let mut child = Command::new(env!("CARGO"))
        .args(["check", "--offline", "--locked", "--lib", "--manifest-path"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .env("CARGO_TARGET_DIR", &dir)
        .env("FW_BUILD_ID", id)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&log)?)
        .spawn()?;
    for _ in 0..POLLS {
        if let Some(status) = child.try_wait()? {
            return Ok(Some((status, fs::read_to_string(&log)?)));
        }
        sleep(POLL);
    }
    child.kill()?;
    child.wait()?;
    Ok(None)
}

#[test]
fn a_build_id_of_max_build_id_bytes_builds() {
    let (status, output) = check("longest", &"0".repeat(MAX_BUILD_ID))
        .expect("the check of the longest build ID runs")
        .expect("the check ended in time");
    assert!(status.success(), "{output}");
}

#[test]
fn a_build_id_one_byte_longer_fails_the_build() {
    let (status, output) = check("too-long", &"0".repeat(MAX_BUILD_ID + 1))
        .expect("the check of the too-long build ID runs")
        .expect("the check ended in time");
    assert!(!status.success());
    assert!(
        output.contains("FW_BUILD_ID is longer than MAX_BUILD_ID"),
        "{output}"
    );
}
