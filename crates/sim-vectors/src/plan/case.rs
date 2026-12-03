//! The case of a row: its word, and its state calculated from the row's identity and the attempt. Each part has
//! random numbers of its own, so that a column's level changes only what it is about.
//!
//! The roles, as the rules give them: a base in the data window, aligned where the access must be, but in a row of an
//! offset, else unaligned one time in 8; a base that is its own index holds the address divided by 1 + 2^shift; a
//! small index; a branch target in the code window, with the Thumb bit 7 times in 8; a value written to SP a
//! multiple of 4; the monitor of a store-exclusive at its own address and size where its column says so.

use super::others::xpsr_it;
use super::{Column, Meaning, Plan, Prepared, Row, meaning, must_align};
use crate::cases::{Case, Position, condition_passed};
use crate::format::{Exclusive, SPSEL, State, XPSR_T};
use crate::oracle::layout;
use crate::rng::{Fnv, Rng};
use crate::rules::{Fields, Monitor};

/// Small index values: 0 to 32, and small negatives.
pub(super) const SMALL_INDEX: [u32; 16] = [
    0,
    1,
    2,
    3,
    4,
    5,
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
];

/// The parts of R0 to R14.
const REGISTERS: [&str; 15] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
];

/// The random numbers of one part of a case: the hash of `{identity}/{part}/{attempt}`, the identity hashed once.
struct Parts {
    /// The hash of `{identity}/`.
    identity: Fnv,
    /// The text `/{attempt}`.
    attempt: String,
}

impl Parts {
    /// The hash of the part `part`.
    fn hash(&self, part: &str) -> u64 {
        self.identity.add(part).add(&self.attempt).finish()
    }

    fn of(&self, part: &str) -> Rng {
        Rng::new(self.hash(part))
    }
}

impl Plan<'_> {
    /// The case of `row` at its `attempt`, `None` if the row doesn't stand at its place.
    pub(crate) fn case(&self, row: &Row, attempt: u32) -> Option<Prepared> {
        let insn = self.word(row)?;
        let parts = Parts {
            identity: Fnv::new().add(&self.identity(row)).add("/"),
            attempt: format!("/{attempt}"),
        };
        let f = self.rule.fields_of(insn.word());
        let level = |c: Column| {
            self.columns
                .iter()
                .position(|&x| x == c)
                .map(|i| row.levels[i])
        };
        let mut regs = self.registers(f, &parts);
        let stack = |part: &str| layout::STACK + 0x600 + 4 * parts.of(part).below(0x100);
        let (msp, psp) = (stack("msp"), stack("psp"));
        let mut control = parts.of("control").below(4);
        if let Some(p) = level(Column::Unprivileged) {
            control = control & !1 | u32::try_from(p).unwrap_or(0);
        }
        self.values(row, f, &parts, &mut regs);
        let keep = self.roles(row, f, &parts, &mut regs);
        regs[13] = if control & SPSEL == 0 { msp } else { psp };
        (self.rule.roles.fix)(f, &mut regs);
        let exclusive = self.monitor(f, &regs, level(Column::Monitor), &parts);
        let xpsr = self.xpsr(row, &parts);
        let state = State {
            regs,
            xpsr,
            msp,
            psp,
            primask: 0,
            faultmask: 0,
            basepri: parts.of("basepri").below(16) << 4,
            control,
            mem: Vec::new(),
            exclusive,
        };
        let fill = level(Column::Memory)
            .filter(|_| !(self.rule.writes_pc)(f))
            .and_then(|l| match meaning('m', l) {
                Meaning::Edge(v) => Some(v),
                Meaning::Irregular(_) => None,
            });
        let case = Case {
            encoding: self.rule.encoding,
            insn,
            state,
            keep,
        };
        Some(Prepared {
            case,
            fill,
            seed: parts.hash("rest"),
        })
    }

    /// R0 to R14 of their parts' hashes, and the pc a halfword of the code window, a word where the rule says.
    fn registers(&self, f: Fields, parts: &Parts) -> [u32; 16] {
        let mut regs = [0u32; 16];
        for (part, v) in REGISTERS.iter().zip(&mut regs) {
            *v = parts.of(part).next_u32();
        }
        let pc = layout::CODE + 0x2000 + 2 * parts.of("pc").below((layout::CODE_SIZE - 0x4000) / 2);
        regs[15] = if (self.rule.roles.pc_aligned)(f) {
            pc & !3
        } else {
            pc
        };
        regs
    }

    /// Sets the registers of the value columns, the first column of a register winning; an irregular level keeps the
    /// register's hash, an amount's has its low byte below 40.
    fn values(&self, row: &Row, f: Fields, parts: &Parts, regs: &mut [u32; 16]) {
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
            regs[r] = match meaning(c, l) {
                Meaning::Edge(v) => v,
                Meaning::Irregular(_) if c == 's' => {
                    let mut rng = parts.of("amount");
                    rng.next_u32() & !0xFF | rng.below(40)
                }
                Meaning::Irregular(_) => regs[r],
            };
        }
    }

    /// The value of the base of `row`'s word `f`: in the data window, aligned where the access must be but by the row's
    /// offset, else unaligned one time in 8; a base that is its own index holds the address divided by 1 + 2^shift, the
    /// address being the base plus the base shifted.
    fn base(&self, row: &Row, f: Fields, parts: &Parts, own_index: bool) -> u32 {
        let mut rng = parts.of("base");
        let address = layout::DATA + 0x6000 + (rng.below(0x4000) & !3);
        if own_index {
            let tb = self.rule.instruction.starts_with("TB");
            let shift = f.get(if tb { 'H' } else { 'i' });
            return address / (1 + (1 << shift));
        }
        let odd = match row.offset {
            0 if must_align(self.rule) || rng.below(8) != 0 => 0,
            0 => 1 + rng.below(3),
            offset => offset,
        };
        address + odd
    }

    /// Gives the index, the base, the target, and the value written to SP their roles; the registers that hold
    /// addresses.
    fn roles(&self, row: &Row, f: Fields, parts: &Parts, regs: &mut [u32; 16]) -> Vec<usize> {
        let roles = &self.rule.roles;
        let plain = |c: Option<char>| c.map(|c| f.get(c) as usize).filter(|&n| n < 13 || n == 14);
        let mut keep = Vec::new();
        if let Some(n) = plain(roles.index) {
            let mut rng = parts.of("index");
            let small = rng.pick(&SMALL_INDEX);
            regs[n] = small.wrapping_add(rng.below(2) * rng.below(64));
            keep.push(n);
        }
        if let Some(n) = plain(roles.base) {
            regs[n] = self.base(row, f, parts, plain(roles.index) == Some(n));
            keep.push(n);
        }
        if let Some(n) = plain(roles.target) {
            let mut rng = parts.of("target");
            regs[n] = (layout::CODE + 2 * rng.below(layout::CODE_SIZE / 2))
                | u32::from(rng.below(8) != 0);
            keep.push(n);
        }
        if let Some(n) = plain(self.masked(f)) {
            regs[n] &= !3;
        }
        keep
    }

    /// The monitor: a store-exclusive's at its own address and size where its column's level is 1, a load-exclusive's
    /// or CLREX's anywhere in the data window 7 times in 10.
    fn monitor(
        &self,
        f: Fields,
        regs: &[u32; 16],
        level: Option<usize>,
        parts: &Parts,
    ) -> Option<Exclusive> {
        match self.rule.roles.monitor {
            Monitor::Open => None,
            Monitor::Store { size, imm } => {
                let n = f.get('n');
                let addr = regs[n as usize].wrapping_add(imm.map_or(0, |c| f.get(c) * 4));
                (level == Some(1) && addr.is_multiple_of(u32::from(size)) && n != 15)
                    .then_some(Exclusive { addr, size })
            }
            Monitor::Anywhere => {
                let mut rng = parts.of("monitor");
                let size = rng.pick(&[1u8, 2, 4]);
                let addr = (layout::DATA + rng.below(layout::DATA_SIZE)) & !(u32::from(size) - 1);
                rng.chance(70).then_some(Exclusive { addr, size })
            }
        }
    }

    /// The xPSR: the flags of the hash, the carry or NZCV of their columns, ITSTATE at the row's place with flags
    /// that pass or fail its condition as the row says, or the row's own. The first condition is one of EQ to LE, never
    /// AL, and each of those passes with some flags and fails with others.
    fn xpsr(&self, row: &Row, parts: &Parts) -> u32 {
        let level = |c: Column| {
            self.columns
                .iter()
                .position(|&x| x == c)
                .map(|i| row.levels[i])
        };
        let as_bits = |l: usize| u32::try_from(l).unwrap_or(0);
        let mut xpsr = parts.of("flags").next_u32() & 0xF80F_0000 | XPSR_T;
        if let Some(c) = level(Column::Carry) {
            xpsr = xpsr & !(1 << 29) | as_bits(c) << 29;
        }
        if let Some(n) = level(Column::Flags) {
            xpsr = xpsr & 0x0FFF_FFFF | as_bits(n) << 28;
        }
        let Position::Left(n) = row.position else {
            return xpsr;
        };
        if let Some(x) = row.xpsr {
            return x | xpsr & 0x080F_0000;
        }
        let mut rng = parts.of("itstate");
        let mark = 1u32 << (4 - u32::from(n));
        let it = rng.below(7) << 5 | rng.below(32) & !(2 * mark - 1) | mark;
        let base = xpsr_it(it) | xpsr & 0x0FFF_FFFF;
        let start = rng.below(16);
        (0..16)
            .map(|k| base | ((start + k) % 16) << 28)
            .find(|&x| condition_passed(x) == row.executes)
            .unwrap_or(base)
    }
}
