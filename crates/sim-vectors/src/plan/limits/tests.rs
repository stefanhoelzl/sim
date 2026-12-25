//! The limit column: which encodings have it, the levels each shows with each of SPSEL's levels or names as never, and
//! the new SP the plan computes against the translator's run of each row.

use core::num::NonZeroUsize;

use sim::Budget;
use sim::desc::__private::Encoding;
use sim::memory::{Bus, Chip, Shape, Target};
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Cycles1, Freq, Instant};
use sim_arch_armv8m::descriptions::TABLES;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::{Flash, Ram};

use super::{LEVELS, STACK_NAMES, Stack};
use crate::format::{Input, Insn, Pattern, SPSEL, State, layout};
use crate::plan::typed::at;
use crate::plan::{Plan, Prepared, Row};

/// The encodings whose words write a stack pointer (specs/architecture/isa-vectors.md, "The stack limits"): ADD and SUB
/// to SP, MOV to SP, the lists on SP (PUSH and POP among them), the writeback forms with SP as base, the loads into SP,
/// and MSR to MSP and PSP.
const FORMS: &[&str] = &[
    "ADD (SP plus immediate) T2",
    "ADD (SP plus immediate) T3",
    "ADD (SP plus immediate) T4",
    "ADD (SP plus register) T1",
    "ADD (SP plus register) T2",
    "ADD (SP plus register) T3",
    "SUB (SP minus immediate) T1",
    "SUB (SP minus immediate) T2",
    "SUB (SP minus immediate) T3",
    "SUB (SP minus register) T1",
    "MOV (register) T1",
    "MOV (register) T3",
    "LDM, LDMIA, LDMFD T2",
    "LDM, LDMIA, LDMFD T3",
    "LDMDB, LDMEA T1",
    "STM, STMIA, STMEA T2",
    "STMDB, STMFD T1",
    "STMDB, STMFD T2",
    "LDR (immediate) T3",
    "LDR (immediate) T4",
    "LDR (literal) T2",
    "LDR (register) T2",
    "LDRB (immediate) T3",
    "LDRH (immediate) T3",
    "LDRSB (immediate) T2",
    "LDRSH (immediate) T2",
    "LDRD (immediate) T1",
    "STR (immediate) T4",
    "STRB (immediate) T3",
    "STRH (immediate) T3",
    "STRD (immediate) T1",
    "MSR (register) T1",
];

/// The plan of the encoding `name`, `<instruction> <encoding>`.
fn plan_of(name: &str) -> Plan {
    let (instruction, encoding) = name
        .rsplit_once(' ')
        .expect("the name has an instruction and an encoding");
    Plan::new(at(instruction, encoding))
}

/// The shares of the encodings of the tables, a test each.
const SHARES: usize = 40;

/// Of the share `k` of [`SHARES`] of the encodings of the tables, each whose words write a stack pointer is a form, and
/// each form's words write one: no other encoding has the column.
fn no_other(k: usize) {
    let all = TABLES.instructions().iter().enumerate();
    let encodings = all.flat_map(|(i, entry)| (0..entry.encodings().len()).map(move |e| (i, e)));
    for (i, e) in encodings.skip(k).step_by(SHARES) {
        let entry = &TABLES.instructions()[i];
        let name = format!("{} {}", entry.name(), Encoding::name(&entry.encodings()[e]));
        let stack = Plan::new((i, e)).summary.stack;
        assert_eq!(stack, FORMS.contains(&name.as_str()), "{name}");
    }
}

sim_test_support::test_each!(no_other; [
    share_00 = 0, share_01 = 1, share_02 = 2, share_03 = 3, share_04 = 4, share_05 = 5, share_06 = 6, share_07 = 7,
    share_08 = 8, share_09 = 9, share_10 = 10, share_11 = 11, share_12 = 12, share_13 = 13, share_14 = 14,
    share_15 = 15, share_16 = 16, share_17 = 17, share_18 = 18, share_19 = 19, share_20 = 20, share_21 = 21,
    share_22 = 22, share_23 = 23, share_24 = 24, share_25 = 25, share_26 = 26, share_27 = 27, share_28 = 28,
    share_29 = 29, share_30 = 30, share_31 = 31, share_32 = 32, share_33 = 33, share_34 = 34, share_35 = 35,
    share_36 = 36, share_37 = 37, share_38 = 38, share_39 = 39,
]);

/// A form's column: a row or a never for each level but the reset value and each of SPSEL's levels, of MSR with each
/// target stack; each row holds its level against the value written, and its new SP is the translator's.
fn check(name: &str) {
    let plan = plan_of(name);
    let design = plan.design();
    let limits = plan.limits(&design.rows);
    let targets = if name.starts_with("MSR") { 2 } else { 1 };
    assert_eq!(
        limits.rows.len() + limits.left.len(),
        12 * targets,
        "{name}: 4 levels by 3 stacks, by {targets} target stacks"
    );
    for (row, why) in &limits.left {
        assert!(
            row.starts_with("limit-") && !why.is_empty(),
            "{name}: {row}"
        );
    }
    let mut ran = 0;
    for (row, p) in &limits.rows {
        let at = format!("{name} {}", row.name);
        let written = holds(&plan, (row, p), &at);
        if let Some((msp, psp)) = run(p.case.insn, &p.case.state, pattern(p)) {
            ran += 1;
            let got = if written.stack == Stack::Main {
                msp
            } else {
                psp
            };
            assert_eq!(
                got, written.new,
                "{at}: the plan's new SP, the translator's"
            );
        }
    }
    assert!(
        limits.rows.is_empty() || ran > 0,
        "{name}: no row completes"
    );
}

sim_test_support::test_each!(check; [
    add_sp_plus_immediate_t2 = "ADD (SP plus immediate) T2",
    add_sp_plus_immediate_t3 = "ADD (SP plus immediate) T3",
    add_sp_plus_immediate_t4 = "ADD (SP plus immediate) T4",
    add_sp_plus_register_t1 = "ADD (SP plus register) T1",
    add_sp_plus_register_t2 = "ADD (SP plus register) T2",
    add_sp_plus_register_t3 = "ADD (SP plus register) T3",
    sub_sp_minus_immediate_t1 = "SUB (SP minus immediate) T1",
    sub_sp_minus_immediate_t2 = "SUB (SP minus immediate) T2",
    sub_sp_minus_immediate_t3 = "SUB (SP minus immediate) T3",
    sub_sp_minus_register_t1 = "SUB (SP minus register) T1",
    mov_register_t1 = "MOV (register) T1",
    mov_register_t3 = "MOV (register) T3",
    ldm_t2 = "LDM, LDMIA, LDMFD T2",
    ldm_t3 = "LDM, LDMIA, LDMFD T3",
    ldmdb_t1 = "LDMDB, LDMEA T1",
    stm_t2 = "STM, STMIA, STMEA T2",
    stmdb_t1 = "STMDB, STMFD T1",
    stmdb_t2 = "STMDB, STMFD T2",
    ldr_immediate_t3 = "LDR (immediate) T3",
    ldr_immediate_t4 = "LDR (immediate) T4",
    ldr_literal_t2 = "LDR (literal) T2",
    ldr_register_t2 = "LDR (register) T2",
    ldrb_immediate_t3 = "LDRB (immediate) T3",
    ldrh_immediate_t3 = "LDRH (immediate) T3",
    ldrsb_immediate_t2 = "LDRSB (immediate) T2",
    ldrsh_immediate_t2 = "LDRSH (immediate) T2",
    ldrd_immediate_t1 = "LDRD (immediate) T1",
    str_immediate_t4 = "STR (immediate) T4",
    strb_immediate_t3 = "STRB (immediate) T3",
    strh_immediate_t3 = "STRH (immediate) T3",
    strd_immediate_t1 = "STRD (immediate) T1",
    msr_register_t1 = "MSR (register) T1",
]);

/// Checks that the row `row` of `plan`, its case `p`, holds its level with its stack: of the stack its word writes, the
/// level's limit against SP before (`old`) and the value written (`new`), a multiple of 8, compared raw; of the other
/// stack, the multiple of 8 just above its pointer; SPSEL and the pointers its stack's. What it writes.
fn holds(plan: &Plan, (row, p): (&Row, &Prepared), at: &str) -> super::Written {
    let s = &p.case.state;
    let (level, stack) = level_and_stack(&row.name);
    selects(s, stack, at);
    let w = plan
        .written(p.case.insn, s, pattern(p))
        .expect("a limit row's word writes a stack");
    let (limit, other, other_sp) = match w.stack {
        Stack::Main => (s.msplim, s.psplim, s.psp),
        Stack::Process => (s.psplim, s.msplim, s.msp),
    };
    let old = if w.stack == Stack::Main { s.msp } else { s.psp };
    assert_eq!(w.old, old, "{at}: SP before");
    assert!(limit.is_multiple_of(8), "{at}");
    assert_eq!(other, (other_sp & !7) + 8, "{at}: the other stack's limit");
    assert!(
        held(level, limit, w),
        "{at}: limit {limit:x}, old {:x}, new {:x}",
        w.old,
        w.new
    );
    assert!(moves(w), "{at}: old {:x}, new {:x}", w.old, w.new);
    w
}

/// Whether the write `w` tells a check of the value written from one of SP before: a value other than SP, and of a
/// decrement one at least 8 below it, so that the level above it lies at or below SP.
const fn moves(w: super::Written) -> bool {
    w.new > w.old || w.old - w.new >= 8
}

/// Whether `limit` is the level `level`'s of the write `w`: the multiple of 8 at or below the value written, the next
/// above it, the next above SP before and at or below the value written, or the next above both.
const fn held(level: usize, limit: u32, w: super::Written) -> bool {
    let top = if w.old > w.new { w.old } else { w.new };
    match level {
        1 => limit <= w.new && w.new - limit < 8,
        2 => limit > w.new && limit - w.new <= 8,
        3 => w.old < limit && limit - w.old <= 8 && limit <= w.new,
        _ => limit > top && limit - top <= 8,
    }
}

/// Checks that `s` has SPSEL's level `stack`: MSP, PSP, or PSP with MSP the same, R13 the one selected.
fn selects(s: &State, stack: usize, at: &str) {
    assert_eq!(s.control & SPSEL != 0, stack != 0, "{at}: SPSEL");
    assert_eq!(s.msp == s.psp, stack == 2, "{at}: the same stacks");
    let selected = if stack == 0 { s.msp } else { s.psp };
    assert_eq!(s.regs[13], selected, "{at}: R13");
}

/// The level and SPSEL's level of a limit row's name, `limit-<level>-<stack>`, of MSR to PSP `-to-psp` after it.
fn level_and_stack(name: &str) -> (usize, usize) {
    let mut parts = name.split('-').skip(1);
    let mut find = |names: &[&str]| {
        let part = parts.next().expect("a limit row's name has its parts");
        names
            .iter()
            .position(|x| *x == part)
            .expect("a limit row's name names a level and a stack")
    };
    (find(&LEVELS), find(&STACK_NAMES))
}

/// The pattern of a case's memory.
const fn pattern(p: &Prepared) -> Pattern {
    Pattern {
        memory: p.memory,
        sp: p.loads_sp,
    }
}

/// The oracles' memories: the code, data, and stack windows.
#[derive(Clone, Debug, PartialEq)]
struct Windows {
    code: Flash<{ layout::CODE_SIZE }>,
    data: Ram<{ layout::DATA_SIZE }>,
    stack: Ram<{ layout::STACK_SIZE }>,
}

impl Chip for Windows {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: layout::CODE,
            shape: Shape::of::<Flash<{ layout::CODE_SIZE }>>(),
            read: |m, view, access| sim::memory::read(&mut m.code, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
        },
        Target {
            base: layout::DATA,
            shape: Shape::of::<Ram<{ layout::DATA_SIZE }>>(),
            read: |m, view, access| sim::memory::read(&mut m.data, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.data, view, access, value),
        },
        Target {
            base: layout::STACK,
            shape: Shape::of::<Ram<{ layout::STACK_SIZE }>>(),
            read: |m, view, access| sim::memory::read(&mut m.stack, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.stack, view, access, value),
        },
    ];
}

/// MSP and PSP after `insn` runs one instruction from `s` with the memory `pattern` on the translator, its limits 0,
/// which it stores and doesn't check; none where the run raises an exception or doesn't retire.
fn run(insn: Insn, s: &State, pattern: Pattern) -> Option<(u32, u32)> {
    let input = Input {
        encoding: String::new(),
        row: String::new(),
        insn,
        state: s.clone(),
        pattern,
    };
    let filled = input.filled((s.primask, s.faultmask));
    let mut bus: Bus<Windows> = Bus::new(Windows {
        code: Flash,
        data: Ram,
        stack: Ram,
    });
    for b in &filled.mem {
        let window = [layout::CODE, layout::DATA, layout::STACK]
            .into_iter()
            .rfind(|&w| w <= b.addr)
            .expect("each region lies in a window");
        let view = bus.view_mut(window).expect("the window is mapped");
        let at = (b.addr - window) as usize;
        view[at..at + b.data.len()].copy_from_slice(&b.data);
    }
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let arch = Armv8m::new(config, |_| Cycles1::ONE).expect("the core builds");
    let mut arch = sim_arch_armv8m::__private::with_block_cap(arch, NonZeroUsize::MIN)
        .expect("the block cap applies");
    *arch.state_mut() = state_of(s);
    let (mut core, mut bus) = (Core::new(arch), TrackedBus::new(bus));
    let mut translator = Translator::new().expect("the translator builds");
    let budget = Budget {
        clock: CoreClock::new(Clock::new(
            Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
            Instant::from_ps(0),
        )),
        first: CycleAt::ZERO,
        cycles: CycleCount::new(1),
    };
    let _ = translator.run(&mut core, &mut bus, budget);
    let after = *core.arch().state();
    if after.ipsr != 0 || after.exception != 0 || after.pc == s.regs[15] {
        return None;
    }
    Some(if after.control & SPSEL != 0 {
        (after.other_sp, after.sp)
    } else {
        (after.sp, after.other_sp)
    })
}

/// The core's state of `s`, in Thread mode, its limits 0.
fn state_of(s: &State) -> Armv8mState {
    let x = s.xpsr;
    let process = s.control & SPSEL != 0;
    let mut r = [0; 13];
    r.copy_from_slice(&s.regs[..13]);
    Armv8mState {
        r,
        sp: if process { s.psp } else { s.msp },
        other_sp: if process { s.msp } else { s.psp },
        lr: s.regs[14],
        n: x >> 31 & 1,
        z: x >> 30 & 1,
        c: x >> 29 & 1,
        v: x >> 28 & 1,
        q: x >> 27 & 1,
        ge: x >> 16 & 0xF,
        itstate: (x >> 25 & 3) | (x >> 10 & 0x3F) << 2,
        t: x >> 24 & 1,
        primask: s.primask,
        faultmask: s.faultmask,
        basepri: s.basepri,
        control: s.control,
        exclusive: u32::from(s.exclusive.is_some()),
        event: 1,
        pc: s.regs[15],
        ..Armv8mState::default()
    }
}

/// A register source shifts its register left by its amount, the one shift a word that writes SP has (LSL 0 to 3
/// [DDI0553 rB.z §C2.4.4 p.534]): SUB SP, SP, Rm, LSL n writes SP minus Rm times 2^n.
#[test]
fn a_register_source_shifts_left() {
    let plan = plan_of("SUB (SP minus register) T1");
    let mut s = crate::format::DEFAULT;
    s.regs[13] = s.msp;
    s.regs[3] = 0x10;
    for n in 0..4u16 {
        // SUB.W SP, SP, R3, LSL #n: `imm3` 0, `Rd` 13, `imm2` n, `type` 00, `Rm` 3.
        let insn = Insn::Wide(0xEBAD, 0x0D03 | n << 6);
        let w = plan
            .written(insn, &s, crate::format::DEFAULT_MEMORY)
            .expect("SUB to SP writes a stack");
        assert_eq!(w.new, s.msp - (0x10 << n), "LSL #{n}");
    }
}

/// A word that writes no stack pointer writes nothing.
#[test]
fn a_word_that_writes_no_stack_writes_nothing() {
    let s = crate::format::DEFAULT;
    let memory = crate::format::DEFAULT_MEMORY;
    let add = plan_of("ADD (immediate) T3");
    assert_eq!(add.written(Insn::Wide(0xF102, 0x0301), &s, memory), None);
}

/// MSR PSP, Rn writes Rn with its low two bits clear to PSP, whatever SPSEL selects [DDI0553 rB.z §C2.4.125 p.755,
/// §B3.8 p.79].
#[test]
fn msr_psp_writes_rn_to_psp() {
    let mut s = crate::format::DEFAULT;
    s.regs[3] = 0x2000_1237;
    let msr = plan_of("MSR (register) T1");
    // MSR PSP, R3: `SYSm` 9, `mask` 10.
    let w = msr.written(
        Insn::Wide(0xF383, 0x8809),
        &s,
        crate::format::DEFAULT_MEMORY,
    );
    let want = super::Written {
        stack: Stack::Process,
        old: s.psp,
        new: 0x2000_1234,
    };
    assert_eq!(w, Some(want));
}

/// MSR's column has rows of each target stack: those named `limit-<level>-<stack>` write MSP, those named
/// `limit-<level>-<stack>-to-psp` PSP, each with each of SPSEL's levels.
#[test]
fn msr_has_limit_rows_of_each_target_stack() {
    let plan = plan_of("MSR (register) T1");
    let limits = plan.limits(&plan.design().rows);
    let mut to_psp = 0;
    for (row, p) in &limits.rows {
        let w = plan
            .written(p.case.insn, &p.case.state, pattern(p))
            .expect("a limit row's word writes a stack");
        let psp = row.name.ends_with("-to-psp");
        to_psp += usize::from(psp);
        let want = if psp { Stack::Process } else { Stack::Main };
        assert_eq!(w.stack, want, "{}", row.name);
    }
    assert!(to_psp > 0, "no row of MSR to PSP");
}

/// A design row of MSR to MSP writes no stack unprivileged, where MSR to MSP is ignored, and MSP privileged
/// [DDI0553 rB.z §B3.21 p.116, §C2.4.125 p.755].
#[test]
fn msr_to_msp_writes_a_stack_only_privileged() {
    use crate::plan::Column;
    let plan = plan_of("MSR (register) T1");
    let c = plan
        .columns
        .iter()
        .position(|&x| x == Column::Unprivileged)
        .expect("MSR has the column of nPRIV");
    let design = plan.design();
    let unprivileged = design
        .rows
        .iter()
        .find(|r| r.levels[c] == 1 && r.word.word() & 0xFF == 8 && plan.word(r).is_some())
        .expect("a design row of MSR to MSP unprivileged");
    let mut levels = unprivileged.levels.clone();
    levels[c] = 0;
    let privileged = Row {
        levels,
        ..unprivileged.clone()
    };
    assert_eq!(plan.writes_with_effect(unprivileged), None);
    assert_eq!(
        plan.writes_with_effect(&privileged),
        Some(super::Target::Register(Stack::Main))
    );
}

/// A row of SUB (SP minus immediate) T1 tells a check of the value written from one of SP before where it subtracts 8,
/// not 4: the level above the value written lies at or below SP.
#[test]
fn a_decrement_below_8_holds_no_level() {
    let plan = plan_of("SUB (SP minus immediate) T1");
    let design = plan.design();
    let base = design
        .rows
        .iter()
        .find(|r| plan.word(r).is_some())
        .expect("a design row that stands");
    let target = super::Target::Selected(super::Source::Immediate);
    // SUB SP, SP, #imm7:'00'.
    for (imm7, held) in [(2, true), (1, false)] {
        let row = Row {
            word: Insn::Narrow(0xB080 | imm7),
            ..base.clone()
        };
        let got = plan.limited((&row, target), (1, 0), "limit-at-msp");
        assert_eq!(got.is_ok(), held, "#{}", imm7 * 4);
    }
}

/// `expect` takes the limit column's rows after an encoding's others, fails where one has no input, and names the
/// levels no row holds.
#[test]
fn expect_takes_the_limit_rows_and_names_their_nevers() {
    use crate::format::{Exception, InputFile, Outcome, Recorded, ResultFile};
    let class = crate::cases::Class::find("ldmdb-ldmea").expect("the class exists");
    let inputs = crate::inputs::inputs(class);
    let results = |inputs: &InputFile| ResultFile {
        class: inputs.class.clone(),
        results: inputs
            .inputs
            .iter()
            .map(|i| Recorded {
                id: i.id(),
                hash: i.hash().expect("the input hashes"),
                plain: Outcome::Exception(Exception::Bkpt),
                masked: None,
            })
            .collect(),
    };
    let e = crate::expect::expect(class, &inputs, &results(&inputs)).expect("expect runs");
    let named = e
        .never
        .iter()
        .any(|n| n.contains("3 limit levels: no multiple of 8"));
    assert!(named, "{:?}", e.never);
    let mut fewer = inputs.clone();
    fewer.inputs.retain(|i| i.row != "limit-both-same");
    let err = crate::expect::expect(class, &fewer, &results(&fewer))
        .expect_err("a limit row has no input");
    assert!(err.contains("limit-both-same"), "{err}");
}
