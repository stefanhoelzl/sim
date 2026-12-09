//! What the engine's patched stops rely on in the code a block gets (specs/planned/vectors-and-speed/early-exits.md,
//! translator.md "Invariants not enforced by types"), over samples of every encoding: `exit-within-max` and
//! `no-jump-into-a-patch`; and the word of a boundary, from which the state is completed.

pub(super) mod allocations;
mod native;

use dynasmrt::components::{LabelRegistry, StaticLabel};
use sim::memory::Bus;
use sim::{BlockCycles, Boundary, HostFlags};

use super::{
    Armv8m, Armv8mConfig, BlockKey, BlockOut, CODE, CodeOnly, Cycles1, Instance, PriorityBits,
    Recorder, Translate, code_only, instances, instances_of, layout, undefined,
};
use crate::translate::{decode, emitter};
use crate::{CostClass, Resolution, Resolutions};

/// The bytes of the jump the engine patches at a boundary.
const PATCH: u32 = 5;

/// NOP (T1, §C2.4.128), which writes no code; CMP r0, #0 (T1, §C2.4.40), which writes every flag and reads none; B .
const NOP: u16 = 0xBF00;
const CMP: u16 = 0x2800;
const B_SELF: u16 = 0xE7FE;

/// EPSR.T, and the ITSTATEs of an instruction that is the last of IT EQ's block and the first of ITT EQ's.
const OUTSIDE: u32 = 1 << 8;
const LAST: u32 = OUTSIDE | 0x08;
const FIRST: u32 = OUTSIDE | 0x04;

/// The costs of which a block's most expensive exit is, in turn: a taken branch, a raise, or a fall through.
const COSTS: [fn(CostClass) -> u64; 3] = [
    |class| match class {
        CostClass::Refill => 1000,
        CostClass::Exception => 2,
        _ => 10,
    },
    |class| match class {
        CostClass::Exception => 1000,
        CostClass::Refill => 1,
        _ => 10,
    },
    |_| 1,
];

/// The resolutions of every UNPREDICTABLE case, one each.
const RESOLUTIONS: [Resolutions; 3] = [undefined, |_| Resolution::Nop, |_| Resolution::Execute];

const fn config() -> Armv8mConfig {
    Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    }
}

fn isa(cost: fn(CostClass) -> u64, resolutions: Resolutions) -> Armv8m {
    Armv8m::new(config(), |class| {
        Cycles1::new(cost(class)).expect("a nonzero cost")
    })
    .expect("the test's costs fit a charge")
    .with_unpredictable(resolutions)
}

/// The halfwords of `instance`.
fn halfwords(instance: &Instance) -> Vec<u16> {
    let [b3, b2, b1, b0] = instance.word().to_be_bytes();
    let (high, low) = (u16::from_be_bytes([b3, b2]), u16::from_be_bytes([b1, b0]));
    if high == 0 {
        vec![low]
    } else {
        vec![high, low]
    }
}

fn space(code: &[u16]) -> Bus<CodeOnly> {
    code_only(
        &code
            .iter()
            .flat_map(|h| h.to_le_bytes())
            .collect::<Vec<_>>(),
    )
}

/// Writes the block of `code` at key word `word` into `out`, up to its finish.
fn write(isa: &Armv8m, code: &[u16], word: u32, out: &mut BlockOut) {
    out.clear();
    isa.translate(
        &mut Recorder::new(&space(code)),
        BlockKey { pc: CODE, word },
        out,
    )
    .expect("the code translates");
}

/// One in 32 of the samples of `encoding`, each its word's instance: the tables may decode a sample as a more specific
/// encoding's.
fn samples(encoding: &str) -> impl Iterator<Item = (String, Instance)> {
    instances_of(encoding)
        .into_iter()
        .step_by(32)
        .filter_map(|(name, sample)| {
            let code = halfwords(&sample);
            let hw2 = code.get(1).copied().unwrap_or(0);
            decode(code[0], hw2).ok().map(|instance| (name, instance))
        })
}

/// Every instance, in and out of an IT block, between instructions that write little code: a program and the key word
/// of its block, the instance second in the block or first.
fn programs(instance: &Instance) -> [(Vec<u16>, u32); 4] {
    let code = [&[NOP][..], &halfwords(instance), &[NOP, CMP, B_SELF]].concat();
    let first = || code[1..].to_vec();
    [
        (code.clone(), OUTSIDE),
        (first(), OUTSIDE),
        (first(), FIRST),
        (first(), LAST),
    ]
}

/// An exit that costs more than its block's max fails the write or the finish: no sample of `encoding`, in or out of an
/// IT block, resolved as any core resolves it, has one.
pub(super) fn check_exits_within_max(encoding: &str) {
    let mut out = BlockOut::new(layout());
    let programs: Vec<_> = samples(encoding).flat_map(|(_, i)| programs(&i)).collect();
    for (cost, resolutions) in COSTS.into_iter().flat_map(|c| RESOLUTIONS.map(|r| (c, r))) {
        let isa = isa(cost, resolutions);
        for (code, word) in &programs {
            write(&isa, code, *word, &mut out);
            assert!(out.finish().is_ok());
        }
    }
}

/// INVSTATE, entered with EPSR.T 0, has no exit that costs more than its block's max, at any cost of each class and
/// resolution.
#[test]
fn no_exit_of_invstate_costs_more_than_its_block_s_max() {
    let mut out = BlockOut::new(layout());
    for (cost, resolutions) in COSTS.into_iter().flat_map(|c| RESOLUTIONS.map(|r| (c, r))) {
        write(&isa(cost, resolutions), &[NOP], 0, &mut out);
        assert!(out.finish().is_ok());
    }
}

/// A class that costs more than a block's cycles hold: the block's exit charges the most there are, and no exit more.
#[test]
fn the_cycles_of_a_block_saturate() {
    let mut out = BlockOut::new(layout());
    for cost in [u64::from(u32::MAX), u64::MAX, u64::from(u32::MAX) / 2 - 1] {
        let isa = Armv8m::new(config(), |class| {
            Cycles1::new(if class == CostClass::Refill { 1 } else { cost }).expect("a nonzero cost")
        })
        .expect("a refill of 1 fits a charge");
        write(&isa, &[NOP, NOP, B_SELF], OUTSIDE, &mut out);
        assert_eq!(out.max(), BlockCycles::MAX);
        let cycles: Vec<BlockCycles> = out.boundaries().iter().map(|b| b.cycles).collect();
        let most = u64::from(BlockCycles::MAX.get());
        let expected = [cost.min(most), most].map(|c| {
            BlockCycles::new(u32::try_from(c).expect("a cost of at most BlockCycles::MAX fits u32"))
        });
        assert_eq!(cycles, expected);
        assert!(out.finish().is_ok());
    }
}

/// The text of the descriptions, whose code jumps to local labels.
const DESCRIPTIONS: [&str; 21] = [
    include_str!("../../descriptions/alu.rs"),
    include_str!("../../descriptions/arith.rs"),
    include_str!("../../descriptions/bits.rs"),
    include_str!("../../descriptions/branch.rs"),
    include_str!("../../descriptions/control.rs"),
    include_str!("../../descriptions/data.rs"),
    include_str!("../../descriptions/dsp.rs"),
    include_str!("../../descriptions/dsp_multiply.rs"),
    include_str!("../../descriptions/emit.rs"),
    include_str!("../../descriptions/helpers.rs"),
    include_str!("../../descriptions/hints.rs"),
    include_str!("../../descriptions/logic.rs"),
    include_str!("../../descriptions/memory.rs"),
    include_str!("../../descriptions/mod.rs"),
    include_str!("../../descriptions/multiply.rs"),
    include_str!("../../descriptions/packing.rs"),
    include_str!("../../descriptions/saturate.rs"),
    include_str!("../../descriptions/simd.rs"),
    include_str!("../../descriptions/sync.rs"),
    include_str!("../../descriptions/system.rs"),
    include_str!("../../descriptions/tests.rs"),
];

/// The names of the local labels the descriptions jump to, as `jz >done` or `jmp <again`.
fn local_names() -> Vec<&'static str> {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/src/descriptions");
    let files = std::fs::read_dir(directory)
        .expect("the descriptions directory reads")
        .count();
    assert_eq!(
        files,
        DESCRIPTIONS.len(),
        "a description is missing from the list"
    );
    let mut names: Vec<&'static str> = DESCRIPTIONS
        .into_iter()
        .flat_map(|text| text.split([';', '(', '\n']))
        .filter_map(|statement| {
            let (jump, target) = statement.trim().split_once(' ')?;
            let name = target.trim_start().strip_prefix(['>', '<'])?;
            let end = name
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(name.len());
            jump.starts_with('j').then_some(&name[..end])
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The offset of every label the block being written defined so far: the targets of its jumps.
fn targets(out: &mut BlockOut, names: &[&'static str]) -> Vec<u32> {
    let mut ids = LabelRegistry::new();
    let labels = out.asm().labels();
    let dynamics = core::iter::repeat_with(|| labels.resolve_dynamic(ids.new_dynamic_label()))
        .take(128)
        .filter_map(Result::ok);
    let locals = names.iter().flat_map(|&name| {
        let versions =
            core::iter::successors(Some(StaticLabel::first(name)), |label| Some(label.next()));
        versions.map_while(|label| labels.resolve_static(&label).ok())
    });
    dynamics
        .chain(locals)
        .map(|offset| u32::try_from(offset.0).expect("a label offset that fits u32"))
        .collect()
}

/// The boundary of the block being written whose patch a jump lands inside, or which doesn't lie in the block's code;
/// `seen` counts the jump targets and the boundaries.
fn patched_wrongly(
    out: &mut BlockOut,
    names: &[&'static str],
    seen: &mut [usize; 2],
) -> Option<Boundary> {
    let targets = targets(out, names);
    let ends: Vec<u32> = out
        .changed_ends()
        .collect::<Vec<_>>()
        .into_iter()
        .map(|end| {
            let offset = out.asm().labels().resolve_dynamic(end);
            let offset = offset.expect("an instruction's end is defined where its exit is");
            u32::try_from(offset.0).expect("an end's offset that fits u32")
        })
        .collect();
    let boundaries = out.boundaries();
    seen[0] += targets.len();
    seen[1] += boundaries.len();
    let end = out.offset();
    let wrong = |code: u32| {
        let patch = code + 1..code + PATCH;
        patch.end > end || targets.iter().any(|t| patch.contains(t))
    };
    // The end of an instruction whose access patches its exit there (fast-path.md, "The patched exit"), as a boundary.
    let changed = ends
        .iter()
        .find(|&&code| wrong(code))
        .map(|&code| Boundary {
            code,
            cycles: BlockCycles::new(0),
            pc: 0,
            word: 0,
            span: 0,
        });
    boundaries
        .iter()
        .copied()
        .find(|b| wrong(b.code))
        .or(changed)
}

/// The descriptions' local labels the patch check reads include those of the saturating and the dividing code.
#[test]
fn the_local_labels_hold_those_of_the_saturating_and_dividing_code() {
    let names = local_names();
    assert!(
        names.contains(&"done") && names.contains(&"saturated"),
        "{names:?}"
    );
}

/// No jump of a block of samples of `encoding` lands inside the bytes a patch at one of its boundaries covers.
pub(super) fn check_no_jump_into_a_patch(encoding: &str) {
    let names = local_names();
    let isa = isa(COSTS[2], |_| Resolution::Execute);
    let mut seen = [0, 0];
    let mut out = BlockOut::new(layout());
    for (name, instance) in samples(encoding) {
        for (code, word) in programs(&instance) {
            write(&isa, &code, word, &mut out);
            let wrong = patched_wrongly(&mut out, &names, &mut seen);
            assert_eq!(wrong, None, "{name} at {word:#x}");
            assert!(out.finish().is_ok());
        }
    }
    assert!(seen[1] > 0, "{seen:?}");
}

/// Across one in 64 samples of every encoding, each first in its block outside an IT block (each encoding's test
/// checks its own blocks in every place), the patch check sees more than 2 000 jump targets and 2 000 boundaries: it
/// reads the labels the code jumps to.
#[test]
fn the_patch_check_sees_the_jump_targets_of_the_samples() {
    let names = local_names();
    let isa = isa(COSTS[2], |_| Resolution::Execute);
    let mut seen = [0, 0];
    let mut out = BlockOut::new(layout());
    for instance in instances(64) {
        let (code, word) = programs(&instance)[1].clone();
        write(&isa, &code, word, &mut out);
        patched_wrongly(&mut out, &names, &mut seen);
        assert!(out.finish().is_ok());
    }
    assert!(seen.iter().all(|&n| n > 2_000), "{seen:?}");
}

/// Whether the boundary after `instance` at the key word `word` holds stale flags: flags it writes that no code computes,
/// since the next instruction overwrites them.
fn stale(instance: &Instance, word: u32) -> bool {
    let effects = instance.effects();
    super::written(effects) != super::Flags::NONE
        && (word == OUTSIDE || effects.writes.1 == super::Writes::Always)
}

/// Each sample of `encoding` whose flags the next instruction overwrites, in and out of an IT block: the boundary after
/// it is a span of one instruction from the last one; the boundary after the next instruction, whose flags live, holds
/// the state.
pub(super) fn check_stale_spans(encoding: &str) {
    let isa = isa(COSTS[2], |_| Resolution::Execute);
    let mut out = BlockOut::new(layout());
    for (name, instance) in samples(encoding) {
        let effects = instance.effects();
        let ends = effects.writes_pc || effects.ends_block();
        for word in [OUTSIDE, LAST] {
            let mut code = halfwords(&instance);
            code.extend([CMP, B_SELF]);
            write(&isa, &code, word, &mut out);
            let written: Vec<u32> = out.boundaries().iter().map(|b| b.span).collect();
            let both = [u32::from(stale(&instance, word)), 0];
            let expected = if ends { &[][..] } else { &both };
            // IT, whose block's compare keeps every flag, writes none itself.
            assert_eq!(written, expected, "{name} at {word:#x}");
            assert!(out.finish().is_ok());
        }
    }
}

/// Across the samples of all encodings (each encoding's test checks its own spans), more than 100 boundaries are stale.
#[test]
fn more_than_100_boundaries_of_the_samples_are_stale() {
    let samples = instances(32);
    let spans: usize = samples
        .map(|instance| {
            [OUTSIDE, LAST]
                .into_iter()
                .filter(|&word| stale(&instance, word))
                .count()
        })
        .sum();
    assert!(spans > 100, "{spans}");
}

/// The places of the flags at each boundary of `code`, with EFLAGS' CF inverted or not, as the block writes them into the
/// word: from words of 0s and 1s, the flags that `stopped` takes from EFLAGS, all set, or from a constant.
fn completed(code: &[u16], host: u64) -> Vec<[u32; 4]> {
    let mut out = BlockOut::new(layout());
    write(&isa(COSTS[2], undefined), code, OUTSIDE, &mut out);
    let words: Vec<u32> = out.boundaries().iter().map(|b| b.word).collect();
    assert!(out.finish().is_ok());
    words
        .into_iter()
        .map(|word| {
            let mut state = crate::Armv8mState {
                n: 2,
                z: 2,
                c: 2,
                v: 2,
                ..crate::Armv8mState::default()
            };
            emitter::stopped(&mut state, word, HostFlags::new(host));
            [state.n, state.z, state.c, state.v]
        })
        .collect()
}

/// The flags of `pushfq`: CF, ZF, SF, and OF.
const CF: u64 = 1;
const ZF: u64 = 1 << 6;
const SF: u64 = 1 << 7;
const OF: u64 = 1 << 11;

/// 2 where a flag stays as its word is. Each flag comes from its place: in its word before any setter; in EFLAGS after
/// ADDS r0, #1 (T2, §C2.4.5), and after CMP r0, #0, C inverted; N and Z constants after MOVS r0, #0 (T1, §C2.4.119), C
/// and V those of before.
#[test]
fn each_place_of_a_flag_completes_the_state() {
    let adds = [NOP, 0x3001, B_SELF];
    assert_eq!(completed(&adds, 0), [[2; 4], [0; 4]]);
    assert_eq!(completed(&adds, CF | ZF | SF | OF), [[2; 4], [1; 4]]);
    for (k, bit) in [SF, ZF, CF, OF].into_iter().enumerate() {
        let mut expected = [0; 4];
        expected[k] = 1;
        assert_eq!(completed(&adds, bit), [[2; 4], expected]);
        expected[2] = 1 - expected[2];
        assert_eq!(completed(&[NOP, CMP, B_SELF], bit), [[2; 4], expected]);
    }
    let constants = [0x3001, 0x2000, B_SELF];
    assert_eq!(
        completed(&constants, CF)[1],
        [0, 1, 1, 0],
        "ADDS r0, #1; MOVS r0, #0"
    );
    // ADDS r0, #1; STR r0, [r1] (T1, §C2.4.224): every flag in its word after the access.
    assert_eq!(completed(&[0x3001, 0x6008, NOP, B_SELF], CF)[1], [2; 4]);
}

/// ITSTATE comes from the boundary, not from the state's word: ITT EQ (§C2.4.66); MOVEQ r1, #1 (T1); MOVEQ r2, #2; B .:
/// 0x04, then 0x08, then 0.
#[test]
fn itstate_at_a_boundary_completes_the_state() {
    let mut out = BlockOut::new(layout());
    let code = [0xBF04, 0x2101, 0x2202, B_SELF];
    write(&isa(COSTS[2], undefined), &code, OUTSIDE, &mut out);
    let itstates: Vec<u32> = out
        .boundaries()
        .iter()
        .map(|b| {
            let mut state = crate::Armv8mState {
                itstate: 0xFF,
                ..crate::Armv8mState::default()
            };
            emitter::stopped(&mut state, b.word, HostFlags::default());
            state.itstate
        })
        .collect();
    assert_eq!(itstates, [0x04, 0x08, 0]);
}

/// A resume takes the ITSTATE state word a boundary knows: at ITT EQ's last instruction (0x08) with the word still the
/// first's (0x04), as the code leaves it inside an IT block, the state's word becomes 0x04; with the word unknown it
/// stays 0x08.
#[test]
fn a_resume_takes_the_itstate_word_its_boundary_knows() {
    for (known, expected) in [(Some(0x04), 0x04), (None, 0x08)] {
        let (mut out, mut cold) = (BlockOut::new(layout()), super::Colds::new());
        let key = BlockKey {
            pc: CODE,
            word: LAST,
        };
        let mut x = super::Emitter::new(&mut out, &mut cold, key, super::options(undefined));
        x.it_word = known;
        x.begin_block(CODE, 1);
        x.boundary(CODE, 0, 0);
        x.into_out();
        let word = out.boundaries()[0].word;
        let mut state = crate::Armv8mState {
            itstate: 0x08,
            ..crate::Armv8mState::default()
        };
        assert!(emitter::resumed(&mut state, word).is_some(), "{known:?}");
        assert_eq!(state.itstate, expected, "{known:?}");
    }
}

/// A block's max is the most expensive exit of its last instruction: with an exception's 1000 cycles, every other
/// class 10, and the refill 1, `NOP; LDR r1, [r2]` (T1, §C2.4.78), a load that writes no pc, 10 + 10; `NOP; B .`, a
/// branch that reads no memory, 10 + 10 + the refill. A cap of two instructions ends each block at its second: the
/// code-only chip's flash goes on past the sample.
#[test]
fn the_max_of_a_block_is_its_last_instruction_s_own_exit() {
    let isa = crate::Armv8m {
        cap: 2,
        ..isa(COSTS[1], undefined)
    };
    let mut out = BlockOut::new(layout());
    for (code, max) in [(&[NOP, 0x6811][..], 20), (&[NOP, B_SELF], 21)] {
        write(&isa, code, OUTSIDE, &mut out);
        assert_eq!(out.max(), BlockCycles::new(max), "{code:04x?}");
    }
}

/// A flag setter resolved as a NOP writes no flag: MSR `APSR_nzcvqg`, r0 (T1, F380 8C00) without the DSP extension,
/// the case `GeWithoutDsp`, resolved as a NOP; CMP r0, #0; B .: the boundaries after the NOP and after CMP hold the
/// state.
#[test]
fn a_flag_setter_resolved_as_a_nop_leaves_no_stale_flag() {
    let without_dsp = Armv8mConfig {
        dsp: false,
        ..config()
    };
    let isa = Armv8m::new(without_dsp, |_| Cycles1::ONE)
        .expect("the configuration without DSP is valid")
        .with_unpredictable(RESOLUTIONS[1]);
    let mut out = BlockOut::new(layout());
    write(&isa, &[0xF380, 0x8C00, CMP, B_SELF], OUTSIDE, &mut out);
    let spans: Vec<u32> = out.boundaries().iter().map(|b| b.span).collect();
    assert_eq!(spans, [0, 0]);
}
