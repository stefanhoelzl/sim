//! `--profile` and `--profile-views` of the board binaries (profiling.md "Command line and library"): the profile of a
//! run, written when the run ends or is interrupted.

use std::path::PathBuf;
use std::process::Command;

use sha2::{Digest, Sha256};
use sim_board_stm32u585::{CpuOnly, Interrupt, Outcome, cli, cli_signaled, cli_until};
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph, Sym};
use sim_profile::Profile;

const FLASH: u32 = 0x0800_0000;

// movs r0,#4 (SYS_WRITE0); adr r1,msg; bkpt 0xab; movs r0,#0x18 (SYS_EXIT); ldr r1,=0x20026; bkpt 0xab;
// msg: .asciz "ok\n"; literal pool
const OK_PROG: &[u8] = &[
    0x04, 0x20, 0x02, 0xa1, 0xab, 0xbe, 0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, b'o', b'k', b'\n',
    0x00, 0x26, 0x00, 0x02, 0x00,
];
// ldr r2,=200000; 1: subs r2,#1; bne 1b (200 ms at 4 MHz: two run slices);
// movs r0,#0x18; ldr r1,=0x20026; bkpt 0xab; literal pool
const SLOW_PROG: &[u8] = &[
    0x02, 0x4a, 0x01, 0x3a, 0xfd, 0xd1, 0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, 0x40, 0x0d, 0x03, 0x00,
    0x26, 0x00, 0x02, 0x00,
];

/// An ELF with the vector table and `prog` at `0x0800_0010`, which the symbol `start` names (a Thumb function).
/// Its one segment is `0x40` bytes of memory, more than the file holds.
fn elf(prog: &[u8]) -> Vec<u8> {
    elf_with(prog, None)
}

/// [`elf`], with a GNU build-id note of the descriptor `build_id` if given.
fn elf_with(prog: &[u8], build_id: Option<&[u8]>) -> Vec<u8> {
    let entry = FLASH + 0x10 + 1;
    let mut flash: Vec<u8> = [0x200C_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    flash.extend_from_slice(prog);
    let size = u32::try_from(prog.len()).unwrap_or(u32::MAX);
    let mut b = ElfBuilder::new(EM_ARM);
    b.phs = vec![Ph::load(FLASH, FLASH, &flash, 0x40)];
    b.phs.extend(build_id.map(note));
    b.syms = vec![Sym::new("start", entry, size, 0x12, 1)];
    b.build()
}

/// A `PT_NOTE` segment with the GNU build-id note `desc`.
fn note(desc: &[u8]) -> Ph {
    const PT_NOTE: u32 = 4;
    const NT_GNU_BUILD_ID: u32 = 3;
    let word = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
    let mut data = [word(4), word(desc.len()), NT_GNU_BUILD_ID.to_le_bytes()].concat();
    data.extend_from_slice(b"GNU\0");
    data.extend_from_slice(desc);
    data.resize(data.len().next_multiple_of(4), 0);
    let mut ph = Ph::load(0, 0, &data, 0);
    ph.p_type = PT_NOTE;
    ph
}

fn file(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name)
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| (*a).to_owned()).collect()
}

fn run(args: &[String], ready: &dyn Fn(&Interrupt), prog: &[u8]) -> Outcome {
    run_elf(args, ready, &elf(prog))
}

fn run_elf(args: &[String], ready: &dyn Fn(&Interrupt), file: &[u8]) -> Outcome {
    cli_until::<CpuOnly>(args, &|_| Ok(file.to_vec()), ready)
}

fn stderr(o: &Outcome) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn engine_calls(p: &Profile, counter: &str) -> Option<i64> {
    let (_, v) = p.samples().find(|(s, _)| {
        let names: Vec<_> = s.frames.iter().map(|f| f.name.as_str()).collect();
        names == ["framework", "engine", counter]
    })?;
    Some(v[1])
}

#[test]
fn a_profiled_run_writes_the_profile_with_its_context_and_engine_counters() {
    let path = file("profile_ok.pb.gz");
    let flag = format!("--profile={}", path.display());
    let o = run(&args(&[&flag, "fw.elf"]), &|_| (), OK_PROG);
    assert_eq!(
        (o.code, o.stdout.as_slice(), stderr(&o).as_str()),
        (0, b"ok\n".as_slice(), "")
    );
    let p = Profile::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(p.mapping.file, "fw.elf");
    assert!(p.context("commit").is_some_and(|c| !c.is_empty()));
    assert_eq!(p.context("engine"), Some("production"));
    assert!(engine_calls(&p, "blocks") > Some(0));
}

#[test]
fn the_mapping_is_the_loaded_segment_and_the_build_id_a_hash_of_the_file_without_a_note() {
    let path = file("profile_mapping.pb.gz");
    let flag = format!("--profile={}", path.display());
    let list = args(&[&flag, "fw.elf"]);
    let o = run_elf(&list, &|_| (), &elf(OK_PROG));
    assert_eq!(o.code, 0);
    let p = Profile::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        (p.mapping.start, p.mapping.limit),
        (0x0800_0000, 0x0800_0040),
        "the segment, not the function symbols"
    );
    let digest = Sha256::digest(elf(OK_PROG));
    let id = &p.mapping.build_id;
    let bytes = (0..id.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&id[i..i + 2], 16));
    assert_eq!(bytes.collect::<Result<Vec<_>, _>>(), Ok(digest.to_vec()));
}

#[test]
fn a_gnu_build_id_note_is_the_build_id_in_hex() {
    let path = file("profile_build_id.pb.gz");
    let flag = format!("--profile={}", path.display());
    let list = args(&[&flag, "fw.elf"]);
    let with_note = elf_with(OK_PROG, Some(&[0xde, 0xad, 0x00, 0x0f, 0xb1]));
    assert_eq!(run_elf(&list, &|_| (), &with_note).code, 0);
    let p = Profile::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(p.mapping.build_id, "dead000fb1");
}

#[test]
fn views_are_printed_to_stderr_after_the_run() {
    let flag = format!("--profile={}", file("profile_views.pb.gz").display());
    let o = run(
        &args(&[&flag, "--profile-views=summary,summary", "fw.elf"]),
        &|_| (),
        OK_PROG,
    );
    let text = stderr(&o);
    assert_eq!(text.matches("sim profile  ").count(), 2, "{text}");
    assert!(text.contains("real-time factor"), "{text}");
}

#[test]
fn an_interrupted_run_ends_at_its_stop_granule_with_the_profile_written_and_status_130() {
    let path = file("profile_interrupted.pb.gz");
    let flag = format!("--profile={}", path.display());
    let o = run(
        &args(&[&flag, "fw.elf"]),
        &|i| {
            i.raise();
        },
        SLOW_PROG,
    );
    assert_eq!(o.code, 130);
    let p = Profile::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        p.context("emulated-ns"),
        Some("1000000"),
        "one 1 ms stop granule"
    );
}

#[test]
fn profile_options_are_checked() {
    let check = |list: &[&str]| {
        let o = cli::<CpuOnly, _>(&args(list), |_| Ok::<_, String>(elf(OK_PROG)));
        (o.code, stderr(&o))
    };
    assert_eq!(
        check(&["--profile-views=summary", "fw.elf"]),
        (
            2,
            "u585-cpu-only: --profile-views= needs --profile=<file>\n".to_owned()
        )
    );
    assert_eq!(
        check(&["--profile=x", "--profile-views=hotspots", "fw.elf"]),
        (
            2,
            "u585-cpu-only: --profile-views=hotspots: unknown view (known: summary, mmio, models, irq, memory)\n"
                .to_owned()
        )
    );
    let (code, text) = check(&["--profile=/no/such/dir/p.pb.gz", "fw.elf"]);
    assert_eq!(code, 2);
    assert!(
        text.starts_with("u585-cpu-only: /no/such/dir/p.pb.gz: "),
        "{text}"
    );
}

#[test]
fn only_a_profile_run_installs_the_signal_handler_and_only_once_per_process() {
    let run = |list: &[&str]| {
        let read = |_: &str| Ok(elf(OK_PROG));
        cli_signaled::<CpuOnly>(&args(list), &read)
    };
    let profile = format!("--profile={}", file("profile_signaled.pb.gz").display());
    assert_eq!(run(&["fw.elf"]).code, 0, "no handler without --profile");
    assert_eq!(run(&[&profile, "fw.elf"]).code, 0);
    let again = run(&[&profile, "fw.elf"]);
    assert_eq!(again.code, 2);
    assert!(
        stderr(&again).starts_with("u585-cpu-only: cannot handle Ctrl-C: "),
        "{}",
        stderr(&again)
    );
}

#[test]
fn the_binary_installs_the_signal_handler_and_writes_the_profile() {
    let (elf_path, profile) = (file("profile_bin.elf"), file("profile_bin.pb.gz"));
    std::fs::write(&elf_path, elf(OK_PROG)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_u585-cpu-only"))
        .arg(format!("--profile={}", profile.display()))
        .arg(&elf_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(Profile::read(&std::fs::read(&profile).unwrap()).is_ok());
    let missing = Command::new(env!("CARGO_BIN_EXE_u585-cpu-only"))
        .arg(file("no_such_firmware.elf"))
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
}
