//! The file a board binary's `--profile` writes, read back from disk and shown by `sim profile show`
//! (profiling.md "Command line and library"): the two halves of the command line meet in the pprof file.

use std::path::Path;

use sim_board_stm32u585::{CpuOnly, cli_until};
use sim_cli::sim;
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

const FLASH: u32 = 0x0800_0000;

// movs r0,#4 (SYS_WRITE0); adr r1,msg; bkpt 0xab; movs r0,#0x18 (SYS_EXIT); ldr r1,=0x20026; bkpt 0xab;
// msg: .asciz "ok\n"; literal pool
const PROG: &[u8] = &[
    0x04, 0x20, 0x02, 0xa1, 0xab, 0xbe, 0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, b'o', b'k', b'\n',
    0x00, 0x26, 0x00, 0x02, 0x00,
];

/// An ELF with a vector table and `PROG` in one segment of 64 bytes of memory.
fn elf() -> Vec<u8> {
    let entry = FLASH + 0x10 + 1;
    let mut flash: Vec<u8> = [0x200C_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    flash.extend_from_slice(PROG);
    let mut b = ElfBuilder::new(EM_ARM);
    b.phs = vec![Ph::load(FLASH, FLASH, &flash, 0x40)];
    b.build()
}

#[test]
fn sim_profile_show_renders_the_file_a_profiled_run_wrote() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("profile_run.pb.gz");
    let file = path.display().to_string();
    let run = [format!("--profile={file}"), "fw.elf".to_owned()];
    let o = cli_until::<CpuOnly>(&run, &|_| Ok(elf()), &|_| ());
    assert_eq!((o.code, o.stdout.as_slice()), (0, b"ok\n".as_slice()));
    let show = ["profile", "show", &file].map(str::to_owned);
    let shown = sim(&show, &|p| std::fs::read(p));
    assert_eq!((shown.code, shown.stderr.as_str()), (0, ""));
    let lines: Vec<_> = shown.stdout.lines().collect();
    assert!(lines[0].starts_with(&format!("sim profile  {file}   sim ")));
    let firmware = lines[1].strip_prefix("firmware fw.elf (64 B, build-id ");
    let (id, rest) = firmware.and_then(|l| l.split_once(')')).unwrap_or_default();
    assert!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "{id}"
    );
    assert!(rest.ends_with("engine production"), "{rest}");
    assert!(lines[2].starts_with("emulated "), "{}", lines[2]);
    assert!(shown.stdout.contains("\nhost time, main thread"));
    assert!(shown.stdout.contains("\nengine  blocks "));
}
