//! Property tests of the translator (specs/architecture/testing.md "Concepts"): one binary, built only in the props
//! profile and not counted for coverage. Random programs of the described instructions, split at random deadlines,
//! end in the state of one run (slicing).
//!
//! The generator draws instruction words from the encodings' patterns, so every encoding's fields take random
//! values, UNDEFINED and UNPREDICTABLE ones included; its IT blocks hold any of them. The translator runs with the
//! Cortex-M33's resolutions. The memory has a read-only code region, the RAM, a small region the fast paths don't
//! cover, and unmapped addresses; the registers point into them or hold random values. The start state also draws
//! Q, GE, the local monitor, the event register, CONTROL, IPSR (Thread and Handler mode), PRIMASK, BASEPRI, and
//! FAULTMASK.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: each raw value is first reduced into its type's range, so its conversion can't fail"
)]

mod carry;
mod flags;

use core::num::NonZeroUsize;

use proptest::prelude::*;
use sim::desc::Isa as _;
use sim::memory::{Access, AddressSpace, AddressSpaceBuilder, Width};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::Translator;
use sim_isa_armv8m::__private::with_block_cap;
use sim_isa_armv8m::descriptions::TABLES;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, CostClass, PriorityBits};
use sim_model_cortex_m::unpredictable::m33;

const CODE: u32 = 0x0800_0000;
const CODE_SIZE: u32 = 0x1000;
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1000;
/// A read-write region beside the RAM: its accesses take the slow path.
const EXTRA: u32 = 0x3000_0000;
const EXTRA_SIZE: u32 = 0x100;
/// The deadline of a slicing run.
const DEADLINE: u64 = 4000;
/// `MOV r0, r0` (T1, §C2.4.120): the filler that completes an IT block at the program's end.
const FILLER: u16 = 0x4600;

/// The cycles of each class: a different number each, so that a sum tells which classes it holds.
fn cost(class: CostClass) -> Cycles1 {
    let cycles = match class {
        CostClass::Alu => 1,
        CostClass::Multiply => 2,
        CostClass::Load => 3,
        CostClass::Store => 4,
        CostClass::LoadMultiple(n) => 5 + u64::from(n),
        CostClass::StoreMultiple(n) => 10 + u64::from(n),
        CostClass::Branch => 20,
        CostClass::It => 30,
        CostClass::Exception => 40,
        CostClass::Refill => 100,
        _ => 50,
    };
    Cycles1::new(cycles).unwrap()
}

/// The ISA with the test's costs, the DSP extension present if `dsp`, the UNPREDICTABLE cases resolved as the
/// Cortex-M33 does.
fn isa_with(dsp: bool) -> Armv8m {
    let priority_bits = PriorityBits::Four;
    Armv8m::new(Armv8mConfig { priority_bits, dsp }, cost)
        .unwrap()
        .with_unpredictable(m33)
}

/// An encoding of the tables: its pattern's mask, value, and width.
#[derive(Clone, Copy, Debug)]
struct Form {
    mask: u32,
    value: u32,
    wide: bool,
}

/// Every encoding of the described instructions.
fn forms() -> Vec<Form> {
    TABLES
        .instructions()
        .iter()
        .flat_map(|entry| {
            entry.encodings().iter().map(|e| Form {
                mask: e.pattern().mask(),
                value: e.pattern().value(),
                wide: e.pattern().bits() == 32,
            })
        })
        .collect()
}

/// The halfwords of a word of `form`, the first at the lower address.
fn halfwords(word: u32, wide: bool) -> Vec<u16> {
    let [b3, b2, b1, b0] = word.to_be_bytes();
    if wide {
        vec![u16::from_be_bytes([b3, b2]), u16::from_be_bytes([b1, b0])]
    } else {
        vec![u16::from_be_bytes([b1, b0])]
    }
}

/// The name the tables decode `halfwords` to, if they decode it.
fn described(halfwords: &[u16]) -> Option<&'static str> {
    let hw1 = halfwords[0];
    let found = match Armv8m::length(hw1) {
        Width::W16 => TABLES.lookup16(hw1),
        _ => TABLES.lookup32(hw1, *halfwords.get(1)?),
    };
    found.map(|(entry, _)| entry.name())
}

/// The word of `form` with the random bits `bits`.
fn word(form: &Form, bits: u32) -> u32 {
    let word = bits & !form.mask | form.value;
    if form.wide { word } else { word & 0xFFFF }
}

/// The program of the raw draws: each an encoding and its bits; an IT block's instructions follow its IT, any
/// instruction among them, filled up at the program's end.
fn program(forms: &[Form], draws: &[(usize, u32)]) -> Vec<u16> {
    let mut code = Vec::new();
    let mut it_left = 0_u32;
    for &(pick, bits) in draws {
        let form = &forms[pick % forms.len()];
        let w = word(form, bits);
        let hw = halfwords(w, form.wide);
        it_left = it_left.saturating_sub(1);
        // The word decodes as the drawn form's instruction or as a more specific one (IT of mask 0 is NOP).
        if described(&hw) == Some("IT") {
            it_left = 4 - (w & 0xF).trailing_zeros();
        }
        code.extend(hw);
    }
    code.extend(std::iter::repeat_n(FILLER, it_left as usize));
    code
}

/// A register's start: in the RAM, in the extra region, small, or any value.
fn register(selector: u8, value: u32) -> u32 {
    match selector % 4 {
        0 => RAM + ((value % RAM_SIZE) & !3),
        1 => EXTRA + ((value % EXTRA_SIZE) & !3),
        2 => value % 256,
        _ => value,
    }
}

/// The memory: the code, the RAM and the extra region with a pattern of words.
fn memory(code: &[u16]) -> AddressSpace {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    let pattern = |base: u32, size: u32| -> Vec<u8> {
        (0..size / 4)
            .flat_map(|i| (base + 4 * i).wrapping_mul(0x9E37_79B9).to_le_bytes())
            .collect()
    };
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, pattern(RAM, RAM_SIZE)))
        .and_then(|b| b.region(EXTRA, Access::ReadWrite, pattern(EXTRA, EXTRA_SIZE)))
        .unwrap();
    builder.build()
}

/// A random program with its start state and the translator's block cap.
#[derive(Clone, Debug)]
struct Case {
    code: Vec<u16>,
    registers: Vec<(u8, u32)>,
    flags: [bool; 4],
    cap: usize,
    dsp: bool,
    system: System,
}

/// The start of the state beyond the registers and the flags, as its fields: Q, GE, the local monitor, the event
/// register, CONTROL (nPRIV and SPSEL), IPSR (Thread mode, or Handler mode at a priority of -2, -1, or above), the
/// masks, and the inactive stack pointer.
#[derive(Clone, Copy, Debug)]
struct System {
    q: u32,
    ge: u32,
    exclusive: u32,
    event: u32,
    control: u32,
    ipsr: u32,
    primask: u32,
    basepri: u8,
    faultmask: u32,
}

/// IPSR's starts: Thread mode, NMI (2), `HardFault` (3), `SVCall` (11), and an interrupt (16).
const IPSR: [u32; 6] = [0, 0, 2, 3, 11, 16];

fn system() -> impl Strategy<Value = System> {
    (
        0..2_u32,
        0..16_u32,
        0..2_u32,
        0..2_u32,
        0..4_u32,
        prop::sample::select(&IPSR[..]),
        0..2_u32,
        any::<u8>(),
        0..2_u32,
    )
        .prop_map(
            |(q, ge, exclusive, event, control, ipsr, primask, basepri, faultmask)| System {
                q,
                ge,
                exclusive,
                event,
                control,
                ipsr,
                primask,
                basepri,
                faultmask,
            },
        )
}

fn case() -> impl Strategy<Value = Case> {
    (
        prop::collection::vec((any::<usize>(), any::<u32>()), 1..48),
        prop::collection::vec((any::<u8>(), any::<u32>()), 14),
        any::<[bool; 4]>(),
        1..=48_usize,
        any::<bool>(),
        system(),
    )
        .prop_map(|(draws, registers, flags, cap, dsp, system)| Case {
            code: program(&forms(), &draws),
            registers,
            flags,
            cap,
            dsp,
            system,
        })
}

/// The core of `case` at its code's start, in Thumb state, the SP in the middle of the RAM, its ISA with the case's
/// DSP option and block cap.
fn core(case: &Case) -> Core<Armv8m> {
    let mut state = Armv8mState::default();
    // The general registers other than SP, in the order of a case's registers.
    let registers = state.r.iter_mut().chain([&mut state.lr]);
    for (r, &(selector, value)) in registers.zip(&case.registers) {
        *r = register(selector, value);
    }
    state.sp = RAM + RAM_SIZE / 2;
    let flags = [&mut state.n, &mut state.z, &mut state.c, &mut state.v];
    for (f, &flag) in flags.into_iter().zip(&case.flags) {
        *f = u32::from(flag);
    }
    state.t = 1;
    state.pc = CODE;
    set_system(&mut state, case.system);
    Core {
        isa: with_block_cap(isa_with(case.dsp), NonZeroUsize::new(case.cap).unwrap()).unwrap(),
        state,
        address_space: memory(&case.code),
        budget: CycleBudget::new(CycleAt::ZERO),
    }
}

/// The system registers of `system` in `state`: BASEPRI's implemented bits, four; the inactive stack pointer in the
/// RAM's last quarter.
fn set_system(state: &mut Armv8mState, system: System) {
    state.q = system.q;
    state.ge = system.ge;
    state.exclusive = system.exclusive;
    state.event = system.event;
    state.control = system.control;
    state.ipsr = system.ipsr;
    state.primask = system.primask;
    state.basepri = u32::from(system.basepri & 0xF0);
    state.faultmask = system.faultmask;
    state.other_sp = RAM + 3 * RAM_SIZE / 4;
}

/// The first field, by name, in which the split run's state `a` differs from the one run's `b`, with both values: an
/// element of R0 to R12 by its number, any other field by its line of the states' pretty `Debug` form, one field a
/// line once the registers are equal.
fn differing_field(a: &Armv8mState, b: &Armv8mState) -> Option<String> {
    if let Some(i) = (0..a.r.len()).find(|&i| a.r[i] != b.r[i]) {
        return Some(format!("r{i} {:#x}, the one run's {:#x}", a.r[i], b.r[i]));
    }
    let (ours, reference) = (format!("{a:#x?}"), format!("{b:#x?}"));
    ours.lines()
        .zip(reference.lines())
        .find(|(x, y)| x != y)
        .map(|(x, y)| {
            let (x, y) = (
                x.trim().trim_end_matches(','),
                y.trim().trim_end_matches(','),
            );
            format!("{x}, the one run's {y}")
        })
}

/// The first difference between the split run's core and the one run's.
fn difference(ours: &Core<Armv8m>, reference: &Core<Armv8m>) -> Option<String> {
    let (a, b) = (&ours.state, &reference.state);
    if a.pc != b.pc {
        return Some(format!("pc {:#x}, the one run's {:#x}", a.pc, b.pc));
    }
    if let Some(field) = differing_field(a, b) {
        return Some(format!("at {:#x}: {field}", a.pc));
    }
    if ours.budget.now() != reference.budget.now() {
        return Some(format!(
            "at {:#x}: cycle {:?}, the one run's {:?}",
            a.pc,
            ours.budget.now(),
            reference.budget.now()
        ));
    }
    (ours.address_space != reference.address_space)
        .then(|| format!("at {:#x}: the memory differs", a.pc))
}

/// Runs `core` on a fresh translator to each deadline in turn, until one run ends otherwise than by the budget; a
/// run that ends by the budget ends at or after its deadline.
fn sliced(mut core: Core<Armv8m>, deadlines: &[u64]) -> Result<(Core<Armv8m>, RunEnd), String> {
    let mut translator = Translator::new().unwrap();
    let mut end = RunEnd::BudgetSpent;
    for &deadline in deadlines {
        core.budget.set_deadline(CycleAt::new(deadline));
        end = translator.run(&mut core);
        if end != RunEnd::BudgetSpent {
            break;
        }
        if core.budget.now() < CycleAt::new(deadline) {
            return Err(format!("the budget isn't spent at {:?}", core.budget.now()));
        }
    }
    Ok((core, end))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_run_split_at_random_deadlines_ends_as_one_run(
        case in case(),
        cuts in prop::collection::vec(1..DEADLINE, 0..16),
    ) {
        let ours = core(&case);
        let (one, one_end) = sliced(ours.clone(), &[DEADLINE]).map_err(TestCaseError::fail)?;
        let mut deadlines = cuts;
        deadlines.sort_unstable();
        deadlines.push(DEADLINE);
        let (split, split_end) = sliced(ours, &deadlines).map_err(TestCaseError::fail)?;
        prop_assert_eq!(split_end, one_end);
        prop_assert_eq!(difference(&split, &one), None);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Each stop is the one of a run of the same core at block cap 1, where every instruction is a block: its end, its
    /// time, its pc, and the rest of its state and memory. After a stop the flags may be others, as a debugger or an
    /// exception return leaves them.
    #[test]
    fn each_cut_stops_where_the_run_at_block_cap_1_does(
        case in case(),
        mut cuts in prop::collection::vec((1..600_u64, any::<Option<[bool; 4]>>()), 1..32),
    ) {
        let mut ours = core(&case);
        let mut theirs = core(&Case { cap: 1, ..case });
        let (mut translator, mut reference) = (Translator::new().unwrap(), Translator::new().unwrap());
        cuts.sort_unstable();
        for (deadline, flags) in cuts {
            let deadline = CycleAt::new(deadline);
            ours.budget.set_deadline(deadline);
            theirs.budget.set_deadline(deadline);
            let ends = (translator.run(&mut ours), reference.run(&mut theirs));
            prop_assert_eq!(ends.0, ends.1);
            prop_assert_eq!(difference(&ours, &theirs), None);
            if ends.0 != RunEnd::BudgetSpent {
                break;
            }
            for state in [&mut ours.state, &mut theirs.state] {
                let fields = [&mut state.n, &mut state.z, &mut state.c, &mut state.v];
                for (field, flag) in fields.into_iter().zip(flags.into_iter().flatten()) {
                    *field = u32::from(flag);
                }
            }
        }
    }
}
