//! The case of a row: its word, and its state, each part of it by a rule of the row's levels and its number.
//!
//! The registers the row sets nothing of hold their markers. The roles, as the rules give them: a base at the data
//! window's middle, with its column's offset, or with the access at a page's end; a base that is its own index holds the
//! address divided by 1 + 2^shift; an index of its list; a branch target in the code window with its column's low bits; a
//! value written to SP a multiple of 4; the monitor of a store-exclusive at its own address and size where its column says
//! so. The state an instruction preserves is a function of the row's number ([`preserved`]).

use super::others::xpsr_it;
use super::values::{
    APSRS, EDGES, FUNCTIONS, INDEXES, MARKERS, Memory, PCS, PRIORITIES, TARGET_BITS, TARGETS,
    preserved,
};
use super::{Column, Plan, Prepared, Row};
use crate::cases::{Case, Position, condition_passed};
use crate::format::layout;
use crate::format::{Exclusive, SPSEL, State, XPSR_T};
use crate::rules::{Fields, Monitor, Rule};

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

impl Plan<'_> {
    /// The case of `row`, `None` if the row doesn't stand at its place. A word that loads the pc from an address that
    /// isn't a multiple of 4, which is UNPREDICTABLE [DDI0553 rB.z §C2.4.78 p.670], gets its base moved so that the
    /// address is one.
    pub(crate) fn case(&self, row: &Row) -> Option<Prepared> {
        let insn = self.word(row)?;
        let f = self.rule.fields_of(insn.word());
        let mut state = preserved_state(row.number);
        self.state_columns(row, &mut state);
        if (self.rule.roles.pc_aligned)(f) {
            state.regs[15] &= !3;
        }
        // After the state's columns: SP is one of them.
        self.values(row, f, &mut state.regs);
        self.roles(row, f, &mut state.regs);
        if let Some(fix) = self.rule.roles.fix {
            fix(f, &mut state.regs);
        }
        state.exclusive = self.monitor(row, f, &state.regs);
        state.xpsr = self.xpsr(row, state.xpsr);
        let case = Case {
            encoding: self.rule.encoding,
            insn,
            state,
        };
        Some(Prepared {
            case,
            memory: self.memory(row, f),
            loads_sp: self.loads_sp(f),
            masks: self
                .level(row, Column::Masks)
                .and_then(|l| u32::try_from(l).ok())
                .map_or_else(|| masks(row.number), |l| (l & 1, l >> 1)),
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
    fn memory(&self, row: &Row, f: Fields) -> Memory {
        let Some(l) = self.level(row, Column::Memory) else {
            return Memory::Store;
        };
        if self.loads_pc(f) {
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
    /// ([`immediate_offset`]), or for LDMDB and STMDB what makes their last but one word a page's last.
    pub(super) fn added(&self, f: Fields, index: Option<u32>) -> u32 {
        if self.rule.instruction.contains("MDB") {
            return 0u32.wrapping_sub(8);
        }
        index.map_or_else(|| immediate_offset(self.rule, f), |v| v << self.shift(f))
    }

    /// Whether the word of `f` is UNDEFINED by its fields P and W, both 0, so that it loads nothing [DDI0553 rB.z
    /// §C2.4.78 p.668: "if P == '0' && W == '0' then UNDEFINED"].
    fn undefined(&self, f: Fields) -> bool {
        let has = |c: char| self.fields.iter().any(|field| field.0 == c);
        has('P') && has('W') && f.get('P') == 0 && f.get('W') == 0
    }

    /// The shift of the index of the word of `f`.
    pub(crate) fn shift(&self, f: Fields) -> u32 {
        let table = self.rule.instruction.starts_with("TB");
        f.get(if table { 'H' } else { 'i' })
    }

    /// The value of the base of `row`'s word `f`: the middle of the data window plus the offset of its column or its row,
    /// or, at a page's end, what makes the access begin there; a base that is its own index holds the address divided by
    /// 1 + 2^shift, the address being the base plus the base shifted.
    fn base(&self, row: &Row, f: Fields, index: Option<u32>, own_index: bool) -> u32 {
        let column = self
            .level(row, Column::Offset)
            .and_then(|l| u32::try_from(l).ok());
        let offset = row.offset | column.unwrap_or(0);
        if own_index {
            let divided = MIDDLE / (1 + (1 << self.shift(f)));
            return (divided & !3) + offset;
        }
        if self.level(row, Column::Crossing) == Some(1) {
            return (PAGE_END + offset).wrapping_sub(self.added(f, index));
        }
        MIDDLE + offset
    }

    /// Gives the index, the base, the target, and the value written to SP their roles. A load of the pc whose address
    /// isn't a multiple of 4 gets the base that makes it one: the base's low bits cleared where it is its own index,
    /// else what it adds taken off the address made a multiple.
    fn roles(&self, row: &Row, f: Fields, regs: &mut [u32; 16]) {
        let roles = &self.rule.roles;
        let plain = |c: Option<char>| c.map(|c| f.get(c) as usize).filter(|&n| n < 13 || n == 14);
        let mut index = None;
        if let Some((n, l)) = plain(roles.index).zip(self.level(row, Column::Index)) {
            regs[n] = INDEXES[l].value;
            index = Some(regs[n]);
        }
        if let Some(n) = plain(roles.base) {
            let own_index = plain(roles.index) == Some(n);
            regs[n] = self.base(row, f, index, own_index);
            let added = if own_index {
                regs[n] << self.shift(f)
            } else {
                self.added(f, index)
            };
            if self.loads_pc(f) && !self.undefined(f) {
                regs[n] = aligned(regs[n], added, own_index);
            }
        }
        if let Some((n, l)) = plain(roles.target).zip(self.level(row, Column::Target)) {
            regs[n] = TARGETS[l / 4] + TARGET_BITS[l % 4];
        }
        if let Some(n) = plain(self.masked(f)) {
            regs[n] &= !3;
        }
    }

    /// The monitor: a store-exclusive's at its own address and size where its column's level is 1, a load-exclusive's or
    /// CLREX's open at level 0, else at the data window's middle, a load's own address without an offset, or elsewhere, with
    /// each size.
    fn monitor(&self, row: &Row, f: Fields, regs: &[u32; 16]) -> Option<Exclusive> {
        let level = self.level(row, Column::Monitor)?;
        if let Monitor::Store { size, imm } = self.rule.roles.monitor {
            let n = f.get('n');
            let addr = regs[n as usize].wrapping_add(imm.map_or(0, |c| f.get(c) * 4));
            return (level == 1 && addr.is_multiple_of(u32::from(size)) && n != 15)
                .then_some(Exclusive { addr, size });
        }
        let size = [1, 2, 4][level.checked_sub(1)? % 3];
        let addr = if level <= 3 { MIDDLE } else { ELSEWHERE };
        Some(Exclusive { addr, size })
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

/// NZCV and ITSTATE of the xPSR of the encoding at `place` among the rules with `n` instructions of a block left, executed or
/// skipped: the ITSTATE and, of the flags that pass its condition or fail it, those of the place, so that the encodings have
/// them all together; the other places and the skipped one have others.
pub(super) fn it_state(place: usize, n: u8, executes: bool) -> u32 {
    let k = place + usize::from(n) + if executes { 0 } else { 5 };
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
fn itstates(n: u8) -> Vec<u32> {
    let mark = 1u32 << (4 - u32::from(n));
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

/// The immediate offset of a load's or store's address of `rule` in the word of `f`, 0 of none [DDI0553 rB.z §C2.4, each
/// instruction's "Decode for this encoding"]: post-indexed none; U its sign; words for the dual, exclusive, and 16-bit forms
/// of words, halfwords for those of halfwords.
pub(crate) fn immediate_offset(rule: &Rule, f: Fields) -> u32 {
    let name = rule.instruction;
    let imm = f.get('i');
    let letters = |c: char| rule.pattern.contains(c);
    let several = ["LDM", "STM", "TB"].iter().any(|i| name.starts_with(i));
    if rule.roles.base.is_none() || several {
        return 0;
    }
    let scale = if ["LDRD", "STRD", "LDREX", "STREX"]
        .iter()
        .any(|i| name.starts_with(i))
    {
        4
    } else if rule.pattern.contains("iiiii nnn ttt") {
        match name.as_bytes() {
            [_, _, _, b'B', ..] => 1,
            [_, _, _, b'H', ..] => 2,
            _ => 4,
        }
    } else {
        1
    };
    let offset = imm * scale;
    if letters('P') && f.get('P') == 0 {
        0
    } else if letters('U') && f.get('U') == 0 || rule.pattern.contains("1111 1100 iiiiiiii") {
        0u32.wrapping_sub(offset)
    } else {
        offset
    }
}
