//! The flags within a block: N, Z, C, and V each in EFLAGS (SF, ZF, CF, OF), in its state word, in both, a constant, or
//! dropped; C normal or inverted in CF (after `sub` and `cmp`, CF is NOT C). A flag setter is the only code that
//! changes EFLAGS through `x86!`; the emitter's own checks (memory, conditions from the state words) store the flags
//! first. Every exit stores them all.
//!
//! What changes EFLAGS stores the flags that are only there and that the instruction keeps ([`Keep`]): the others no later
//! instruction reads, and the code drops them (specs/planned/lean-code/less-code.md). A flag-clobbering scope that keeps
//! C alone saves it in a free scratch register's low byte and puts it back into CF after its body
//! (specs/planned/lean-code/flags-in-registers.md).

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::__private::enc::Index;
use sim::HostFlags;

use super::effects::Flags;
use super::emitter::{Emitter, FlagScope, Rd, asm};
use super::flag_word::{FlagWord, HostFlag};
use crate::Armv8mState;
use crate::it::{Cond, Test};

/// The flags the code keeps at an instruction: what changes EFLAGS stores no other.
#[derive(Clone, Copy, Debug)]
pub(super) struct Keep {
    /// While it is written: those kept behind it, and those it reads.
    pub(super) during: Flags,
    /// Behind it: those a later instruction reads, every one if it may leave the block.
    pub(super) after: Flags,
}

impl Keep {
    /// Every flag.
    pub(super) const ALL: Self = Self {
        during: Flags::ALL,
        after: Flags::ALL,
    };
}

/// Where the value of a flag the code holds is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// In its state word.
    Mem,
    /// In EFLAGS only.
    Host,
    /// In both.
    Both,
    /// A constant, in neither.
    Const(bool),
}

/// Where a flag is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loc {
    /// At a place.
    At(Place),
    /// Nowhere: no later instruction reads it before one writes it.
    Dropped,
}

impl Default for Loc {
    /// In its state word.
    fn default() -> Self {
        Self::At(Place::Mem)
    }
}

impl Loc {
    /// In EFLAGS only.
    const HOST: Self = Self::At(Place::Host);

    /// The place of a flag the code reads, stores, or joins.
    fn place(self) -> Place {
        let place = match self {
            Self::At(place) => Some(place),
            Self::Dropped => None,
        };
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: dropped-flag-unread (no instruction reads a flag the code dropped)"
        )]
        place.expect("a flag that is read isn't dropped")
    }

    /// After an instruction that changes EFLAGS: what was there is gone. The state words hold what was in both; a flag
    /// that was only in EFLAGS is dropped.
    const fn without_host(self) -> Self {
        match self {
            Self::At(Place::Both) => Self::At(Place::Mem),
            Self::At(Place::Host) => Self::Dropped,
            loc => loc,
        }
    }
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
    /// The places as the bits of a boundary's word: two for each flag, 0 in its word or dropped, which a boundary that
    /// completes a state never has and one that a run goes on from doesn't need, 1 in EFLAGS alone, 2 and 3 the constants 0
    /// and 1; then whether CF holds NOT C.
    pub(super) fn word(self) -> u32 {
        let places = self.loc.iter().rev().fold(0, |word, loc| {
            let place = match loc {
                Loc::At(Place::Mem | Place::Both) | Loc::Dropped => 0,
                Loc::At(Place::Host) => 1,
                Loc::At(Place::Const(value)) => 2 + u32::from(*value),
            };
            word << 2 | place
        });
        places | u32::from(self.inverted) << INVERTED_AT
    }

    /// The tracker whose places are those of the word `word`.
    pub(super) fn at(word: u32) -> Self {
        Self {
            loc: core::array::from_fn(|i| match word >> (2 * i) & 3 {
                0 => Loc::default(),
                1 => Loc::HOST,
                constant => Loc::At(Place::Const(constant == 3)),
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
                Loc::At(Place::Mem | Place::Both) | Loc::Dropped => {}
                Loc::At(Place::Host) => *field = u32::from(host),
                Loc::At(Place::Const(value)) => *field = u32::from(value),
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
                Loc::At(Place::Const(value)) => flag == value,
                Loc::At(_) | Loc::Dropped => true,
            });
        let [n, z, c, v] = flags;
        holds.then(|| HostFlags::of([c != self.inverted, z, n, v]))
    }

    /// After an instruction that changes EFLAGS, the flags to keep stored before it.
    pub(super) fn forget_host(&mut self) {
        self.loc = self.loc.map(Loc::without_host);
    }

    /// Whether a flag is dropped: the state of a boundary here isn't whole.
    pub(super) fn dropped(self) -> bool {
        self.loc.contains(&Loc::Dropped)
    }

    /// The flags' places and whether CF holds NOT C, where two paths join: neither has dropped a flag.
    pub(super) fn joined(self) -> ([Place; 4], bool) {
        (self.loc.map(Loc::place), self.inverted)
    }
}

/// Where a logic instruction's carry comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carry {
    /// C keeps its value.
    Unchanged,
    /// CF of the flag setter's code.
    FromHost,
    /// The instruction writes C, which no later one reads: no code.
    Dead,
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
        let place = self.flags.loc[i].place();
        match (place, i, self.flags.inverted) {
            (Place::Host, 0, _) => word.store_host(self, HostFlag::Sign),
            (Place::Host, 1, _) => word.store_host(self, HostFlag::Zero),
            (Place::Host, 2, true) => word.store_host(self, HostFlag::NotCarry),
            (Place::Host, 2, false) => word.store_host(self, HostFlag::Carry),
            (Place::Host, _, _) => word.store_host(self, HostFlag::Overflow),
            (Place::Const(b), _, _) => word.store_constant(self, i8::from(b)),
            (Place::Mem | Place::Both, _, _) => return,
        }
        self.flags.loc[i] = Loc::At(match place {
            Place::Host => Place::Both,
            _ => Place::Mem,
        });
    }

    /// The flags of `flags` that are only in EFLAGS into their state words.
    fn store_host_flags(&mut self, flags: Flags) {
        for (i, flag) in Flags::EACH.into_iter().enumerate() {
            if self.flags.loc[i] == Loc::HOST && flags.contains(flag) {
                self.store_flag(i);
            }
        }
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

    /// Whether code may change EFLAGS without a store: no flag to keep is only there.
    pub(crate) fn host_flags_free(&self) -> bool {
        Flags::EACH
            .into_iter()
            .zip(self.flags.loc)
            .all(|(flag, loc)| loc != Loc::HOST || !self.keep.during.contains(flag))
    }

    /// Before the emitter's own code that changes EFLAGS: the flags to keep that are only there go to their words.
    pub(super) fn clobber(&mut self) {
        self.store_host_flags(self.keep.during);
        self.flags.forget_host();
    }

    /// Writes the flags of `kind` with the code `f` writes: the only place where `x86!` may change EFLAGS. Before
    /// it, the flags to keep that the kind doesn't write go to their words.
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
    /// Before it, the flags to keep that are only in EFLAGS go to their words, but C, which the scope saves where it can
    /// ([`Emitter::save_carry`]).
    pub(crate) fn clobbers_flags(&mut self, f: impl FnOnce(&mut FlagScope<'_, '_>)) {
        let saved = self.save_carry(self.keep.during);
        self.flags.forget_host();
        f(&mut FlagScope(self));
        self.restore_carry(saved);
    }

    /// [`Emitter::clobbers_flags`] with C in CF first, or NOT C if `inverted`: an ADC or SBC that sets no flag. It takes
    /// C from where it is, then no flag but those read behind the instruction is kept.
    pub(crate) fn clobbers_flags_with_carry(
        &mut self,
        inverted: bool,
        f: impl FnOnce(&mut FlagScope<'_, '_>),
    ) {
        let saved = self.save_carry(self.keep.after);
        self.carry_in(inverted);
        self.flags.forget_host();
        f(&mut FlagScope(self));
        self.restore_carry(saved);
    }

    /// Before a flag-clobbering scope that keeps `keep`: where C is the only flag of `keep` that is only in EFLAGS and a
    /// scratch register is free, C into that register's low byte (`setc`, `setnc` where CF holds NOT C), the register
    /// taken for the scope; else the flags of `keep` that are only in EFLAGS into their words. The scope's code reads and
    /// writes no scratch register but those its instruction took before it (invariant-not-enforced:
    /// scope-writes-taken-scratch).
    fn save_carry(&mut self, keep: Flags) -> Option<Rd> {
        let only_carry = Flags::EACH
            .into_iter()
            .zip(self.flags.loc)
            .all(|(flag, loc)| (loc == Loc::HOST && keep.contains(flag)) == (flag == Flags::C));
        let saved = only_carry.then(|| self.free_scratch()).flatten();
        match saved {
            Some(s) if self.flags.inverted => asm!(self; setnc Rb(s.id())),
            Some(s) => asm!(self; setc Rb(s.id())),
            None => self.store_host_flags(keep),
        }
        saved
    }

    /// After a flag-clobbering scope: C from the low byte of `saved` into CF, normal, and the register free.
    fn restore_carry(&mut self, saved: Option<Rd>) {
        if let Some(s) = saved {
            asm!(self; bt Rd(s.id()), 0);
            self.free(s);
            self.flags.loc[2] = Loc::HOST;
            self.flags.inverted = false;
        }
    }

    /// C into CF, or NOT C if `inverted`, from wherever C is: no code if CF holds it already.
    fn carry_in(&mut self, inverted: bool) {
        self.note_reads(Flags::C);
        match self.flags.loc[2].place() {
            Place::Host | Place::Both if self.flags.inverted == inverted => {}
            Place::Host | Place::Both => asm!(self; cmc),
            Place::Mem => {
                FlagWord::C.compare(&mut FlagScope(self), 1);
                if !inverted {
                    asm!(self; cmc);
                }
            }
            Place::Const(c) if c == inverted => asm!(self; clc),
            Place::Const(_) => asm!(self; stc),
        }
    }

    /// The constant flags of a move of a constant: N and Z, and C unless `c` is `None`; V kept. No code.
    pub(crate) fn set_constant_flags(&mut self, n: bool, z: bool, c: Option<bool>) {
        let written = Flags::N
            .or(Flags::Z)
            .or(if c.is_some() { Flags::C } else { Flags::NONE });
        self.note_writes(written);
        self.flags.loc[0] = Loc::At(Place::Const(n));
        self.flags.loc[1] = Loc::At(Place::Const(z));
        if let Some(c) = c {
            self.flags.loc[2] = Loc::At(Place::Const(c));
        }
    }

    /// Before a flag setter of `kind`: the flags to keep that it doesn't write and are only in EFLAGS go to their words.
    fn before_flags(&mut self, kind: FlagKind) {
        let written = kind.written();
        self.note_writes(written);
        self.store_host_flags(self.keep.during & !written);
    }

    /// After a flag setter of `kind`: the flags it wrote in EFLAGS, the others no longer there.
    fn after_flags(&mut self, kind: FlagKind) {
        let written = kind.written();
        for (i, flag) in Flags::EACH.into_iter().enumerate() {
            self.flags.loc[i] = if written.contains(flag) {
                Loc::HOST
            } else {
                self.flags.loc[i].without_host()
            };
        }
        match kind {
            FlagKind::Logic {
                carry: Carry::Constant(c),
            } => self.flags.loc[2] = Loc::At(Place::Const(c)),
            FlagKind::Logic {
                carry: Carry::Stored,
            } => self.flags.loc[2] = Loc::At(Place::Mem),
            FlagKind::Logic { carry: Carry::Dead } => self.flags.loc[2] = Loc::Dropped,
            _ if written.contains(Flags::C) => {
                self.flags.inverted = matches!(kind, FlagKind::Sub | FlagKind::SubCarryIn);
            }
            _ => {}
        }
    }

    /// Whether the code keeps the C that the instruction writes.
    pub(crate) const fn keeps_carry(&self) -> bool {
        self.keep.after.contains(Flags::C)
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
        match (self.flags.loc[2].place(), self.flags.inverted) {
            (Place::Host, true) => asm!(self; setnc Rb(s.id()) ; movzx Rd(s.id()), Rb(s.id())),
            (Place::Host, false) => asm!(self; setc Rb(s.id()) ; movzx Rd(s.id()), Rb(s.id())),
            (Place::Const(b), _) => asm!(self; mov Rd(s.id()), i32::from(b)),
            (Place::Mem | Place::Both, _) => FlagWord::C.load(self, s),
        }
    }

    /// Jumps to `label` unless `test`, inverted if `inverted`, holds.
    pub(super) fn jump_unless(&mut self, test: Test, inverted: bool, label: DynamicLabel) {
        let need = reads(test);
        self.note_reads(need);
        let loc = self.flags.loc;
        let mut places = Flags::EACH
            .into_iter()
            .zip(loc)
            .filter(|(f, _)| need.contains(*f))
            .map(|(_, l)| l.place());
        if places.clone().all(|place| matches!(place, Place::Const(_))) {
            let k = loc.map(|l| l == Loc::At(Place::Const(true)));
            if holds(test, k) == inverted {
                asm!(self; jmp =>label);
            }
        } else if places.all(|place| matches!(place, Place::Host | Place::Both)) {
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
        let (eax, ecx) = (Rd(Index::RAX), Rd(Index::RCX));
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
