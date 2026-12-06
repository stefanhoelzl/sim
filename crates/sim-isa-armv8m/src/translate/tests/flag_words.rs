//! The flag words (N, Z, C, V, Q, GE) read and written as bytes alone (specs/planned/vectors-and-speed/byte-flags.md):
//! the code of each form, the runs of every encoding's samples, and the one module that names their offsets. The expected code is written with the offsets of the state's fields, taken here from the state itself.

use core::mem::offset_of;
use core::num::NonZeroUsize;
use std::path::Path;

use dynasmrt::{DynasmApi as _, dynasm};
use sim::memory::{Bus, Chip, Target};
use sim::time::{Clock, CycleAt, Freq};
use sim::{CycleBudget, RunEnd};
use sim_engine::Core;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};

use super::{
    BlockKey, BlockOut, CODE, Colds, Flags, HostReg, Instance, Memories, RAX, RCX, Recorder,
    Translate, X64, chip, emit_at, emitter_in, flash, holds, instances_of, isa, layout, ram, x64,
};
use crate::__private::with_block_cap;
use crate::translate::decode;
use crate::{Armv8m, Armv8mState};

/// `B .` (T2, §C2.4.19).
const B_SELF: u16 = 0xE7FE;

/// The displacement from the state register of the field at byte `offset`, 8 bits of it.
const fn at(offset: usize) -> i8 {
    offset.to_le_bytes()[0].cast_signed()
}

/// The displacements of the flag words from the state register.
const N: i8 = at(offset_of!(Armv8mState, n));
const Z: i8 = at(offset_of!(Armv8mState, z));
const C: i8 = at(offset_of!(Armv8mState, c));
const V: i8 = at(offset_of!(Armv8mState, v));
const Q: i8 = at(offset_of!(Armv8mState, q));
const GE: i8 = at(offset_of!(Armv8mState, ge));

/// The code of the instruction `hw1:hw2` (`hw2` 0 for a 16-bit one) at a block's start with ITSTATE `itstate`, every flag
/// live after it.
fn code_at(hw1: u16, hw2: u16, itstate: u8) -> Vec<u8> {
    let Ok(instance) = decode(hw1, hw2) else {
        panic!("{hw1:04x} {hw2:04x} decodes");
    };
    emit_at(&instance, Flags::ALL, itstate, layout()).1
}

fn code(hw1: u16, hw2: u16) -> Vec<u8> {
    code_at(hw1, hw2, 0)
}

/// `movzx d, BYTE [at]`.
fn movzx(a: &mut X64, d: HostReg, at: i8) {
    dynasm!(a ; .arch x64 ; movzx Rd(d.id()), BYTE [BYTE r14 + at]);
}

/// `mov BYTE [at], value`.
fn mov_constant(at: i8, value: i8) -> Vec<u8> {
    x64(|a| dynasm!(a ; .arch x64 ; mov BYTE [BYTE r14 + at], value))
}

/// `mov BYTE [at], s`.
fn mov_low(a: &mut X64, at: i8, s: HostReg) {
    dynasm!(a ; .arch x64 ; mov BYTE [BYTE r14 + at], Rb(s.id()));
}

fn count(code: &[u8], needle: &[u8]) -> usize {
    code.windows(needle.len()).filter(|w| *w == needle).count()
}

fn assert_starts(code: &[u8], head: &[u8], what: &str) {
    assert_eq!(code.get(..head.len()), Some(head), "{what}: {code:02x?}");
}

/// The code of each test, in the order of the conditions' pairs, and whether ZF set after it says that the first
/// condition of the pair holds.
fn tests() -> [(Vec<u8>, bool); 7] {
    let flag = |at: i8| x64(|a| dynasm!(a ; .arch x64 ; cmp BYTE [BYTE r14 + at], 0));
    let hi = x64(|a| {
        movzx(a, RAX, C);
        movzx(a, RCX, Z);
        dynasm!(a ; .arch x64 ; xor ecx, 1 ; and eax, ecx);
    });
    let ge = x64(|a| {
        movzx(a, RAX, N);
        dynasm!(a ; .arch x64 ; xor al, BYTE [BYTE r14 + V]);
    });
    let gt = x64(|a| {
        movzx(a, RAX, N);
        dynasm!(a ; .arch x64 ; xor al, BYTE [BYTE r14 + V] ; or al, BYTE [BYTE r14 + Z]);
    });
    [
        (flag(Z), false),
        (flag(C), false),
        (flag(N), false),
        (flag(V), false),
        (hi, false),
        (ge, true),
        (gt, true),
    ]
}

/// `MOVEQ r0, #1` (T1, §C2.4.119) and the same with the other conditions, the last of an IT block, the flags in their
/// words: the test reads each flag's byte, then jumps past the move.
#[test]
fn a_condition_reads_bytes() {
    let tests = tests();
    for (cond, (test, zero_holds)) in (0..14_u8).map(|c| (c, &tests[usize::from(c / 2)])) {
        // `jz` is 0F 84, `jnz` 0F 85: past the body where the condition fails.
        let fails_on_zero = *zero_holds == (cond % 2 == 1);
        let jump = [0x0F, if fails_on_zero { 0x84 } else { 0x85 }];
        let head = [&test[..], &jump].concat();
        let code = code_at(0x2001, 0, cond << 4 | 8);
        assert_starts(&code, &head, &format!("condition {cond}"));
    }
}

/// `ADCS r0, r1` (T1, §C2.4.2) takes C into CF, `SBCS r0, r1` (T1, §C2.4.174) NOT C, which the compare gives.
#[test]
fn a_carry_in_compares_a_byte() {
    let compare = x64(|a| dynasm!(a ; .arch x64 ; cmp BYTE [BYTE r14 + C], 1));
    let complement = x64(|a| dynasm!(a ; .arch x64 ; cmc));
    let adc = code(0x4148, 0);
    assert_starts(&adc, &[&compare[..], &complement].concat(), "ADCS");
    let sbc = code(0x4188, 0);
    assert_starts(&sbc, &compare, "SBCS");
    assert_ne!(sbc[compare.len()], complement[0], "{sbc:02x?}");
}

#[test]
fn a_carry_value_is_a_byte_zero_extended() {
    let (mut out, mut cold) = (BlockOut::new(layout()), Colds::new());
    let mut x = emitter_in(&mut out, &mut cold);
    x.carry();
    let code: Vec<u8> = x
        .into_out()
        .finish()
        .expect("the carry code assembles")
        .collect();
    assert_starts(&code, &x64(|a| movzx(a, RAX, C)), "carry");
}

/// `MOVS r0, #0` and `MOVS r0, #1` (T1, §C2.4.119) and `MOVS.W r0, #0x80000000` (T2), whose carry is 1: the block's end
/// stores the constant flags.
#[test]
fn a_constant_flag_is_a_byte() {
    for (hw1, hw2, stores) in [
        (0x2000, 0, &[(N, 0), (Z, 1)][..]),
        (0x2001, 0, &[(N, 0), (Z, 0)]),
        (0xF05F, 0x4000, &[(N, 1), (Z, 0), (C, 1)]),
    ] {
        let expected: Vec<u8> = stores
            .iter()
            .flat_map(|&(at, value)| mov_constant(at, value))
            .collect();
        let code = code(hw1, hw2);
        assert!(holds(&code, &expected), "{hw1:04x} {hw2:04x}: {code:02x?}");
    }
}

/// `LSLS r0, r1, #1` (T2, §C2.4.111): bit 31 of r1 into C's byte; N and Z by the block's end.
#[test]
fn a_flag_of_the_host_is_stored_as_a_byte() {
    let code = code(0x0048, 0);
    let carry = x64(|a| dynasm!(a ; .arch x64 ; setc BYTE [BYTE r14 + C]));
    let result =
        x64(|a| dynasm!(a ; .arch x64 ; sets BYTE [BYTE r14 + N] ; setz BYTE [BYTE r14 + Z]));
    assert!(holds(&code, &carry) && holds(&code, &result), "{code:02x?}");
}

/// `MRS r0, APSR` (T1, §C2.4.125) with the DSP extension.
#[test]
fn mrs_reads_bytes() {
    let words = [(N, 31), (Z, 30), (C, 29), (V, 28), (Q, 27), (GE, 16)];
    let (rax, rcx) = (RAX.id(), RCX.id());
    let head = x64(|a| {
        dynasm!(a ; .arch x64 ; mov Rd(rax), 0);
        for (at, bit) in words {
            movzx(a, RCX, at);
            dynasm!(a ; .arch x64 ; shl Rd(rcx), bit ; or Rd(rax), Rd(rcx));
        }
    });
    assert_starts(&code(0xF3EF, 0x8000), &head, "MRS");
}

/// `MSR APSR_nzcvqg, r0` (T1, §C2.4.126) with the DSP extension.
#[test]
fn msr_writes_bytes() {
    let code = code(0xF380, 0x8C00);
    let (rax, rcx) = (RAX.id(), RCX.id());
    let ge = x64(|a| {
        dynasm!(a ; .arch x64 ; and Rd(rcx), 0xF);
        mov_low(a, GE, RCX);
    });
    assert!(holds(&code, &ge), "{code:02x?}");
    let flags = x64(|a| {
        for (at, bit) in [(N, 31), (Z, 30), (C, 29), (V, 28), (Q, 27)] {
            dynasm!(a
                ; .arch x64
                ; mov Rd(rcx), Rd(rax) ; shr Rd(rcx), bit ; and Rd(rcx), 1
            );
            mov_low(a, at, RCX);
        }
    });
    assert!(holds(&code, &flags), "{code:02x?}");
}

/// `SEL r0, r1, r2` (T1, §C2.4.178) reads GE's byte, `SADD8 r0, r1, r2` (T1, §C2.4.172) writes it.
#[test]
fn ge_is_a_byte() {
    let sel = x64(|a| movzx(a, RCX, GE));
    assert_starts(&code(0xFAA1, 0xF082), &sel, "SEL");
    let code = code(0xFA81, 0xF002);
    let sadd8 = x64(|a| {
        dynasm!(a ; .arch x64 ; and Rd(RAX.id()), 0xF);
        mov_low(a, GE, RAX);
    });
    assert!(holds(&code, &sadd8), "{code:02x?}");
}

/// Each instruction that sets Q, at each of its saturations.
#[test]
fn the_sticky_q_is_a_byte() {
    for (name, hw1, hw2, times) in [
        ("QADD r0, r1, r2 (T1, §C2.4.149)", 0xFA82, 0xF081, 1),
        ("QDADD r0, r1, r2 (T1, §C2.4.153)", 0xFA82, 0xF091, 2),
        ("SSAT r0, #8, r1 (T1, §C2.4.209)", 0xF301, 0x0007, 1),
        ("SSAT16 r0, #8, r1 (T1, §C2.4.210)", 0xF321, 0x0007, 2),
        ("SMLABB r0, r1, r2, r3 (T1, §C2.4.187)", 0xFB11, 0x3002, 1),
        ("SMLAWB r0, r1, r2, r3 (T1, §C2.4.192)", 0xFB31, 0x3002, 1),
        ("SMUAD r0, r1, r2 (T1, §C2.4.198)", 0xFB21, 0xF002, 1),
        ("SMLAD r0, r1, r2, r3 (T1, §C2.4.188)", 0xFB21, 0x3002, 1),
    ] {
        let code = code(hw1, hw2);
        let found = count(&code, &mov_constant(Q, 1));
        assert_eq!(found, times, "{name}: {code:02x?}");
    }
}

/// The flag words of `state`: N, Z, C, V, Q, and GE.
const fn words(state: &mut Armv8mState) -> [&mut u32; 6] {
    let Armv8mState {
        n, z, c, v, q, ge, ..
    } = state;
    [n, z, c, v, q, ge]
}

/// The bytes of a flag word above its first one, which hold 0 in the one run of a sample and 1s in the other.
const UPPER: u32 = 0xFFFF_FF00;

/// The flag words of a sample's runs: all clear, each set alone, and all set.
const FLAGS: [[u32; 6]; 8] = [
    [0; 6],
    [1, 0, 0, 0, 0, 0],
    [0, 1, 0, 0, 0, 0],
    [0, 0, 1, 0, 0, 0],
    [0, 0, 0, 1, 0, 0],
    [0, 0, 0, 0, 1, 0],
    [0, 0, 0, 0, 0, 0xA],
    [1, 1, 1, 1, 1, 0xF],
];

/// The RAM that a sample's registers point into.
const RAM: u32 = 0x2000_0000;

/// Where a sample's registers point and the local monitor: into the RAM, the monitor open and exclusive, which take the
/// fast paths and both sides of an exclusive store; outside every region, whose accesses take the slow path and fault; and
/// one byte into the RAM, unaligned, whose accesses take the cold path of the alignment check and the slow path, and
/// fault where they must be aligned. The first is the one of every setting of the flags.
const SETUPS: [(u32, u32); 4] = [(RAM, 0), (RAM, 1), (0x4000_0000, 1), (RAM + 1, 1)];

/// The bytes of the samples' flash, which holds the samples of every encoding.
const SAMPLES: u32 = 0x1_0000;

/// The chip of the samples: a flash of [`SAMPLES`] bytes at [`CODE`], the test chip's RAM after it.
const SAMPLES_CHIP: &[Target<Memories<SAMPLES>>] = &[flash::<SAMPLES, 0>(), ram::<SAMPLES, 0>()];

/// The samples' chip.
struct Samples;

impl Chip for Samples {
    type State = Memories<SAMPLES>;
    const TARGETS: &'static [Target<Memories<SAMPLES>>] = SAMPLES_CHIP;
}

/// Sorted and apart, checked at compile time; the bus holds bytes over each whole window of the samples' chip.
#[test]
fn the_samples_chip_is_sorted_and_the_bus_holds_each_window_s_bytes() {
    let sorted = SAMPLES_CHIP
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].shape.size()) <= u64::from(w[1].base));
    assert!(sorted);
    let core = core_of(&[]);
    let lengths =
        [CODE, RAM].map(|base| core.bus().view(base).expect("each window has a view").len());
    let sizes: Vec<usize> = SAMPLES_CHIP
        .iter()
        .map(|t| t.shape.size() as usize)
        .collect();
    assert_eq!(sizes, lengths);
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = SAMPLES_CHIP);

/// A core with the samples `code`, 8 bytes each, which runs blocks of one instruction.
fn core_of(code: &[[u16; 4]]) -> Core<Armv8m, Bus<Samples>> {
    let bytes: Vec<u8> = code
        .iter()
        .flatten()
        .flat_map(|h| h.to_le_bytes())
        .collect();
    assert!(bytes.len() <= SAMPLES as usize, "{} bytes", bytes.len());
    let mut bus = Bus::new(Memories {
        code: Flash,
        ram: Ram,
        second: Ram,
    });
    bus.view_mut(CODE).expect("the code window has a view")[..bytes.len()].copy_from_slice(&bytes);
    bus.view_mut(RAM)
        .expect("the RAM window has a view")
        .fill(0x81);
    Core::new(
        capped(1),
        Armv8mState::default(),
        Clock::new(Freq::from_hz(160_000_000).expect("a nonzero frequency"))
            .expect("a clock at 160 MHz"),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    )
}

/// Runs the sample at `pc` on `core` at ITSTATE `itstate` from the flag words `flags`, R0 to R12 from `base` on and the
/// monitor `exclusive`: how the run ends, the state after it with the flag words 0, and those words.
fn run_sample(
    translator: &mut Translator<Armv8m, Samples>,
    core: &mut Core<Armv8m, Bus<Samples>>,
    ((pc, itstate), (base, exclusive)): ((u32, u8), (u32, u32)),
    flags: [u32; 6],
) -> (RunEnd, Armv8mState, [u32; 6]) {
    let mut state = Armv8mState {
        r: core::array::from_fn(|k| {
            base + 0x40 * u32::try_from(k).expect("a register index that fits u32")
        }),
        exclusive,
        sp: RAM + 0x800,
        other_sp: RAM + 0xC00,
        lr: CODE | 1,
        itstate: u32::from(itstate),
        t: 1,
        pc,
        ..Armv8mState::default()
    };
    for (word, flag) in words(&mut state).into_iter().zip(flags) {
        *word = flag;
    }
    core.state = state;
    core.budget = CycleBudget::new(CycleAt::ZERO);
    core.budget.set_deadline(CycleAt::new(1));
    let end = translator.run(core);
    let mut state = core.state;
    let after = words(&mut state).map(core::mem::take);
    (end, state, after)
}

/// The halfwords of `instance`, and B . (T2, §C2.4.19) behind them.
fn program(instance: &Instance) -> [u16; 4] {
    let [b3, b2, b1, b0] = instance.word().to_be_bytes();
    let (hw1, hw2) = (u16::from_be_bytes([b3, b2]), u16::from_be_bytes([b1, b0]));
    if hw1 == 0 {
        [hw2, B_SELF, B_SELF, B_SELF]
    } else {
        [hw1, hw2, B_SELF, B_SELF]
    }
}

/// Each of `samples`, outside an IT block and under a condition, another for each sample, runs the same whatever the
/// upper three bytes of the flag words hold, and leaves them as they were: no code's result depends on a read wider
/// than a flag's byte, and no code writes more than it. Each sample runs from every setting of the flags with its
/// registers in the RAM and the monitor open, and from all flags clear and all set in each other of [`SETUPS`], so that
/// its cold paths, slow paths, and fault exits run too. The words some sample read, and those some sample wrote.
fn runs_of(samples: &[(String, Instance)]) -> ([bool; 6], [bool; 6]) {
    let code: Vec<[u16; 4]> = samples.iter().map(|(_, i)| program(i)).collect();
    // A translator for each core: each chip has a code key of its own, and a translator flushes at every change of it.
    let [mut narrow_translator, mut wide_translator] = [
        Translator::new().expect("the narrow translator builds"),
        Translator::new().expect("the wide translator builds"),
    ];
    let [mut clear, mut set] = [core_of(&code), core_of(&code)];
    let (mut read, mut written) = ([false; 6], [false; 6]);
    let conditions = (0..14_u8).cycle().map(|cond| cond << 4 | 8);
    for (((name, _), pc), last) in samples.iter().zip((CODE..).step_by(8)).zip(conditions) {
        for at in [(pc, 0), (pc, last)] {
            let mut run = |setup, flags: [u32; 6]| {
                let narrow = run_sample(&mut narrow_translator, &mut clear, (at, setup), flags);
                let (end, state, after) = narrow;
                let upper = flags.map(|flag| flag | UPPER);
                let wide = run_sample(&mut wide_translator, &mut set, (at, setup), upper);
                let expected = (end, state, after.map(|word| word | UPPER));
                let itstate = at.1;
                assert_eq!(
                    wide, expected,
                    "{name} at ITSTATE {itstate:#04x}, {setup:x?}: {flags:x?}"
                );
                narrow
            };
            for setup in &SETUPS[1..] {
                run(*setup, FLAGS[0]);
                run(*setup, FLAGS[7]);
            }
            let outcomes = FLAGS.map(|flags| run(SETUPS[0], flags));
            // The run of all words clear, and that of each word set alone.
            let (end, state, after) = outcomes[0];
            for (k, &(set_end, set_state, _)) in (0..6).zip(&outcomes[1..]) {
                read[k] |= (end, state) != (set_end, set_state);
                written[k] |= after[k] != 0;
            }
        }
    }
    assert_eq!(clear.bus(), set.bus());
    (read, written)
}

/// One in 8 of the samples of `encoding`, as [`runs_of`] says.
pub(super) fn check_flag_words(encoding: &str) {
    let samples: Vec<(String, Instance)> = instances_of(encoding).into_iter().step_by(8).collect();
    runs_of(&samples);
}

/// Each flag word is read by a run and written by one (each encoding's test checks its own runs): MRS r0, APSR (T1,
/// §C2.4.125) reads all six, Q only it, whose `SYSm` few samples have; from all flags clear and the registers' RAM
/// addresses, CMP r0, r0 (T1) writes Z and C, LSLS r0, r1, #2 (T2, §C2.4.101) N, SUBS.W r0, r1, r2, LSL #2 (T2) V,
/// SSAT r0, #8, r1 (T1, §C2.4.199) Q, and SADD16 r0, r1, r2 (T1, §C2.4.170) GE.
#[test]
fn each_flag_word_is_read_and_written() {
    let named = [
        (0xF3EF, 0x8000),
        (0x4280, 0),
        (0x0088, 0),
        (0xEBB1, 0x0082),
        (0xF301, 0x0007),
        (0xFA91, 0xF002),
    ];
    let samples: Vec<(String, Instance)> = named
        .into_iter()
        .map(|(hw1, hw2)| {
            (
                format!("{hw1:04x} {hw2:04x}"),
                decode(hw1, hw2).expect("a sample that decodes"),
            )
        })
        .collect();
    assert_eq!(runs_of(&samples), ([true; 6], [true; 6]));
}

/// The fields of the `offset_of!` in the Rust file `source`.
fn offsets_taken(source: &str) -> impl Iterator<Item = &str> {
    source.split("offset_of!").skip(1).filter_map(|rest| {
        let arguments = rest.trim_start().strip_prefix('(')?.split(')').next()?;
        arguments.rsplit(',').next().map(str::trim)
    })
}

/// The Rust files below `dir`, each its name and its text, but those of a directory of tests.
fn sources(dir: &Path, into: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("the source directory reads") {
        let path = entry.expect("a directory entry").path();
        let name = path
            .file_name()
            .expect("an entry with a file name")
            .to_str()
            .expect("a UTF-8 file name");
        if path.is_dir() {
            if name != "tests" {
                sources(&path, into);
            }
        } else {
            into.push((
                name.to_owned(),
                std::fs::read_to_string(&path).expect("the source file reads"),
            ));
        }
    }
}

/// The offset of each flag word is taken once, in the module of the flag words: no other code can access one.
#[test]
fn one_module_takes_the_offsets_of_the_flag_words() {
    let mut files = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources(&root, &mut files);
    let mut taken: Vec<(&str, &str)> = files
        .iter()
        .flat_map(|(name, text)| offsets_taken(text).map(move |field| (name.as_str(), field)))
        .filter(|(_, field)| ["n", "z", "c", "v", "q", "ge"].contains(field))
        .collect();
    taken.sort_unstable();
    let expected = ["c", "ge", "n", "q", "v", "z"].map(|field| ("flag_word.rs", field));
    assert_eq!(taken, expected);
}

/// `ADDS r0, #1` (T2, §C2.4.5), `ADD.W r0, r0, #1` (T3), `ADDS r0, #1`, `CMP r0, #0` (T1, §C2.4.40), `B .` (T2,
/// §C2.4.19), and the offset after each.
const PROGRAM: [u16; 6] = [0x3001, 0xF100, 0x0001, 0x3001, 0x2800, 0xE7FE];
const ENDS: [u32; 5] = [2, 6, 8, 10, 12];

/// The ISA with blocks of at most `cap` instructions.
fn capped(cap: usize) -> Armv8m {
    with_block_cap(isa(), NonZeroUsize::new(cap).expect("a nonzero block cap"))
        .expect("the capped ISA builds")
}

/// The code of the block of `PROGRAM`, or of its first `count` instructions, and the bytes its translation fetched:
/// the halfwords its fetch read.
fn fetched(isa: &Armv8m, count: Option<usize>) -> (Vec<u8>, u32) {
    let bytes = PROGRAM.iter().flat_map(|h| h.to_le_bytes()).collect();
    let soc = chip(bytes, Vec::new());
    let mut fetch = Recorder::new(&soc);
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    let mut out = BlockOut::new(layout());
    match count.and_then(NonZeroUsize::new) {
        None => isa.translate(&mut fetch, key, &mut out),
        Some(count) => isa.translate_first(&mut fetch, key, count, &mut out),
    }
    .expect("the program translates");
    let addresses: Vec<u32> = (CODE..CODE + ENDS[4])
        .step_by(2)
        .filter(|addr| fetch.fetched.contains(addr))
        .collect();
    let end = addresses
        .last()
        .expect("the translation fetched a halfword")
        + 2
        - CODE;
    let halfwords: Vec<u32> = (0..end).step_by(2).map(|at| CODE + at).collect();
    assert_eq!(addresses, halfwords);
    (
        out.finish().expect("the block's code assembles").collect(),
        end,
    )
}

/// The block of a stop fetches no instruction past its count, and is the block of that cap.
#[test]
fn the_block_of_a_stop_is_formed_as_far_as_it_is_cut() {
    for (count, end) in (1..).zip(ENDS.into_iter().chain([12])) {
        let (code, fetched_end) = fetched(&isa(), Some(count));
        assert_eq!(fetched_end, end, "{count}");
        assert_eq!(code, fetched(&capped(count), None).0, "{count}");
    }
}

/// The block of a stop is no longer than the cap.
#[test]
fn the_block_of_a_stop_keeps_to_the_cap() {
    for (cap, end) in (1..).zip(ENDS) {
        let block = fetched(&capped(cap), None);
        assert_eq!(block.1, end, "{cap}");
        assert_eq!(fetched(&capped(cap), Some(6)), block, "{cap}");
    }
}
