//! The calibration check of the profiler's estimate (profiling.md "The estimate for generated code"): the
//! estimated share of each block of generated code (the measured JIT time split by entries times hot-path instructions) against
//! the share of the host instructions callgrind counted in that block's code, on S1 (`CoreMark`) and S3-timer.
//!
//! The reference run is this test binary again, under `valgrind --tool=callgrind --dump-instr=yes`: it profiles the
//! workload and writes the estimate per block start PC and the host address range of each live compiled block; the
//! callgrind file has the instructions executed per host address. Blocks stand for functions until the profile has
//! symbols. The estimate's shares are weight fractions, so the wall clock, which valgrind distorts, does not enter
//! them.
#![expect(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    reason = "test code: a failed unwrap is a test failure; the shares are percentages of counts far below 2^52"
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;

use sim_board_stm32u585::{Assembly, Bench, Board, CpuOnly};
use sim_loader::Image;
use sim_machine::{EngineConfig, Exit, Recorder};
use sim_semihost::MemConsole;
use sim_types::{Freq, SimDuration};

/// The largest difference between the estimated and the reference share of one of the top blocks, in percentage points.
const TOLERANCE_PP: f64 = 5.0;
/// How many of the blocks with the most reference instructions are compared.
const TOP: usize = 10;
/// The environment variable that makes a run of the test the profiled child: the file it writes.
const CHILD: &str = "SIM_CALIBRATION_OUT";

/// A workload of the speed check (`machine_perf_runner`): S1 on the CPU-only board at 160 MHz, S3-timer on the bench
/// board; compile-first, so that the blocks are compiled when they first run.
struct Workload {
    name: &'static str,
    board: fn() -> Board<MemConsole>,
    elf: &'static [u8],
    /// Simulated time of one slice, as the speed check runs it.
    slice: SimDuration,
    slices: u32,
}

/// The board of assembly `A` with the clocks of `clocks`, compiling first.
fn board<A: Assembly>(clocks: Option<(Freq, Freq)>) -> Board<MemConsole> {
    let jit = EngineConfig::compile_first();
    Board::with_recorder(
        A::describe(clocks).unwrap(),
        MemConsole::new(),
        jit,
        Recorder::full(),
    )
}

const S1: Workload = Workload {
    name: "s1_coremark",
    board: || {
        let hclk = Freq::hz(160_000_000).unwrap();
        board::<CpuOnly>(Some((hclk, Freq::new(160_000_000, 8).unwrap())))
    },
    elf: include_bytes!("firmware/s1-coremark-endless.elf"),
    slice: SimDuration::from_ps(250_000_000),
    slices: 40,
};
const S3: Workload = Workload {
    name: "s3_timer",
    board: || board::<Bench>(None),
    elf: include_bytes!("firmware/s3-timer-endless.elf"),
    slice: SimDuration::from_ps(1_000_000_000),
    slices: 20,
};

impl Workload {
    /// The profiled run: its board, the firmware's slices, and the calibration data it leaves in `out`.
    fn run(&self, out: &str) {
        let slice = self.slice;
        let mut board = (self.board)();
        board.load(&Image::from_elf(self.elf).unwrap()).unwrap();
        for _ in 0..self.slices {
            let exit = board.machine().run_for(slice).unwrap();
            assert!(matches!(exit, Exit::TimeReached), "{exit:?}");
        }
        let machine = board.machine();
        let profile = machine.profiler().collect();
        let mut text = String::new();
        for (stack, values) in profile.samples() {
            if let [guest, jit] = &stack.frames[..]
                && jit.name == "jit"
                && let Some(pc) = guest.address
            {
                writeln!(text, "est\t{pc:#x}\t{}", values[2]).unwrap();
            }
        }
        for r in machine.jit_code_ranges() {
            writeln!(text, "range\t{:#x}\t{:#x}\t{}", r.pc, r.address, r.bytes).unwrap();
        }
        std::fs::write(out, text).unwrap();
    }
}

/// A block of generated code of the profiled run.
struct Range {
    pc: u64,
    address: u64,
    bytes: u64,
}

/// What the profiled run wrote: the estimated nanoseconds per block start PC and the code ranges.
fn parse_calibration(text: &str) -> (BTreeMap<u64, f64>, Vec<Range>) {
    let (mut estimate, mut ranges) = (BTreeMap::new(), Vec::new());
    let hex = |s: &str| u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap();
    for line in text.lines() {
        let f: Vec<_> = line.split('\t').collect();
        match f[..] {
            ["est", pc, ns] => {
                *estimate.entry(hex(pc)).or_insert(0.0) += ns.parse::<f64>().unwrap();
            }
            ["range", pc, address, bytes] => ranges.push(Range {
                pc: hex(pc),
                address: hex(address),
                bytes: bytes.parse().unwrap(),
            }),
            _ => panic!("unknown calibration line {line:?}"),
        }
    }
    (estimate, ranges)
}

/// The self cost (instructions) per host instruction address of a callgrind file made with `--dump-instr=yes`. Cost
/// lines are `<instr> <line> <Ir>` with the subposition compression of the format (`0x..` absolute, `+n`/`-n` relative to
/// the previous line's, `*` the same); the line after a `calls=` line is the call's inclusive cost, not self cost.
fn parse_callgrind(text: &str) -> Vec<(u64, u64)> {
    let (mut positions, mut last) = (1, vec![0_u64; 1]);
    let (mut costs, mut after_call) = (Vec::new(), false);
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("positions:") {
            positions = p.split_whitespace().count();
            last = vec![0; positions];
        } else if line.starts_with("calls=") {
            after_call = true;
        } else if line.starts_with(|c: char| c.is_ascii_digit() || "+-*".contains(c)) {
            let tokens: Vec<_> = line.split_whitespace().collect();
            for (value, token) in last.iter_mut().zip(&tokens) {
                *value = match token.as_bytes()[0] {
                    b'*' => *value,
                    b'+' => *value + token[1..].parse::<u64>().unwrap(),
                    b'-' => *value - token[1..].parse::<u64>().unwrap(),
                    _ => match token.strip_prefix("0x") {
                        Some(h) => u64::from_str_radix(h, 16).unwrap(),
                        None => token.parse().unwrap(),
                    },
                };
            }
            if !std::mem::take(&mut after_call) {
                costs.push((last[0], tokens[positions].parse().unwrap()));
            }
        }
    }
    costs
}

/// The instructions callgrind counted in the code of each block start PC (a PC translated more than once adds up).
fn reference(costs: &[(u64, u64)], ranges: &[Range]) -> BTreeMap<u64, u64> {
    let mut sorted: Vec<_> = ranges.iter().collect();
    sorted.sort_by_key(|r| r.address);
    let mut by_pc = BTreeMap::new();
    for &(address, ir) in costs {
        let after = sorted.partition_point(|r| r.address <= address);
        if let Some(r) = after.checked_sub(1).map(|i| sorted[i])
            && address < r.address + r.bytes
        {
            *by_pc.entry(r.pc).or_insert(0) += ir;
        }
    }
    by_pc
}

/// Runs `workload` under callgrind and compares the shares of its top blocks.
fn calibrate(test: &str, workload: &Workload) {
    if let Ok(out) = std::env::var(CHILD) {
        workload.run(&out);
        return;
    }
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("profile_calibration");
    std::fs::create_dir_all(&dir).unwrap();
    let name = workload.name;
    let (tsv, callgrind) = (
        dir.join(format!("{name}.tsv")),
        dir.join(format!("{name}.cg")),
    );
    let run = Command::new("valgrind")
        .args(["--tool=callgrind", "--dump-instr=yes", "--quiet"])
        .arg(format!("--callgrind-out-file={}", callgrind.display()))
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, &tsv)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "{stderr}{}",
        String::from_utf8_lossy(&run.stdout)
    );
    let (estimate, ranges) = parse_calibration(&std::fs::read_to_string(&tsv).unwrap());
    let costs = parse_callgrind(&std::fs::read_to_string(&callgrind).unwrap());
    let reference = reference(&costs, &ranges);
    let (est_total, ref_total) = (
        estimate.values().sum::<f64>(),
        reference.values().sum::<u64>(),
    );
    assert!(
        est_total > 0.0 && ref_total > 0,
        "{name}: nothing estimated or counted"
    );
    let mut top: Vec<_> = reference.iter().collect();
    top.sort_by_key(|&(pc, ir)| (std::cmp::Reverse(*ir), *pc));
    let mut table = format!("{name}: block, reference %, estimate %, difference (pp)\n");
    let mut worst = 0.0_f64;
    for (&pc, &ir) in top.into_iter().take(TOP) {
        let reference_pp = 100.0 * ir as f64 / ref_total as f64;
        let estimate_pp = 100.0 * estimate.get(&pc).copied().unwrap_or(0.0) / est_total;
        worst = worst.max((estimate_pp - reference_pp).abs());
        writeln!(
            table,
            "  {pc:#010x} {reference_pp:6.2} {estimate_pp:6.2} {:+6.2}",
            estimate_pp - reference_pp
        )
        .unwrap();
    }
    std::fs::write(dir.join(format!("{name}.txt")), &table).unwrap();
    assert!(
        worst <= TOLERANCE_PP,
        "{name}: {worst:.2} pp > {TOLERANCE_PP} pp\n{table}"
    );
}

#[test]
fn the_callgrind_file_is_read_with_its_compressed_positions() {
    let text = "events: Ir\npositions: instr line\nfn=(1) 0x100\n0x100 0 5\n+4 * 3\n*  * 2\ncalls=1 0x200\n+4 * 99\n-8 7 4\n";
    // 0x100: 5; 0x104: 3; 0x104: 2; the call's cost line (0x108) is skipped; 0x100: 4.
    assert_eq!(
        parse_callgrind(text),
        [(0x100, 5), (0x104, 3), (0x104, 2), (0x100, 4)]
    );
}

#[test]
fn the_instructions_of_a_block_are_the_costs_inside_its_ranges() {
    let text = "est\t0x8000100\t30\nest\t0x8000100\t10\nrange\t0x8000100\t0x1000\t16\nrange\t0x8000100\t0x2000\t16\nrange\t0x8000200\t0x1010\t16\n";
    let (estimate, ranges) = parse_calibration(text);
    assert_eq!(estimate, BTreeMap::from([(0x0800_0100, 40.0)]));
    let costs = [
        (0x1000, 1),
        (0x100f, 2),
        (0x1010, 4),
        (0x101f, 8),
        (0x1020, 16),
        (0x2008, 32),
        (0xfff, 64),
    ];
    // 0x1020 is past the second range and 0xfff before the first.
    assert_eq!(
        reference(&costs, &ranges),
        BTreeMap::from([(0x0800_0100, 1 + 2 + 32), (0x0800_0200, 4 + 8)])
    );
}

#[test]
fn the_estimated_shares_of_coremark_follow_the_instructions_of_its_blocks() {
    calibrate(
        "the_estimated_shares_of_coremark_follow_the_instructions_of_its_blocks",
        &S1,
    );
}

#[test]
fn the_estimated_shares_of_the_timer_firmware_follow_the_instructions_of_its_blocks() {
    calibrate(
        "the_estimated_shares_of_the_timer_firmware_follow_the_instructions_of_its_blocks",
        &S3,
    );
}
