//! The cases: the classes from the decode tables; per encoding, the rows of field classes that cover every pair of two
//! fields' value classes; a word per row, redrawn within its classes until the tables find this encoding for it and
//! the generator's rules let it stand where it's drawn; and the state it starts from: edge-biased operands, the
//! registers its roles name, ITSTATE, the special registers, and the monitor.

use std::collections::BTreeSet;

use sim::desc::__private::Encoding;
use sim::desc::Isa as _;
use sim_isa_armv8m::Armv8m;
use sim_isa_armv8m::descriptions::TABLES;

use crate::format::{Exception, Exclusive, Insn, SPSEL, State, XPSR_T};
use crate::oracle::layout;
use crate::rng::Rng;
use crate::rules::{Fields, Kind, Monitor, Roles, Rule, fixed, rule};

/// The redraws of a row's word before the row gives up.
pub(crate) const REDRAWS: usize = 200;

/// The cases of an undefined word's space at each position.
pub(crate) const UNDEFINED_CASES: usize = 16;

/// A class: a described instruction, one vector file, or the words the tables don't decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// The instruction of `Isa::INSTRUCTIONS` at this index.
    Described(usize),
    /// Words no encoding of the tables matches: UNDEFINSTR, NOCP in the coprocessor space.
    Undefined,
}

impl Class {
    /// Every class: the described instructions in the tables' order, then the undefined words.
    pub(crate) fn all() -> Vec<Self> {
        (0..Armv8m::INSTRUCTIONS.len())
            .map(Self::Described)
            .chain([Self::Undefined])
            .collect()
    }

    /// The name: the instruction's, or `undefined`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Described(i) => Armv8m::INSTRUCTIONS[i].name(),
            Self::Undefined => "undefined",
        }
    }

    /// The name as a file's: lower case, each run of other characters than letters and digits a `-`; `ADD
    /// (immediate)` is `add-immediate`.
    pub(crate) fn slug(self) -> String {
        let lower = self.name().to_ascii_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        words.join("-")
    }

    /// The class of `slug`.
    pub(crate) fn find(slug: &str) -> Option<Self> {
        Self::all().into_iter().find(|c| c.slug() == slug)
    }

    /// The names of its encodings: the instruction's, or `T16` and `T32` for the undefined words.
    pub(crate) fn encodings(self) -> Vec<&'static str> {
        match self {
            Self::Described(i) => Armv8m::INSTRUCTIONS[i]
                .encodings()
                .iter()
                .map(Encoding::name)
                .collect(),
            Self::Undefined => vec!["T16", "T32"],
        }
    }

    /// The rule of its encoding `e`; none for the undefined words.
    pub(crate) fn rule(self, e: usize) -> Option<&'static Rule> {
        match self {
            Self::Described(_) => rule(self.name(), self.encodings()[e]),
            Self::Undefined => None,
        }
    }
}

/// Where an instruction stands: outside an IT block, or with `n` instructions of the block left, itself included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    /// Outside an IT block.
    Outside,
    /// In one, `n` of 1 to 4 instructions left; 1 is the last.
    Left(u8),
}

/// Every position.
pub(crate) const POSITIONS: [Position; 5] = [
    Position::Outside,
    Position::Left(1),
    Position::Left(2),
    Position::Left(3),
    Position::Left(4),
];

/// An ITSTATE at `position`, of the values an IT instruction can produce [DDI0553 rB.z §C1.3.2]: a base condition
/// of 0 to 6, the condition's low bit and the following instructions' drawn, and the block's end mark; or AL, the
/// one value a block of AL has.
pub(crate) fn itstate(rng: &mut Rng, position: Position) -> u32 {
    let Position::Left(n) = position else {
        return 0;
    };
    if n == 1 && rng.chance(10) {
        return 0xE8;
    }
    let mark = 1 << (4 - u32::from(n));
    let drawn = rng.below(32) & !(2 * mark - 1);
    rng.below(7) << 5 | drawn | mark
}

/// Whether `rule` lets the word of `f` stand at `position`: not another extension's, not UNPREDICTABLE there, and a
/// pc write only last in an IT block.
pub(crate) fn allowed(rule: &Rule, f: Fields, position: Position) -> bool {
    let inside = position != Position::Outside;
    let not_last = matches!(position, Position::Left(2..));
    !((rule.foreign)(f)
        || (rule.unpredictable)(f)
        || inside && (rule.in_it)(f)
        || not_last && (rule.writes_pc)(f))
}

/// A case: the instruction, its encoding, and the state it starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Case {
    /// The encoding's name.
    pub(crate) encoding: &'static str,
    /// The instruction.
    pub(crate) insn: Insn,
    /// The state before it; PRIMASK and FAULTMASK 0, which the generator sets only where the case completes.
    pub(crate) state: State,
    /// The registers that hold an address, which shrinking keeps.
    pub(crate) keep: Vec<usize>,
}

/// The rows of `rule`'s field classes that cover every pair of two fields' classes (every class, with one field):
/// greedily, each row seeded with a pair not yet covered and its other fields chosen to cover the most.
pub(crate) fn rows(rng: &mut Rng, rule: &Rule) -> Vec<Vec<usize>> {
    let counts: Vec<usize> = rule
        .fields()
        .iter()
        .map(|(_, kind, bits)| kind.classes(bits.len()))
        .collect();
    if counts.len() < 2 {
        return (0..counts.first().copied().unwrap_or(1))
            .map(|c| vec![c; counts.len()])
            .collect();
    }
    let fields = || counts.iter().copied().enumerate();
    let mut uncovered: BTreeSet<(usize, usize, usize, usize)> = fields()
        .flat_map(|(f1, n1)| fields().skip(f1 + 1).map(move |(f2, n2)| (f1, n1, f2, n2)))
        .flat_map(|(f1, n1, f2, n2)| {
            (0..n1).flat_map(move |c1| (0..n2).map(move |c2| (f1, c1, f2, c2)))
        })
        .collect();
    let mut out = Vec::new();
    while let Some(&(f1, c1, f2, c2)) = uncovered.first() {
        let mut row = vec![usize::MAX; counts.len()];
        (row[f1], row[f2]) = (c1, c2);
        for f in (0..counts.len()).filter(|&f| f != f1 && f != f2) {
            let start = rng.below(u32::try_from(counts[f]).unwrap_or(1)) as usize;
            let best = (0..counts[f])
                .map(|k| (start + k) % counts[f])
                .max_by_key(|&c| gain(&row, f, c, &uncovered))
                .unwrap_or(0);
            row[f] = best;
        }
        for (g, &cg) in row.iter().enumerate() {
            for (h, &ch) in row.iter().enumerate().skip(g + 1) {
                uncovered.remove(&(g, cg, h, ch));
            }
        }
        out.push(row);
    }
    out
}

/// The pairs not yet covered that the class `c` of the field `f` covers with the fields of `row` chosen so far.
fn gain(
    row: &[usize],
    f: usize,
    c: usize,
    uncovered: &BTreeSet<(usize, usize, usize, usize)>,
) -> usize {
    let pair = |g: usize, cg: usize| if g < f { (g, cg, f, c) } else { (f, c, g, cg) };
    row.iter()
        .enumerate()
        .filter(|&(g, &cg)| cg != usize::MAX && g != f && uncovered.contains(&pair(g, cg)))
        .count()
}

/// A random row of `rule`'s field classes.
pub(crate) fn random_row(rng: &mut Rng, rule: &Rule) -> Vec<usize> {
    rule.fields()
        .iter()
        .map(|(_, kind, bits)| {
            rng.below(u32::try_from(kind.classes(bits.len())).unwrap_or(1)) as usize
        })
        .collect()
}

/// A value of `kind`'s class `class` for a field of `width` bits; with a shift, its amount too.
fn value(rng: &mut Rng, kind: Kind, width: usize, class: usize) -> (u32, Option<u32>) {
    let ones = (1u32 << width) - 1;
    let pick = |rng: &mut Rng, values: &[u32]| rng.pick(values);
    let v = match kind {
        Kind::Reg if width == 4 => match class {
            0 => rng.below(8),
            1 => 8 + rng.below(5),
            c => 11 + u32::try_from(c).unwrap_or(0),
        },
        Kind::Reg | Kind::Amount => rng.below(ones + 1),
        Kind::Cond => u32::try_from(class).unwrap_or(0),
        Kind::Shift(_) => {
            let any = 1 + rng.below(30);
            let amount = pick(rng, &[1, 31, any]);
            let shift = u32::try_from(class / 2).unwrap_or(0);
            return (
                shift,
                Some(if class.is_multiple_of(2) { 0 } else { amount }),
            );
        }
        Kind::ModImm => {
            let any = 1 + rng.below(254);
            let byte = pick(rng, &[1, 0x80, 0xFF, any]);
            match class {
                c @ 0..=3 => u32::try_from(c).unwrap_or(0) << 8 | byte,
                _ => (8 + rng.below(24)) << 7 | rng.below(128),
            }
        }
        Kind::Imm => match class {
            0 => 0,
            1 => ones,
            _ => 1 + rng.below(ones - 1),
        },
        Kind::List => match class {
            0 => 1 << rng.below(u32::try_from(width).unwrap_or(1)),
            1 => ones,
            _ => rng.below(ones + 1),
        },
        Kind::Values(values) => values[class],
        Kind::Mask => {
            let mark = 1 << (3 - u32::try_from(class).unwrap_or(0));
            rng.below(16) & !(2 * mark - 1) | mark
        }
    };
    (v, None)
}

/// A word of `rule`'s pattern with its fields in the classes of `row`.
pub(crate) fn word(rng: &mut Rng, rule: &Rule, row: &[usize]) -> u32 {
    let fields = rule.fields();
    let (_, _, mut word) = fixed(rule.pattern);
    let mut shift = None;
    for (&(_, kind, bits), &class) in fields.iter().zip(row) {
        let (v, amount) = value(rng, kind, bits.len(), class);
        if let (Kind::Shift(letter), Some(amount)) = (kind, amount) {
            shift = Some((letter, amount));
        }
        if kind != Kind::Amount {
            word |= bits.deposit(v);
        }
    }
    // A shift's amount is its, not the amount field's own draw.
    for &(letter, _, bits) in &fields {
        if let Some((_, amount)) = shift.filter(|&(a, _)| a == letter) {
            word |= bits.deposit(amount);
        }
    }
    word
}

/// What the tables find for `insn`.
fn found(insn: Insn) -> Option<(usize, usize)> {
    match insn {
        Insn::Narrow(hw) => TABLES.find16(hw),
        Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
    }
}

/// A case of the encoding `encoding` of `class` at `position`, its fields in the classes of `row` (in random ones,
/// drawn again for each word, for `None`), or `None` if [`REDRAWS`] words found none the tables give this encoding
/// and the rules let stand there.
pub(crate) fn draw_row(
    rng: &mut Rng,
    class: Class,
    encoding: usize,
    position: Position,
    row: Option<&[usize]>,
) -> Option<Case> {
    let (insn, rule) = match (class, class.rule(encoding)) {
        (Class::Described(i), Some(rule)) => {
            let (width, ..) = fixed(rule.pattern);
            let mut drawn = || {
                let row = row.map_or_else(|| random_row(rng, rule), <[usize]>::to_vec);
                Insn::from_word(word(rng, rule, &row), width == 32)
            };
            let insn = (0..REDRAWS).map(|_| drawn()).find(|&insn| {
                found(insn) == Some((i, encoding))
                    && allowed(rule, Fields::new(insn.word(), rule.pattern), position)
            })?;
            (insn, Some(rule))
        }
        _ => (undefined(rng, encoding == 1), None),
    };
    let (state, keep) = state(rng, insn, rule, position);
    Some(Case {
        encoding: class.encodings()[encoding],
        insn,
        state,
        keep,
    })
}

/// A word the tables don't decode, 16 or 32 bits, and no instruction the oracles implement ([`foreign`]): drawn
/// until one is, which a few draws find (most of the 32-bit space is undecoded).
fn undefined(rng: &mut Rng, wide: bool) -> Insn {
    loop {
        let insn = if wide {
            // A first halfword of 0b11101 to 0b11111 in its top five bits.
            let hw1 = (0b11101 + rng.below(3)) << 11 | rng.below(0x800);
            Insn::from_word(hw1 << 16 | rng.below(0x1_0000), true)
        } else {
            Insn::from_word(rng.below(0xE800), false)
        };
        if found(insn).is_none() && !foreign(insn) {
            return insn;
        }
    }
}

/// The instructions the oracles implement and the tables leave out: SG, BXNS, and BLXNS, the Security Extension's,
/// and TT and TTT, which need none [DDI0553 rB.z §C2.4.254].
fn foreign(insn: Insn) -> bool {
    let w = insn.word();
    match insn {
        Insn::Narrow(_) => w & 0xFF07 == 0x4704,
        Insn::Wide(..) => w == 0xE97F_E97F || w & 0xFFF0_F03F == 0xE840_F000,
    }
}

/// The outcome the undefined word `insn` must have: NOCP in the coprocessor space (`hw1` 111x 11xx, but `hw1[9:8]`
/// 11, the MVE's vector instructions [DDI0553 rB.z §C2.3.1]), else UNDEFINSTR. A word the oracles agree on another
/// outcome isn't stored, as a case whose agreed outcome isn't the one its rule sets (`rules::Ruling`); the undefined
/// class has no rule, so the two checks stay apart.
pub(crate) fn undefined_outcome(insn: Insn) -> Exception {
    match insn {
        Insn::Wide(hw1, _) if hw1 & 0xEC00 == 0xEC00 && hw1 & 0x0300 != 0x0300 => Exception::NoCp,
        _ => Exception::UndefInstr,
    }
}

/// Whether `insn` of `rule` from `state` is a store-exclusive to an address that isn't a multiple of its size, and
/// isn't skipped by its condition: UNALIGNED, the alignment check before the monitor's [DDI0553 rB.z §E2.1.125
/// p.1976, which §C2.4.218-220 p.898-902 and §C2.4.230-232 p.924-928 call; §B7.6 p.228 RCWNS]. Both oracles check the
/// monitor first and complete.
pub(crate) fn unaligned_store_exclusive(rule: &Rule, insn: Insn, state: &State) -> bool {
    let Monitor::Store { size, imm } = rule.roles.monitor else {
        return false;
    };
    let addr = store_address(Fields::new(insn.word(), rule.pattern), imm, &state.regs);
    !addr.is_multiple_of(u32::from(size)) && condition_passed(state.xpsr)
}

/// The address of a store-exclusive, its offset in words in the field `imm`.
fn store_address(f: Fields, imm: Option<char>, regs: &[u32; 16]) -> u32 {
    regs[f.get('n') as usize].wrapping_add(imm.map_or(0, |c| f.get(c) * 4))
}

/// `ConditionPassed()` of an instruction that isn't a branch, from the flags and ITSTATE of `xpsr` [DDI0553 rB.z
/// §C1.3.2 p.462, §E2.1.56 p.1945-1946].
fn condition_passed(xpsr: u32) -> bool {
    if xpsr & 0x0600_FC00 == 0 {
        return true; // no IT block
    }
    let flag = |bit: u32| xpsr >> bit & 1 == 1;
    let (n, z, c, v) = (flag(31), flag(30), flag(29), flag(28));
    // IT[7:5], the base condition, and IT[4], the inversion.
    let holds = match xpsr >> 13 & 0b111 {
        0 => z,
        1 => c,
        2 => n,
        3 => v,
        4 => c && !z,
        5 => n == v,
        6 => n == v && !z,
        _ => return true,
    };
    holds != flag(12)
}

/// Small index values: 0 to 32, and small negatives.
const SMALL_INDEX: [u32; 16] = [
    0,
    1,
    2,
    3,
    4,
    7,
    8,
    16,
    31,
    32,
    0xFFFF_FFFF,
    0xFFFF_FFFE,
    0xFFFF_FFFC,
    0xFFFF_FFF8,
    0xFFFF_FFE0,
    5,
];

/// The state of `insn` at `position` with the roles of `rule`, and the registers that hold addresses.
fn state(
    rng: &mut Rng,
    insn: Insn,
    rule: Option<&Rule>,
    position: Position,
) -> (State, Vec<usize>) {
    let mut regs = [0u32; 16];
    for r in regs.iter_mut().take(15) {
        *r = rng.operand();
    }
    let stack = |rng: &mut Rng| layout::STACK + 0x600 + 4 * rng.below(0x100);
    let (msp, psp, control) = (stack(rng), stack(rng), rng.below(4));
    regs[13] = if control & SPSEL == 0 { msp } else { psp };
    let roles = rule.map_or(crate::rules::PLAIN, |r| r.roles);
    let f = Fields::new(insn.word(), rule.map_or("", |r| r.pattern));
    let pc = layout::CODE + 0x2000 + 2 * rng.below((layout::CODE_SIZE - 0x4000) / 2);
    regs[15] = if (roles.pc_aligned)(f) { pc & !3 } else { pc };
    let keep = apply(rng, &roles, f, &mut regs);
    let exclusive = monitor(rng, &roles, f, &regs);
    let flags = rng.next_u32() & 0xF80F_0000;
    let it = itstate(rng, position);
    let state = State {
        regs,
        xpsr: flags | XPSR_T | (it & 0b11) << 25 | (it >> 2) << 10,
        msp,
        psp,
        primask: 0,
        faultmask: 0,
        basepri: rng.below(16) << 4,
        control,
        mem: Vec::new(),
        exclusive,
    };
    (state, keep)
}

/// The register `c` of `f` if it's one the state draws: R0 to R12 and LR.
fn operand(f: Fields, c: Option<char>) -> Option<usize> {
    let n = f.get(c?) as usize;
    (n < 13 || n == 14).then_some(n)
}

/// Gives the registers their roles; the registers that hold addresses.
fn apply(rng: &mut Rng, roles: &Roles, f: Fields, regs: &mut [u32; 16]) -> Vec<usize> {
    let mut keep = Vec::new();
    if let Some(n) = operand(f, roles.index) {
        regs[n] = rng
            .pick(&SMALL_INDEX)
            .wrapping_add(rng.below(2) * rng.below(64));
        keep.push(n);
    }
    if let Some(n) = operand(f, roles.base) {
        let p = layout::DATA + 0x6000 + rng.below(0x4000);
        regs[n] = if rng.chance(90) { p & !3 } else { p };
        keep.push(n);
    }
    if let Some(n) = operand(f, roles.target) {
        regs[n] = (layout::CODE + 2 * rng.below(layout::CODE_SIZE / 2)) | u32::from(rng.chance(90));
        keep.push(n);
    }
    if let Some(n) = operand(f, roles.aligned) {
        regs[n] &= !3;
    }
    (roles.fix)(f, regs);
    keep
}

/// The monitor of the drawn state.
fn monitor(rng: &mut Rng, roles: &Roles, f: Fields, regs: &[u32; 16]) -> Option<Exclusive> {
    match roles.monitor {
        Monitor::Open => None,
        Monitor::Store { size, imm } => {
            operand(f, Some('n'))?;
            let addr = store_address(f, imm, regs);
            (rng.chance(70) && addr.is_multiple_of(u32::from(size)))
                .then_some(Exclusive { addr, size })
        }
        Monitor::Anywhere => {
            let size = rng.pick(&[1u8, 2, 4]);
            let addr = (layout::DATA + rng.below(layout::DATA_SIZE)) & !(u32::from(size) - 1);
            rng.chance(70).then_some(Exclusive { addr, size })
        }
    }
}

#[cfg(test)]
mod tests;
