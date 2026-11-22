//! Runner and CLI tests with hand-assembled Thumb programs (arm-none-eabi-as 15.2, bytes below with source).

use oracle_unicorn::runner::{self, Options, RunError};
use sim_loader::Image;
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

// GPIO BSRR write + ODR read, USART ISR read, TDR 'A', CR1 write/read, SYS_WRITE0 "ok\n", SYS_EXIT(success).
//   ldr r2,=0x42020018; movs r3,#0x20; str r3,[r2]; ldr.w r3,[r2,#-4]; ldr r4,=0x40013800; ldr r5,[r4,#0x1c]
//   movs r6,#0x41; str r6,[r4,#0x28]; str r6,[r4]; ldr r6,[r4]; movs r0,#4; adr r1,msg; bkpt 0xab
//   movs r0,#0x18; ldr r1,=0x20026; bkpt 0xab; b .; msg: .asciz "ok\n"; literal pool
const OK_PROG: &[u8] = &[
    0x09, 0x4a, 0x20, 0x23, 0x13, 0x60, 0x52, 0xf8, 0x04, 0x3c, 0x08, 0x4c, 0xe5, 0x69, 0x41, 0x26,
    0xa6, 0x62, 0x26, 0x60, 0x26, 0x68, 0x04, 0x20, 0x02, 0xa1, 0xab, 0xbe, 0x18, 0x20, 0x04, 0x49,
    0xab, 0xbe, 0xfe, 0xe7, 0x6f, 0x6b, 0x0a, 0x00, 0x18, 0x00, 0x02, 0x42, 0x00, 0x38, 0x01, 0x40,
    0x26, 0x00, 0x02, 0x00,
];
// movs r0,#0x18; ldr r1,=0x20023 (ADP_Stopped_RunTimeErrorUnknown); bkpt 0xab
const FAIL_PROG: &[u8] = &[
    0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, 0x00, 0x00, 0x23, 0x00, 0x02, 0x00,
];
// movs r0,#0xff (reserved operation number, not supported); bkpt 0xab
const UNSUPPORTED_PROG: &[u8] = &[0xff, 0x20, 0xab, 0xbe];
// bkpt 0x01 (a breakpoint that is not a semihosting call)
const BKPT1_PROG: &[u8] = &[0x01, 0xbe];
// udf #0 (Unicorn stops with INSN_INVALID without calling the exception hook)
const UDF_PROG: &[u8] = &[0x00, 0xde];
// ldr r0,=0x60000000 (mov.w); ldr r1,[r0]
const UNMAPPED_PROG: &[u8] = &[0x4f, 0xf0, 0xc0, 0x40, 0x01, 0x68];
// movs r0,#1; bx r0 (to unmapped address 0: prefetch abort, reported to the exception hook)
const NO_EXIT_PROG: &[u8] = &[0x01, 0x20, 0x00, 0x47];
// movs r0,#4 (SYS_WRITE0); mov.w r1,#0x60000000; bkpt 0xab
const BAD_POINTER_PROG: &[u8] = &[0x04, 0x20, 0x4f, 0xf0, 0xc0, 0x41, 0xab, 0xbe];

// movs r3,#100; 1: subs r3,#1; bne 1b; movs r0,#0x30 (SYS_ELAPSED); mov.w r1,#0x20000000; bkpt 0xab
// movs r0,#3 (SYS_WRITEC of the low tick byte at r1); bkpt 0xab; movs r0,#0x18; ldr r1,=0x20026; bkpt 0xab
const ELAPSED_PROG: &[u8] = &[
    0x64, 0x23, 0x01, 0x3b, 0xfd, 0xd1, 0x30, 0x20, 0x4f, 0xf0, 0x00, 0x51, 0xab, 0xbe, 0x03, 0x20,
    0xab, 0xbe, 0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, 0xfe, 0xe7, 0x00, 0x00, 0x26, 0x00, 0x02, 0x00,
];
// movs r0,#0x30 (SYS_ELAPSED); mov.w r1,#0x60000000 (unmapped result block); bkpt 0xab
const BAD_WRITE_PROG: &[u8] = &[0x30, 0x20, 0x4f, 0xf0, 0xc0, 0x41, 0xab, 0xbe];

const CODE: u32 = runner::FLASH_BASE + 0x40;

/// An Arm executable with one `PT_LOAD` segment per `(paddr, memsz, data)` (LMA = VMA), entry at CODE.
fn build_elf(segments: &[(u32, u32, &[u8])]) -> Vec<u8> {
    let mut elf = ElfBuilder::new(EM_ARM);
    elf.entry = CODE | 1;
    elf.phs = segments
        .iter()
        .map(|&(paddr, memsz, data)| Ph::load(paddr, paddr, data, memsz))
        .collect();
    elf.build()
}

/// Flash image: initial SP, reset vector -> CODE, program at CODE; plus an SRAM bss segment.
fn elf_bytes(prog: &[u8]) -> Vec<u8> {
    let mut flash = vec![0u8; 0x40];
    flash[..4].copy_from_slice(&(runner::RAM_BASE + 0x1000).to_le_bytes());
    flash[4..8].copy_from_slice(&(CODE | 1).to_le_bytes());
    flash.extend_from_slice(prog);
    build_elf(&[
        (
            runner::FLASH_BASE,
            u32::try_from(flash.len()).unwrap_or(u32::MAX),
            &flash,
        ),
        (runner::RAM_BASE, 64, &[]),
    ])
}

fn image(prog: &[u8]) -> Image {
    Image::from_elf(&elf_bytes(prog)).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn mmio_hooks_semihosting_output_and_success() {
    let out = runner::run(&image(OK_PROG), Options::default()).unwrap();
    assert!(out.ok);
    assert_eq!(out.output, b"ok\nA");
    assert_eq!(out.instructions, None);
}

#[test]
fn counts_instructions() {
    let out = runner::run(
        &image(OK_PROG),
        Options {
            count_instructions: true,
        },
    )
    .unwrap();
    assert_eq!(out.instructions, Some(16));
}

#[test]
fn semihosting_time_is_the_instruction_count() {
    let run =
        |count_instructions| runner::run(&image(ELAPSED_PROG), Options { count_instructions });
    // No time base without counting: the time operation stops the run.
    assert!(
        matches!(run(false), Err(RunError::Guest(m)) if m.contains("semihosting operation 0x30 at pc 0x0800004c: no guest time without --count-instructions"))
    );
    // 204 instructions up to and including the first BKPT at 250 ns each = 51 ticks of 1 us.
    let counted = run(true).unwrap();
    assert_eq!(counted.output, [51]);
}

#[test]
fn failure_exit_is_reported_as_not_ok() {
    let out = runner::run(&image(FAIL_PROG), Options::default()).unwrap();
    assert!(!out.ok);
}

#[test]
fn guest_errors() {
    let err = |p| runner::run(&image(p), Options::default()).unwrap_err();
    assert!(
        matches!(err(UNSUPPORTED_PROG), RunError::Guest(m) if m.contains("semihosting operation 0xff is not supported"))
    );
    assert!(matches!(err(BKPT1_PROG), RunError::Guest(m) if m.contains("instruction 0xbe01")));
}

#[test]
fn semihosting_memory_faults_are_guest_errors() {
    // Counting: SYS_ELAPSED (BAD_WRITE_PROG) needs the time base.
    let err = |p| {
        runner::run(
            &image(p),
            Options {
                count_instructions: true,
            },
        )
        .unwrap_err()
    };
    assert!(
        matches!(err(BAD_POINTER_PROG), RunError::Guest(m) if m.contains("guest memory fault at 0x60000000"))
    );
    assert!(
        matches!(err(BAD_WRITE_PROG), RunError::Guest(m) if m.contains("guest memory fault at 0x60000000"))
    );
}

#[test]
fn a_guest_without_exit_stops_at_its_first_exception() {
    assert_eq!(
        runner::run(&image(NO_EXIT_PROG), Options::default()),
        Err(RunError::Guest(
            "exception 3 at pc 0x00000000 (instruction 0x0000)".into()
        ))
    );
}

#[test]
fn unicorn_errors() {
    let err = |p| runner::run(&image(p), Options::default()).unwrap_err();
    assert!(
        matches!(err(UDF_PROG), RunError::Unicorn { err, pc: 0x0800_0040 } if err.contains("INSN_INVALID"))
    );
    assert!(
        matches!(err(UNMAPPED_PROG), RunError::Unicorn { err, .. } if err.contains("READ_UNMAPPED"))
    );
}

#[test]
fn segment_outside_memory_is_a_setup_error() {
    let img = Image::from_elf(&build_elf(&[(0x6000_0000, 4, &[0; 4])])).unwrap();
    assert!(matches!(
        runner::run(&img, Options::default()),
        Err(RunError::Setup(_))
    ));
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn cli_paths() {
    let files = |p: &str| match p {
        "ok.elf" => Ok(elf_bytes(OK_PROG)),
        "fail.elf" => Ok(elf_bytes(FAIL_PROG)),
        "garbage.elf" => Ok(b"garbage".to_vec()),
        _ => Err("no such file"),
    };
    assert_eq!(oracle_unicorn::cli(&args(&[]), files).0, 2);
    assert_eq!(oracle_unicorn::cli(&args(&["a", "b"]), files).0, 2);
    assert_eq!(
        oracle_unicorn::cli(&args(&["ok.elf"]), files),
        (0, b"ok\nA".to_vec(), String::new())
    );
    assert_eq!(
        oracle_unicorn::cli(&args(&["--count-instructions", "ok.elf"]), files).2,
        "instructions=16\n"
    );
    assert_eq!(oracle_unicorn::cli(&args(&["fail.elf"]), files).0, 1);
    let (code, _, err) = oracle_unicorn::cli(&args(&["missing.elf"]), files);
    assert_eq!(
        (code, err.as_str()),
        (2, "bench-unicorn: missing.elf: no such file\n")
    );
    assert!(
        oracle_unicorn::cli(&args(&["garbage.elf"]), files)
            .2
            .contains("malformed ELF32 file")
    );
    assert!(
        oracle_unicorn::cli(&args(&["fail.elf"]), |_| Ok::<_, String>(elf_bytes(
            BKPT1_PROG
        )))
        .2
        .contains("exception")
    );
}

#[test]
fn binary_runs_an_elf_file() {
    let dir = std::env::temp_dir().join(format!("bench-unicorn-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ok.elf");
    std::fs::write(&path, elf_bytes(OK_PROG)).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_bench-unicorn"))
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"ok\nA");
}
