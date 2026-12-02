//! The registers each rule says its encoding reads as values ([`Rule::operands`]), against the translator's runs: a
//! register field is read where a change of its register's value alone changes the run's end, its state, or its memory.
//! A base, an index, and a target hold addresses, which the plan gives their roles, so they are left out.

use core::num::NonZeroUsize;

use sim::memory::{Access, AddressSpace, AddressSpaceBuilder};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};

use super::*;
use crate::cases::Class;
use crate::cases::{Position, allowed, found};
use crate::format::Insn;
use crate::oracle::layout;
use crate::plan::value;
use crate::rng::{Rng, hash};

/// The rows of a plan whose runs test a rule.
const ROWS: usize = 12;

/// The values a register takes in turn.
const VALUES: [u32; 3] = [0, 0xFFFF_FFFF, 0x1234_5679];

/// The oracles' memory: the code, data, and stack windows, zero but for the instruction; the runs' states have no
/// blocks.
fn memory(state: &State, insn: Insn) -> AddressSpace {
    let windows = [
        (layout::CODE, layout::CODE_SIZE, Access::ReadOnly),
        (layout::DATA, layout::DATA_SIZE, Access::ReadWrite),
        (layout::STACK, layout::STACK_SIZE, Access::ReadWrite),
    ];
    let mut builder = AddressSpaceBuilder::new();
    for (base, size, access) in windows {
        builder
            .region(base, access, vec![0; size as usize])
            .unwrap();
    }
    builder.write(state.regs[15], &insn.bytes()).unwrap();
    builder.build()
}

/// The translator's state of `state`, the monitor set; the runs' states select MSP (CONTROL 0), so the other stack
/// pointer is PSP.
fn core_state(state: &State) -> Armv8mState {
    let bit = |n: u32| state.xpsr >> n & 1;
    let mut s = Armv8mState {
        sp: state.regs[13],
        lr: state.regs[14],
        pc: state.regs[15],
        n: bit(31),
        z: bit(30),
        c: bit(29),
        v: bit(28),
        q: bit(27),
        t: 1,
        ge: state.xpsr >> 16 & 0xF,
        itstate: (state.xpsr >> 25 & 3) | (state.xpsr >> 10 & 0x3F) << 2,
        other_sp: state.psp,
        primask: state.primask,
        faultmask: state.faultmask,
        basepri: state.basepri,
        control: state.control,
        exclusive: 1,
        event: 1,
        ..Armv8mState::default()
    };
    s.r.copy_from_slice(&state.regs[..13]);
    s
}

/// One instruction's runs on a translator of its own.
struct Runs {
    translator: Translator<Armv8m>,
    isa: Armv8m,
}

impl Runs {
    fn new() -> Self {
        let isa = Armv8m::new(
            Armv8mConfig {
                priority_bits: PriorityBits::Four,
                dsp: true,
            },
            |_| Cycles1::ONE,
        )
        .unwrap();
        Self {
            translator: Translator::new().unwrap(),
            isa: sim_isa_armv8m::__private::with_block_cap(isa, NonZeroUsize::MIN).unwrap(),
        }
    }

    /// The end, the state, and the memory of `insn` from `state`.
    fn run(&mut self, state: &State, insn: Insn) -> (RunEnd, Armv8mState, AddressSpace) {
        let mut core = Core {
            isa: self.isa.clone(),
            state: core_state(state),
            address_space: memory(state, insn),
            budget: CycleBudget::new(CycleAt::new(1)),
        };
        let end = self.translator.run(&mut core);
        (end, core.state, core.address_space)
    }
}

/// A run's end, state without the register `n`, and memory, then the register's last value and its first, `v`.
type Ran = ((RunEnd, Armv8mState, AddressSpace), (u32, u32));

/// The run `ran` from the value `v` of the register `n`, the register apart.
fn untouched(ran: (RunEnd, Armv8mState, AddressSpace), n: usize, v: u32) -> Ran {
    let (end, mut state, memory) = ran;
    let slot = if n == 14 {
        &mut state.lr
    } else {
        &mut state.r[n]
    };
    let last = std::mem::take(slot);
    ((end, state, memory), (last, v))
}

/// Whether two runs from other values of one register differ: in the rest, or in the register, unless both left it
/// with the value it started with (untouched) or both wrote the same.
fn differ((rest, (last, first)): &Ran, (other, (other_last, other_first)): &Ran) -> bool {
    let kept = last == first && other_last == other_first;
    rest != other || !kept && last != other_last
}

/// The register fields of `rule` a run can test: of 3 or 4 bits, no role, not the copy of another (CLZ's `kkkk`).
fn testable(rule: &Rule) -> Vec<char> {
    let r = &rule.roles;
    rule.fields()
        .iter()
        .filter(|(c, kind, bits)| *kind == Kind::Reg && bits.len() >= 3 && *c != 'k')
        .map(|f| f.0)
        .filter(|c| ![r.base, r.index, r.target].contains(&Some(*c)))
        .collect()
}

/// The draws of a word before an encoding has none to test.
const DRAWS: usize = 4000;

/// A word of `rule`'s pattern, its fields in random classes, its registers distinct ones of R0 to R12 and LR (a copy of
/// Rm, `k`, Rm's), if the tables find the encoding `e` of `class` for it and the rules let it stand outside an IT block.
fn word(rng: &mut Rng, (class, e): (Class, usize), rule: &Rule) -> Option<Insn> {
    let (width, _, mut word) = fixed(rule.pattern);
    let (mut used, mut rm) = (Vec::new(), 0);
    for (c, kind, bits) in rule.fields() {
        let v = match kind {
            _ if c == 'k' && rule.pattern.contains('m') => rm,
            Kind::Reg if bits.len() >= 3 => {
                let r = rng.below(if bits.len() == 3 { 8 } else { 15 });
                let r = if r == 13 { 14 } else { r };
                (!used.contains(&r)).then_some(r)?
            }
            _ => {
                let class =
                    rng.below(u32::try_from(kind.classes(bits.len())).unwrap_or(1)) as usize;
                value(rng, kind, bits.len(), class).0
            }
        };
        rm = if c == 'm' { v } else { rm };
        if kind == Kind::Reg && bits.len() >= 3 && c != 'k' {
            used.push(v);
        }
        word |= bits.deposit(v);
    }
    let insn = Insn::from_word(word, width == 32);
    let this = found(insn).map(|(i, e)| (Class::Described(i), e)) == Some((class, e));
    (this && allowed(rule, Fields::new(word, rule.pattern), Position::Outside)).then_some(insn)
}

/// A state for `insn` of `rule`: random registers, a base in the data window, a small index, a target in the code
/// window, the pc a word of the code window, R13 the main stack pointer.
fn state(rng: &mut Rng, rule: &Rule, insn: Insn) -> State {
    let f = Fields::new(insn.word(), rule.pattern);
    let mut regs = [0; 16];
    for r in &mut regs {
        *r = rng.next_u32();
    }
    let roles = &rule.roles;
    let plain = |c: Option<char>| c.map(|c| f.get(c) as usize).filter(|&n| n < 13 || n == 14);
    if let Some(n) = plain(roles.base) {
        regs[n] = layout::DATA + 0x6000 + (rng.below(0x1000) & !3);
    }
    if let Some(n) = plain(roles.index) {
        regs[n] = 4;
    }
    if let Some(n) = plain(roles.target) {
        regs[n] = (layout::CODE + 2 * rng.below(layout::CODE_SIZE / 2)) | 1;
    }
    let sp = layout::STACK + 0x800;
    regs[13] = sp;
    regs[15] = layout::CODE + 0x2000 + 4 * rng.below(0x1000);
    (roles.fix)(f, &mut regs);
    State {
        regs,
        xpsr: rng.next_u32() & 0xF80F_0000 | crate::format::XPSR_T,
        msp: sp,
        psp: sp - 0x200,
        primask: 0,
        faultmask: 0,
        basepri: 0,
        control: 0,
        mem: Vec::new(),
        exclusive: None,
    }
}

/// The letters the translator's runs of [`ROWS`] words of `rule`, the encoding `e` of `class`, show read, and those
/// tested.
fn read_by_runs(class: Class, e: usize, rule: &Rule) -> (Vec<char>, Vec<char>) {
    let mut rng = Rng::new(hash(&format!("{} {}", rule.instruction, rule.encoding)));
    let letters = testable(rule);
    let (mut read, mut tested) = (Vec::new(), Vec::new());
    let words: Vec<Insn> = (0..DRAWS)
        .filter_map(|_| word(&mut rng, (class, e), rule))
        .take(ROWS)
        .collect();
    for insn in words {
        let base = state(&mut rng, rule, insn);
        let f = Fields::new(insn.word(), rule.pattern);
        let mut runs = Runs::new();
        for &c in &letters {
            let n = f.get(c) as usize;
            let outcomes: Vec<_> = VALUES
                .iter()
                .map(|&v| {
                    let mut s = base.clone();
                    s.regs[n] = v;
                    untouched(runs.run(&s, insn), n, v)
                })
                .collect();
            tested.push(c);
            if outcomes.windows(2).any(|w| differ(&w[0], &w[1])) {
                read.push(c);
            }
        }
    }
    read.sort_unstable();
    read.dedup();
    tested.sort_unstable();
    tested.dedup();
    (read, tested)
}

/// The rules of a quarter of the tables against the translator: fails with each letter the runs and the list
/// disagree on, by encoding.
fn the_operands_are_the_registers_the_translator_reads(quarter: usize) {
    let encodings: Vec<(Class, usize, &'static Rule)> = Class::all()
        .into_iter()
        .flat_map(|class| {
            (0..class.encodings().len()).filter_map(move |e| Some((class, e, class.rule(e)?)))
        })
        .collect();
    let size = encodings.len().div_ceil(4);
    let mut wrong = Vec::new();
    for &(class, e, rule) in encodings.iter().skip(quarter * size).take(size) {
        let (read, tested) = read_by_runs(class, e, rule);
        let mut listed: Vec<char> = rule
            .operands()
            .into_iter()
            .filter(|c| tested.contains(c))
            .collect();
        listed.sort_unstable();
        let untested: Vec<char> = rule
            .operands()
            .into_iter()
            .filter(|c| !tested.contains(c))
            .collect();
        let name = format!("{} {}", rule.instruction, rule.encoding);
        let reads = format!("{name}: the runs read {read:?}, the rule lists {listed:?}");
        wrong.extend((read != listed).then_some(reads));
        let untested_message = format!("{name}: {untested:?} untested");
        wrong.extend((!untested.is_empty()).then_some(untested_message));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_operands_are_the_registers_the_translator_reads_first_quarter() {
    the_operands_are_the_registers_the_translator_reads(0);
}

#[test]
fn the_operands_are_the_registers_the_translator_reads_second_quarter() {
    the_operands_are_the_registers_the_translator_reads(1);
}

#[test]
fn the_operands_are_the_registers_the_translator_reads_third_quarter() {
    the_operands_are_the_registers_the_translator_reads(2);
}

#[test]
fn the_operands_are_the_registers_the_translator_reads_fourth_quarter() {
    the_operands_are_the_registers_the_translator_reads(3);
}

/// The default list: n, m, a, and s; a mark adds what DDI0553 reads besides; a role is no value.
#[test]
fn the_operands_default_to_n_m_a_and_s_and_a_mark_adds() {
    let operands = |i: &str, e: &str| rule(i, e).unwrap().operands();
    assert_eq!(operands("MLA", "T1"), ['n', 'a', 'm']);
    assert_eq!(operands("UMULL", "T1"), ['n', 'm']);
    assert_eq!(operands("UMLAL", "T1"), ['n', 'l', 'h', 'm']);
    assert_eq!(operands("MOVT", "T1"), ['d']);
    assert_eq!(operands("STR (immediate)", "T4"), ['t']);
    assert_eq!(operands("LDR (register)", "T2"), Vec::<char>::new());
    assert_eq!(operands("BX, BXNS", "T1"), Vec::<char>::new());
    assert_eq!(operands("CPS", "T1"), Vec::<char>::new());
}
