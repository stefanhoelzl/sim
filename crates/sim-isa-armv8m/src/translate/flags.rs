//! The flags within a block: N, Z, C, and V each in EFLAGS (SF, ZF, CF, OF), in its state word, in both, or a
//! constant; C normal or inverted in CF (after `sub` and `cmp`, CF is NOT C). A flag setter is the only code that
//! changes EFLAGS through `x86!`; the emitter's own checks (memory, conditions from the state words) store the flags
//! first. Every exit stores them all.

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::{HostFlags, HostReg};

use super::effects::Flags;
use super::emitter::{Emitter, FlagScope, Rd, asm};
use super::flag_word::{FlagWord, HostFlag};
use crate::Armv8mState;
use crate::it::{Cond, Test};

/// Where a flag's value is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Loc {
    /// In its state word.
    #[default]
    Mem,
    /// In EFLAGS only.
    Host,
    /// In both.
    Both,
    /// A constant, in neither.
    Const(bool),
}

/// The bit of a boundary's word that says whether CF holds NOT C, above the places.
const INVERTED_AT: u32 = 8;

/// The flags' places, in the order N, Z, C, V, and whether CF holds NOT C.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tracker {
    loc: [Loc; 4],
    inverted: bool,
}

impl Tracker {
    /// The places as the bits of a boundary's word: two for each flag, 0 in its word, 1 in EFLAGS alone, 2 and 3 the
    /// constants 0 and 1; then whether CF holds NOT C.
    pub(super) fn word(self) -> u32 {
        let places = self.loc.iter().rev().fold(0, |word, loc| {
            let place = match loc {
                Loc::Mem | Loc::Both => 0,
                Loc::Host => 1,
                Loc::Const(value) => 2 + u32::from(*value),
            };
            word << 2 | place
        });
        places | u32::from(self.inverted) << INVERTED_AT
    }

    /// The tracker whose places are those of the word `word`.
    pub(super) fn at(word: u32) -> Self {
        Self {
            loc: core::array::from_fn(|i| match word >> (2 * i) & 3 {
                0 => Loc::Mem,
                1 => Loc::Host,
                constant => Loc::Const(constant == 3),
            }),
            inverted: word >> INVERTED_AT & 1 == 1,
        }
    }

    /// Writes the flags that aren't in their words into `state`, EFLAGS holding `host`.
    pub(super) fn stopped(self, state: &mut Armv8mState, host: HostFlags) {
        let carry = host.carry() != self.inverted;
        let host = [host.sign(), host.zero(), carry, host.overflow()];
        let fields = [&mut state.n, &mut state.z, &mut state.c, &mut state.v];
        for ((field, loc), host) in fields.into_iter().zip(self.loc).zip(host) {
            match loc {
                Loc::Mem | Loc::Both => {}
                Loc::Host => *field = u32::from(host),
                Loc::Const(value) => *field = u32::from(value),
            }
        }
    }

    /// The host flags the code of these places goes on with from `state`, the flags in their words: all of them, whichever
    /// the code reads there; none if a flag isn't the constant the code takes it for.
    pub(super) fn resumed(self, state: &Armv8mState) -> Option<HostFlags> {
        let flags = [state.n, state.z, state.c, state.v].map(|word| word != 0);
        let holds = self
            .loc
            .into_iter()
            .zip(flags)
            .all(|(loc, flag)| match loc {
                Loc::Const(value) => flag == value,
                Loc::Mem | Loc::Host | Loc::Both => true,
            });
        let [n, z, c, v] = flags;
        holds.then(|| HostFlags::of([c != self.inverted, z, n, v]))
    }

    /// After an instruction that changes EFLAGS: what was there is gone, the state words hold it.
    pub(super) fn forget_host(&mut self) {
        for loc in &mut self.loc {
            if matches!(loc, Loc::Host | Loc::Both) {
                *loc = Loc::Mem;
            }
        }
    }
}

/// Where a logic instruction's carry comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carry {
    /// C keeps its value.
    Unchanged,
    /// CF of the flag setter's code.
    FromHost,
    /// A constant: the carry of a modified immediate [DDI0553 rB.z §E2.1.399 p.2078].
    Constant(bool),
    /// The flag setter's code stores it in its state word (`setc`): the carry of a shifted operand, which the
    /// logic operation after it would overwrite in CF.
    Stored,
}

/// What a flag setter writes, and from where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FlagKind {
    /// N, Z, C, V of an `add`.
    Add,
    /// N, Z, C, V of a `sub` or `cmp`: CF is NOT C.
    Sub,
    /// N, Z, C, V of an `adc`: the setter puts C into CF first (ADC [DDI0553 rB.z §C2.4.1 p.528]).
    AddCarryIn,
    /// N, Z, C, V of an `sbb`: the setter puts NOT C into CF first, and CF is NOT C after it (SBC, x - y - NOT C
    /// [DDI0553 rB.z §C2.4.174 p.835]).
    SubCarryIn,
    /// N and Z from SF and ZF, C by `carry`; V keeps its value.
    Logic {
        /// Where C comes from.
        carry: Carry,
    },
}

impl FlagKind {
    /// The flags it writes.
    const fn written(self) -> Flags {
        match self {
            Self::Add | Self::Sub | Self::AddCarryIn | Self::SubCarryIn => Flags::ALL,
            Self::Logic {
                carry: Carry::Unchanged,
            } => Flags::N.or(Flags::Z),
            Self::Logic { .. } => Flags::N.or(Flags::Z).or(Flags::C),
        }
    }
}

/// The x86 condition code where a test holds; a jump takes it or its negation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cc {
    E,
    Ne,
    B,
    Ae,
    S,
    O,
    A,
    Ge,
    G,
}

/// `ConditionHolds` of `test` for the flags N, Z, C, V [DDI0553 rB.z §E2.1.56 p.1945], before its inversion.
pub(crate) const fn holds(test: Test, [n, z, c, v]: [bool; 4]) -> bool {
    match test {
        Test::Eq => z,
        Test::Cs => c,
        Test::Mi => n,
        Test::Vs => v,
        Test::Hi => c && !z,
        Test::Ge => n == v,
        Test::Gt => !z && n == v,
    }
}

/// The flags a test reads.
const fn reads(test: Test) -> Flags {
    match test {
        Test::Eq => Flags::Z,
        Test::Cs => Flags::C,
        Test::Mi => Flags::N,
        Test::Vs => Flags::V,
        Test::Hi => Flags::C.or(Flags::Z),
        Test::Ge => Flags::N.or(Flags::V),
        Test::Gt => Flags::N.or(Flags::Z).or(Flags::V),
    }
}

/// The state words of the flags N, Z, C, V.
const FLAGS: [FlagWord; 4] = [FlagWord::N, FlagWord::Z, FlagWord::C, FlagWord::V];

impl Emitter<'_> {
    /// Flag `i` into its state word, if it isn't there.
    fn store_flag(&mut self, i: usize) {
        let word = FLAGS[i];
        match (self.flags.loc[i], i, self.flags.inverted) {
            (Loc::Host, 0, _) => word.store_host(self, HostFlag::Sign),
            (Loc::Host, 1, _) => word.store_host(self, HostFlag::Zero),
            (Loc::Host, 2, true) => word.store_host(self, HostFlag::NotCarry),
            (Loc::Host, 2, false) => word.store_host(self, HostFlag::Carry),
            (Loc::Host, _, _) => word.store_host(self, HostFlag::Overflow),
            (Loc::Const(b), _, _) => word.store_constant(self, i8::from(b)),
            (Loc::Mem | Loc::Both, _, _) => return,
        }
        self.flags.loc[i] = match self.flags.loc[i] {
            Loc::Host => Loc::Both,
            _ => Loc::Mem,
        };
    }

    /// Every flag in its state word.
    pub(super) fn store_all(&mut self) {
        for i in 0..4 {
            self.store_flag(i);
        }
    }

    /// Every flag into its state word, for code that reads them all from there: MRS of the APSR.
    pub(crate) fn flags_into_words(&mut self) {
        self.note_reads(Flags::ALL);
        self.store_all();
    }

    /// After code that wrote every flag into its state word (MSR of the APSR): each flag is there only, and the
    /// host flags hold none.
    pub(crate) fn flags_from_words(&mut self) {
        self.note_writes(Flags::ALL);
        self.flags = Tracker::default();
    }

    /// Before the emitter's own code that changes EFLAGS: the flags only there go to their words.
    pub(super) fn clobber(&mut self) {
        for i in 0..4 {
            if self.flags.loc[i] == Loc::Host {
                self.store_flag(i);
            }
        }
        self.flags.forget_host();
    }

    /// Writes the flags of `kind` with the code `f` writes: the only place where `x86!` may change EFLAGS. Before
    /// it, the flags the kind keeps go to their words.
    pub(crate) fn set_flags(&mut self, kind: FlagKind, f: impl FnOnce(&mut FlagScope<'_, '_>)) {
        self.before_flags(kind);
        match kind {
            FlagKind::AddCarryIn => self.carry_in(false),
            FlagKind::SubCarryIn => self.carry_in(true),
            _ => {}
        }
        f(&mut FlagScope(self));
        self.after_flags(kind);
    }

    /// The scope where `x86!` may write an instruction that changes the host flags but no Arm flag (`lzcnt`, `div`,
    /// `idiv`, `test` and `jz`, `ror` by `cl`, the logic and the subtraction of an instruction that sets no flag).
    /// Before it, the flags only in EFLAGS go to their words, as before a memory access.
    pub(crate) fn clobbers_flags(&mut self, f: impl FnOnce(&mut FlagScope<'_, '_>)) {
        self.clobber();
        f(&mut FlagScope(self));
    }

    /// [`Emitter::clobbers_flags`] with C in CF first, or NOT C if `inverted`: an ADC or SBC that sets no flag.
    pub(crate) fn clobbers_flags_with_carry(
        &mut self,
        inverted: bool,
        f: impl FnOnce(&mut FlagScope<'_, '_>),
    ) {
        self.clobber();
        self.carry_in(inverted);
        f(&mut FlagScope(self));
    }

    /// C into CF, or NOT C if `inverted`, from wherever C is: no code if CF holds it already.
    fn carry_in(&mut self, inverted: bool) {
        self.note_reads(Flags::C);
        match self.flags.loc[2] {
            Loc::Host | Loc::Both if self.flags.inverted == inverted => {}
            Loc::Host | Loc::Both => asm!(self; cmc),
            Loc::Mem => {
                FlagWord::C.compare(&mut FlagScope(self), 1);
                if !inverted {
                    asm!(self; cmc);
                }
            }
            Loc::Const(c) if c == inverted => asm!(self; clc),
            Loc::Const(_) => asm!(self; stc),
        }
    }

    /// The constant flags of a move of a constant: N and Z, and C unless `c` is `None`; V kept. No code.
    pub(crate) fn set_constant_flags(&mut self, n: bool, z: bool, c: Option<bool>) {
        let written = Flags::N
            .or(Flags::Z)
            .or(if c.is_some() { Flags::C } else { Flags::NONE });
        self.note_writes(written);
        self.flags.loc[0] = Loc::Const(n);
        self.flags.loc[1] = Loc::Const(z);
        if let Some(c) = c {
            self.flags.loc[2] = Loc::Const(c);
        }
    }

    /// Before a flag setter of `kind`: the flags it keeps that are only in EFLAGS go to their words.
    fn before_flags(&mut self, kind: FlagKind) {
        let written = kind.written();
        self.note_writes(written);
        for (i, flag) in Flags::EACH.into_iter().enumerate() {
            if !written.contains(flag) && self.flags.loc[i] == Loc::Host {
                self.store_flag(i);
            }
        }
    }

    /// After a flag setter of `kind`: the flags it wrote in EFLAGS, the others in their words.
    fn after_flags(&mut self, kind: FlagKind) {
        let written = kind.written();
        for (i, flag) in Flags::EACH.into_iter().enumerate() {
            if written.contains(flag) {
                self.flags.loc[i] = Loc::Host;
            } else if matches!(self.flags.loc[i], Loc::Host | Loc::Both) {
                self.flags.loc[i] = Loc::Mem;
            }
        }
        match kind {
            FlagKind::Logic {
                carry: Carry::Constant(c),
            } => self.flags.loc[2] = Loc::Const(c),
            FlagKind::Logic {
                carry: Carry::Stored,
            } => self.flags.loc[2] = Loc::Mem,
            _ if written.contains(Flags::C) => {
                self.flags.inverted = matches!(kind, FlagKind::Sub | FlagKind::SubCarryIn);
            }
            _ => {}
        }
    }

    /// APSR.C, 0 or 1, in a scratch register.
    pub(crate) fn carry(&mut self) -> Rd {
        let s = self.scratch();
        self.carry_into(s);
        s
    }

    /// APSR.C, 0 or 1, into the scratch register `s`.
    pub(crate) fn carry_into(&mut self, s: Rd) {
        self.note_reads(Flags::C);
        match (self.flags.loc[2], self.flags.inverted) {
            (Loc::Host, true) => asm!(self; setnc Rb(s.id()) ; movzx Rd(s.id()), Rb(s.id())),
            (Loc::Host, false) => asm!(self; setc Rb(s.id()) ; movzx Rd(s.id()), Rb(s.id())),
            (Loc::Const(b), _) => asm!(self; mov Rd(s.id()), i32::from(b)),
            (Loc::Mem | Loc::Both, _) => FlagWord::C.load(self, s),
        }
    }

    /// Jumps to `label` unless `test`, inverted if `inverted`, holds.
    pub(super) fn jump_unless(&mut self, test: Test, inverted: bool, label: DynamicLabel) {
        let need = reads(test);
        self.note_reads(need);
        let loc = self.flags.loc;
        let mut locs = Flags::EACH
            .into_iter()
            .zip(loc)
            .filter_map(|(f, l)| need.contains(f).then_some(l));
        if locs.clone().all(|l| matches!(l, Loc::Const(_))) {
            let k = self.flags.loc.map(|l| l == Loc::Const(true));
            if holds(test, k) == inverted {
                asm!(self; jmp =>label);
            }
        } else if locs.all(|l| matches!(l, Loc::Host | Loc::Both)) {
            let cc = self.host_cc(test);
            self.jump_if(cc, inverted, label);
        } else {
            self.store_all();
            self.test_words(test, inverted, label);
            self.flags.forget_host();
        }
    }

    /// The condition code where `test` holds of EFLAGS; HI needs C inverted, which a `cmc` makes.
    fn host_cc(&mut self, test: Test) -> Cc {
        match test {
            Test::Eq => Cc::E,
            Test::Cs if self.flags.inverted => Cc::Ae,
            Test::Cs => Cc::B,
            Test::Mi => Cc::S,
            Test::Vs => Cc::O,
            Test::Hi => {
                if !self.flags.inverted {
                    asm!(self; cmc);
                    self.flags.inverted = true;
                }
                Cc::A
            }
            Test::Ge => Cc::Ge,
            Test::Gt => Cc::G,
        }
    }

    /// Jumps to `label` unless `test`, inverted if `inverted`, holds of the state words. Clobbers rax, rcx.
    fn test_words(&mut self, test: Test, inverted: bool, label: DynamicLabel) {
        let [n, z, c, v] = FLAGS;
        let (eax, ecx) = (Rd(HostReg::Rax), Rd(HostReg::Rcx));
        let mut scope = FlagScope(self);
        // Each sets ZF where the test fails (one flag, HI) or holds (GE, GT).
        let cc = match test {
            Test::Eq | Test::Cs | Test::Mi | Test::Vs => {
                [z, c, n, v][test as usize].compare(&mut scope, 0);
                Cc::Ne
            }
            Test::Hi => {
                c.load(&mut scope, eax);
                z.load(&mut scope, ecx);
                asm!(self ; xor ecx, 1 ; and eax, ecx);
                Cc::Ne
            }
            Test::Ge | Test::Gt => {
                n.load(&mut scope, eax);
                v.xor_into_al(&mut scope);
                if test == Test::Gt {
                    z.or_into_al(&mut scope);
                }
                Cc::E
            }
        };
        self.jump_if(cc, inverted, label);
    }

    /// Jumps to `label` where the test whose code is `cc` holds (`holds`) or fails (`!holds`).
    fn jump_if(&mut self, cc: Cc, holds: bool, label: DynamicLabel) {
        match (cc, holds) {
            (Cc::E, true) | (Cc::Ne, false) => asm!(self; je =>label),
            (Cc::E, false) | (Cc::Ne, true) => asm!(self; jne =>label),
            (Cc::B, true) | (Cc::Ae, false) => asm!(self; jb =>label),
            (Cc::B, false) | (Cc::Ae, true) => asm!(self; jae =>label),
            (Cc::S, true) => asm!(self; js =>label),
            (Cc::S, false) => asm!(self; jns =>label),
            (Cc::O, true) => asm!(self; jo =>label),
            (Cc::O, false) => asm!(self; jno =>label),
            (Cc::A, true) => asm!(self; ja =>label),
            (Cc::A, false) => asm!(self; jbe =>label),
            (Cc::Ge, true) => asm!(self; jge =>label),
            (Cc::Ge, false) => asm!(self; jl =>label),
            (Cc::G, true) => asm!(self; jg =>label),
            (Cc::G, false) => asm!(self; jle =>label),
        }
    }
}

/// The flags the test of `cond` reads; none for AL.
pub(crate) fn cond_reads(cond: Cond) -> Flags {
    cond.test().map_or(Flags::NONE, reads)
}
