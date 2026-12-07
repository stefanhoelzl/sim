//! The case of a row: its word, and its state, each part of it by a rule of the row's levels and its number.
//!
//! The registers the row sets nothing of hold their markers. The roles, as the decoder's fields and the facts give them: a base at the data
//! window's middle, with its column's offset, or with the access at a page's end; a base that is its own index holds the
//! address divided by 1 + 2^shift; an index of its list; a branch target in the code window with its column's low bits; a
//! value written to SP a multiple of 4; the monitor of a store-exclusive at its own address and size where its column says
//! so. The state an instruction preserves is a function of the row's number ([`preserved`]).

use super::others::xpsr_it;
use super::values::{
    APSRS, EDGES, FUNCTIONS, INDEXES, MARKERS, Memory, PCS, PRIORITIES, TARGET_BITS, TARGETS,
    preserved,
};
use sim_isa_armv8m::fields::FieldKind;

use sim_isa_armv8m::facts::Facts;

use super::typed::Fields;
use super::{Column, Monitor, Plan, Prepared, ROLES, Row, facts};
use crate::cases::{self, Case, Left, Position, condition_passed};
use crate::format::layout;
use crate::format::{Exclusive, SPSEL, State, XPSR_T};

/// The address of an access that crosses no page: a multiple of 8, two bits of its low byte set.
pub(super) const MIDDLE: u32 = layout::DATA + 0x1A58;

/// The last word of a page of 4 KiB.
pub(super) const PAGE_END: u32 = layout::DATA + 0x1FFC;

/// MSP and PSP, different in many bits, a multiple of 8 and one of 4: the stack window's middle, which a load or store at
/// an offset of SP stays around.
const MSP: u32 = layout::STACK + 0x840;
const PSP: u32 = layout::STACK + 0x984;

/// The address of a monitor that no access of its case has.
pub(super) const ELSEWHERE: u32 = layout::DATA + 0x100;

/// What a list below its base (LDMDB, STMDB) adds to the base for its first word, whatever its count: its last but
/// one word at a page's last where the access crosses, in a list of two or more.
const DECREMENT_BEFORE: u32 = 0u32.wrapping_sub(8);

/// R0 to R14 but SP hold their markers, the state what the row `number` gives it ([`preserved`]): N, Z, C, V, Q, GE, SPSEL,
/// nPRIV, BASEPRI, whether MSP and PSP are the same, and the pc, each two bits of which take all four pairs of values in 32 rows, and each register's bits
/// all their values.
pub(crate) fn preserved_state(number: usize) -> State {
    let bit = |k: usize| u32::from(preserved(number, k));
    let bits = |ks: &[usize]| ks.iter().rev().fold(0, |v, &k| v << 1 | bit(k));
    let control = bits(&[10, 21]);
    let mut regs = [0; 16];
    regs[..15].copy_from_slice(&MARKERS);
    let psp = if bit(11) == 1 { MSP } else { PSP };
    regs[13] = if control & SPSEL == 0 { MSP } else { psp };
    regs[15] = PCS[bits(&[14, 22, 29]) as usize];
    State {
        regs,
        // NZCVQ at 31:27, GE at 19:16.
        xpsr: XPSR_T | bits(&[20, 9, 18, 7, 31]) << 27 | bits(&[3, 6, 12, 24]) << 16,
        msp: MSP,
        psp,
        primask: 0,
        faultmask: 0,
        basepri: bits(&[1, 2, 4, 8]) << 4,
        control,
        mem: Vec::new(),
        exclusive: None,
    }
}

/// PRIMASK and FAULTMASK of the rerun of the row `number`.
pub(crate) const fn masks(number: usize) -> (u32, u32) {
    (preserved(number, 13) as u32, preserved(number, 26) as u32)
}

impl Plan {
    /// The case of `row`, `None` if the row doesn't stand at its place. A word that loads the pc from an address that
    /// isn't a multiple of 4, which is UNPREDICTABLE [DDI0553 rB.z §C2.4.78 p.670], gets its base moved so that the
    /// address is one.
    pub(crate) fn case(&self, row: &Row) -> Option<Prepared> {
        self.word(row).map(|_| self.prepare(row))
    }

    /// The case of `row` whatever its word, which the standing predicate doesn't decide: a should-be field at its other
    /// value (specs/planned/hw-oracle/item4.md).
    pub(crate) fn prepare(&self, row: &Row) -> Prepared {
        let insn = row.word;
        let f = self.fields_of(insn.word());
        let mut state = preserved_state(row.number);
        self.state_columns(row, &mut state);
        if cases::needs_aligned_pc(insn) {
            state.regs[15] &= !3;
        }
        // After the state's columns: SP is one of them.
        self.values(row, f, &mut state.regs);
        let facts = self.facts(f);
        let w = (f, facts.as_ref());
        self.roles(row, w, &mut state.regs);
        if let Some(fix) = self.hint.fix {
            fix(f, &mut state.regs);
        }
        state.exclusive = self.monitor(row, w, &state.regs);
        state.xpsr = self.xpsr(row, state.xpsr);
        let case = Case {
            encoding: self.described.name(),
            insn,
            state,
        };
        Prepared {
            case,
            memory: self.memory(row, facts.as_ref()),
            loads_sp: facts::loads_sp(facts.as_ref()),
            masks: self
                .level(row, Column::Masks)
                .and_then(|l| u32::try_from(l).ok())
                .map_or_else(|| masks(row.number), |l| (l & 1, l >> 1)),
        }
    }

    /// The case of the store-exclusive's `row` with the monitor in Exclusive state at its own address, which the runner
    /// sets with a load-exclusive of a byte there (capture-queue item 10), a row of [`Plan::exclusive_rows`]; none of a
    /// word without a store address, which has no such row.
    pub(crate) fn exclusive_case(&self, row: &Row) -> Option<Prepared> {
        let mut prepared = self.prepare(row);
        let f = self.fields_of(row.word.word());
        let regs = &prepared.case.state.regs;
        let addr = self.store_address((f, self.facts(f).as_ref()), regs);
        addr.map(|addr| {
            prepared.case.state.exclusive = Some(Exclusive { addr, size: 1 });
            prepared
        })
    }

    /// The level of the column `c` in `row`.
    fn level(&self, row: &Row, c: Column) -> Option<usize> {
        let place = self.columns.iter().position(|&x| x == c);
        place.map(|i| row.levels[i])
    }

    /// Sets the state that has a column: nPRIV, SPSEL with the stack pointers, BASEPRI, GE, and the pc.
    fn state_columns(&self, row: &Row, state: &mut State) {
        let level = |c| self.level(row, c).and_then(|l| u32::try_from(l).ok());
        if let Some(p) = level(Column::Unprivileged) {
            state.control = state.control & !1 | p;
        }
        if let Some(s) = level(Column::Spsel) {
            // The levels: MSP, PSP, and PSP with MSP the same.
            state.control = state.control & !SPSEL | s.min(1) << 1;
            state.psp = if s == 2 { MSP } else { PSP };
        }
        state.regs[13] = if state.control & SPSEL == 0 {
            state.msp
        } else {
            state.psp
        };
        if let Some(l) = self.level(row, Column::Basepri) {
            state.basepri = PRIORITIES[l];
        }
        if let Some(ge) = level(Column::Ge) {
            state.xpsr = state.xpsr & !0x000F_0000 | ge << 16;
        }
        if let Some(l) = self.level(row, Column::Pc) {
            state.regs[15] = PCS[l];
        }
        if let Some(l) = self.level(row, Column::Apsr) {
            let (nzcvq, ge) = (APSRS[l] >> 4, APSRS[l] & 0xF);
            state.xpsr = state.xpsr & !0xF80F_0000 | nzcvq << 27 | ge << 16;
        }
    }

    /// What memory holds: the branch targets of a load of the pc, the edge or function of a load's column, the bytes no
    /// store writes.
    fn memory(&self, row: &Row, facts: Option<&Facts>) -> Memory {
        let Some(l) = self.level(row, Column::Memory) else {
            return Memory::Store;
        };
        if facts::loads_pc(facts) {
            return TARGETS
                .get(l.wrapping_sub(TARGET_BITS.len()))
                .map_or(Memory::Targets(TARGET_BITS[l % 4]), |t| Memory::Word(t | 1));
        }
        EDGES.get(l).map_or(
            Memory::Function(l.wrapping_sub(EDGES.len()) % FUNCTIONS.len()),
            |e| Memory::Word(e.value),
        )
    }

    /// Sets the registers of the value columns, the first column of a register winning.
    fn values(&self, row: &Row, f: Fields, regs: &mut [u32; 16]) {
        let mut set = Vec::new();
        for (column, &l) in self.columns.iter().zip(&row.levels) {
            let Column::Value(c) = *column else {
                continue;
            };
            let r = f.get(c) as usize;
            if r == 13 || r == 15 || set.contains(&r) {
                continue;
            }
            set.push(r);
            regs[r] = self.value_at(f, c, l);
        }
    }

    /// What the first word of the access of the word of `f` adds to its base: the index shifted, the immediate
    /// ([`Plan::first`]), or for a list below its base (LDMDB and STMDB) what makes its last but one word a page's
    /// last.
    #[cfg(test)]
    pub(super) fn added(&self, f: Fields, index: Option<u32>) -> u32 {
        self.added_of((f, self.facts(f).as_ref()), index)
    }

    /// [`Plan::added`] of the word `(f, facts)`.
    fn added_of(&self, (_, facts): (Fields, Option<&Facts>), index: Option<u32>) -> u32 {
        if self.below(facts) {
            return DECREMENT_BEFORE;
        }
        index.map_or_else(|| facts::first(facts), |v| v << facts::shift(facts))
    }

    /// Whether the access of a word of `facts` is of a register list below its base.
    fn below(&self, facts: Option<&Facts>) -> bool {
        let list = self.has(&[FieldKind::RegList]);
        list && facts::first(facts).cast_signed() < 0
    }

    /// The value of the base of `row`'s word `f`: the middle of the data window plus the offset of its column or its row,
    /// or, at a page's end, what makes the access begin there; a base that is its own index holds the address divided by
    /// 1 + 2^shift, the address being the base plus the base shifted.
    fn base(
        &self,
        row: &Row,
        w: (Fields, Option<&Facts>),
        index: Option<u32>,
        own_index: bool,
    ) -> u32 {
        let column = self
            .level(row, Column::Offset)
            .and_then(|l| u32::try_from(l).ok());
        let offset = row.offset | column.unwrap_or(0);
        if own_index {
            let divided = MIDDLE / (1 + (1 << facts::shift(w.1)));
            return (divided & !3) + offset;
        }
        if self.level(row, Column::Crossing) == Some(1) {
            return (PAGE_END + offset).wrapping_sub(self.added_of(w, index));
        }
        MIDDLE + offset
    }

    /// Gives the index, the base, the target, and the value written to SP their roles. A load of the pc whose address
    /// isn't a multiple of 4 gets the base that makes it one: the base's low bits cleared where it is its own index,
    /// else what it adds taken off the address made a multiple.
    fn roles(&self, row: &Row, w: (Fields, Option<&Facts>), regs: &mut [u32; 16]) {
        let (f, facts) = w;
        let [base, index, target] = self.role_registers(f).map(plain);
        let mut value = None;
        if let Some((n, l)) = index.zip(self.level(row, Column::Index)) {
            regs[n] = INDEXES[l].value;
            value = Some(regs[n]);
        }
        if let Some(n) = base {
            let own_index = index == Some(n);
            regs[n] = self.base(row, w, value, own_index);
            let added = if own_index {
                regs[n] << facts::shift(facts)
            } else {
                self.added_of(w, value)
            };
            if facts::loads_pc(facts) {
                regs[n] = aligned(regs[n], added, own_index);
            }
        }
        if let Some((n, l)) = target.zip(self.level(row, Column::Target)) {
            regs[n] = TARGETS[l / 4] + TARGET_BITS[l % 4];
        }
        if let Some(n) = plain(facts::masked(facts)) {
            regs[n] &= !3;
        }
        self.forbidden_roles(f, regs);
    }

    /// Keeps the access of a word the decoder rejects whose index is SP or the pc, or whose base is SP beside an index,
    /// at the data window's middle should the board execute it (specs/planned/hw-oracle/item4.md): the other register
    /// holds what the forbidden one leaves to it, the index shifted as the word with both registers R0 shifts it. The pc
    /// reads as its address plus 4.
    fn forbidden_roles(&self, f: Fields, regs: &mut [u32; 16]) {
        let [base, index, _] = self.role_registers(f);
        let (Some(b), Some(i)) = (base, index) else {
            return;
        };
        if self.facts(f).is_some() {
            return;
        }
        let shift = facts::shift(self.stand_in(f).as_ref());
        let read = |r: u32| {
            let value = regs[r as usize];
            if r == 15 {
                value.wrapping_add(4)
            } else {
                value
            }
        };
        match (plain(Some(b)), plain(Some(i))) {
            (Some(b), None) => regs[b] = MIDDLE.wrapping_sub(read(i) << shift),
            (None, Some(i)) if b == 13 => regs[i] = MIDDLE.wrapping_sub(read(b)) >> shift,
            _ => {}
        }
    }

    /// The facts of the word of `f` with its base and its index R0, which decodes where they were SP or the pc.
    fn stand_in(&self, f: Fields) -> Option<Facts> {
        let roles = self
            .fields
            .iter()
            .filter(|field| field.of(ROLES[0]) || field.of(ROLES[1]));
        let word = roles.fold(f.word(), |w, field| w & !field.bits.deposit(u32::MAX));
        self.facts(self.fields_of(word))
    }

    /// The monitor: a store-exclusive's at its own address and size where its column's level is 1, a load-exclusive's or
    /// CLREX's open at level 0, else at the data window's middle, a load's own address without an offset, or elsewhere, with
    /// each size.
    fn monitor(
        &self,
        row: &Row,
        (f, facts): (Fields, Option<&Facts>),
        regs: &[u32; 16],
    ) -> Option<Exclusive> {
        let level = self.level(row, Column::Monitor)?;
        if let Monitor::Store { size } = self.summary.monitor {
            let addr = self.store_address((f, facts), regs);
            let held = addr.filter(|addr| level == 1 && addr.is_multiple_of(u32::from(size)));
            return held.map(|addr| Exclusive { addr, size });
        }
        let size = [1, 2, 4][level.checked_sub(1)? % 3];
        let addr = if level <= 3 { MIDDLE } else { ELSEWHERE };
        Some(Exclusive { addr, size })
    }

    /// The address of a store-exclusive's store: its base, of its `Base` or `WbBase` field, plus its offset; none of a word
    /// without a base or of the pc's.
    fn store_address(&self, (f, facts): (Fields, Option<&Facts>), regs: &[u32; 16]) -> Option<u32> {
        let base = self.role_registers(f)[0].filter(|&n| n != 15);
        base.map(|n| regs[n as usize].wrapping_add(facts::first(facts)))
    }

    /// The xPSR of `preserved`: the carry or NZCV of their columns, ITSTATE at the row's place with flags that pass or
    /// fail its condition as the row says, or the row's own.
    fn xpsr(&self, row: &Row, preserved: u32) -> u32 {
        let level = |c| self.level(row, c).and_then(|l| u32::try_from(l).ok());
        let mut xpsr = preserved;
        if let Some(c) = level(Column::Carry) {
            xpsr = xpsr & !(1 << 29) | c << 29;
        }
        if let Some(n) = level(Column::Flags) {
            xpsr = xpsr & 0x0FFF_FFFF | n << 28;
        }
        let Position::Left(n) = row.position else {
            return xpsr;
        };
        if let Some(x) = row.xpsr {
            return x | xpsr & 0x080F_0000;
        }
        it_state(self.place(), n, row.executes) | xpsr & 0x0FFF_FFFF
    }
}

/// NZCV and ITSTATE of the xPSR of the encoding at `place` among the decode tables' encodings with `n` instructions of
/// a block left, executed or skipped: the ITSTATE and, of the flags that pass its condition or fail it, those of the place, so that the encodings have
/// them all together; the other places and the skipped one have others.
pub(super) fn it_state(place: usize, n: Left, executes: bool) -> u32 {
    let k = place + usize::from(n.count()) + if executes { 0 } else { 5 };
    let states = itstates(n);
    let it = xpsr_it(states[k % states.len()]);
    let mut flags = (0..16u32)
        .map(|nzcv| it | nzcv << 28)
        .filter(|&x| condition_passed(x) == executes);
    // Each condition has 8 of 16 flags it passes with, or 4 to 12. A step more at each turn of the states.
    let count = flags.clone().count().max(1);
    flags.nth((k + k / states.len()) % count).unwrap_or(it)
}

/// The ITSTATEs an IT instruction makes with `n` instructions left but AL's: each base condition and its inversion with each
/// pattern of the later instructions, the inversion and the patterns the fastest.
fn itstates(n: Left) -> Vec<u32> {
    let mark = u32::from(n.mark());
    let patterns = (0..8 / mark).map(move |p| (p * 2 * mark) | mark);
    (0..7)
        .flat_map(|condition| {
            patterns
                .clone()
                .flat_map(move |p| [0, 1].map(|inverted| condition << 5 | inverted << 4 | p))
        })
        .collect()
}

/// The base whose address, the base plus `added`, is a multiple of 4: `base` where it is one, else the base with its
/// low bits cleared where it is its own index, or what it adds taken off the address made a multiple.
pub(super) const fn aligned(base: u32, added: u32, own_index: bool) -> u32 {
    if base.wrapping_add(added).is_multiple_of(4) {
        base
    } else if own_index {
        base & !3
    } else {
        (base.wrapping_add(added) & !3).wrapping_sub(added)
    }
}

/// The register `r` where it is neither SP nor the pc.
fn plain(r: Option<u32>) -> Option<usize> {
    r.filter(|&n| n < 13 || n == 14).map(|n| n as usize)
}
