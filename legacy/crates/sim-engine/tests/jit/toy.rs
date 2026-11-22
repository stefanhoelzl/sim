//! A toy ISA for dispatcher tests and benchmarks: 4-byte instructions `[op, a, b, c]`, registers r0..r7
//! (`I32`), cost class = opcode.
//!
//! | op | meaning |
//! |----|---------|
//! | 1 `ADDI a, b, c` | `ra = rb + sext(c)` |
//! | 2 `LDW a, b, c`  | `ra = [rb + c]` (word) |
//! | 3 `STW a, b, c`  | `[rb + c] = ra` (word) |
//! | 4 `B a`          | `pc += 4 * sext(a)` (ends the block) |
//! | 5 `BNZ a, b`     | `if ra != 0 { pc += 4 * sext(b) }` (ends the block) |
//! | 6 `JR a`         | `pc = ra` (indirect, ends the block) |
//! | 7 `TRAP a`       | trap `a` (ends the block) |
//! | 8 `WFI`          | wait (ends the block) |
//! | 9 `MOVW a, imm16`| `ra = ra << 16 | (b | c << 8)` |
//! | 10 `HLP a, b`    | `ra = helper b(ra)` |
//! | 11 `ENT a`       | `r15 = a` (the test environments' entry state register) |
//! | 12 `STX a, b, c` | `[rb + c] = ra` (ends the block, like a Thumb `MSR`) |
//! | other            | trap 0xFF (undefined) |

use sim_engine::GuestMemory;
use sim_ir::Translation;
use sim_ir::{
    AccessKind, BinOp, Builder, CmpOp, HelperId, RegId, Size, Terminator, TrapId, Ty, WaitKind,
};

pub(crate) struct Toy;

pub(crate) const ADDI: u8 = 1;
pub(crate) const LDW: u8 = 2;
pub(crate) const STW: u8 = 3;
pub(crate) const B: u8 = 4;
pub(crate) const BNZ: u8 = 5;
pub(crate) const JR: u8 = 6;
pub(crate) const TRAP: u8 = 7;
pub(crate) const WFI: u8 = 8;
pub(crate) const MOVW: u8 = 9;
pub(crate) const HLP: u8 = 10;
pub(crate) const ENT: u8 = 11;
pub(crate) const STX: u8 = 12;
/// The register `ENT` writes; the test environments' entry state is its low byte.
pub(crate) const ENTRY_REG: RegId = RegId(15);

pub(crate) fn ins(op: u8, a: u8, b: u8, c: u8) -> [u8; 4] {
    [op, a, b, c]
}

/// `ra = value` (two MOVW).
pub(crate) fn li(a: u8, value: u32) -> [[u8; 4]; 2] {
    let [l0, l1, h0, h1] = value.to_le_bytes();
    [ins(MOVW, a, h0, h1), ins(MOVW, a, l0, l1)]
}

pub(crate) fn program(code: &[[u8; 4]]) -> Vec<u8> {
    code.concat()
}

#[expect(clippy::cast_possible_wrap, reason = "signed immediates")]
fn sext(x: u8) -> i64 {
    i64::from(x as i8)
}

impl Toy {
    /// Decodes up to `max` instructions from `pc`, entered in state `entry`; a fetch fault on the first
    /// instruction is reported. The block leaves the default state if the state its last `ENT` sets (or
    /// `entry` without one) is 0.
    pub(crate) fn decode(
        mem: &GuestMemory,
        pc: u32,
        entry: u8,
        max: u32,
    ) -> Result<Translation, u32> {
        let mut b = Builder::new(pc);
        let mut at = pc;
        let mut n = 0;
        let mut state = entry;
        let exit = loop {
            let mut w = [0; 4];
            let fetched = mem.read(at, &mut w);
            if !fetched && n == 0 {
                return Err(pc);
            }
            if !fetched || n == max {
                break Terminator::Jump(at);
            }
            n += 1;
            b.instr(at, u16::from(w[0]) + 1);
            let next = at.wrapping_add(4);
            if w[0] == ENT {
                state = w[1];
            }
            if let Some(t) = Self::one(&mut b, at, w) {
                break t;
            }
            at = next;
        };
        let block = b.finish(exit).unwrap();
        Ok(Translation {
            block,
            len: 4 * n,
            leaves_default: state == 0,
        })
    }

    fn reg(b: &mut Builder, r: u8) -> sim_ir::Val {
        b.get_reg(Ty::I32, RegId(u16::from(r & 7)))
    }

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_truncation,
        reason = "two's complement offsets"
    )]
    fn one(b: &mut Builder, pc: u32, [op, ra, rb, c]: [u8; 4]) -> Option<Terminator> {
        let target = |off: u8| pc.wrapping_add((4 * sext(off)) as u32);
        let set = |b: &mut Builder, v| b.set_reg(RegId(u16::from(ra & 7)), v);
        match op {
            ADDI | LDW | STW | STX => {
                let base = Self::reg(b, rb);
                let imm = b.constant(Ty::I32, (sext(c) as u64) & 0xFFFF_FFFF);
                let v = b.bin(BinOp::Add, base, imm);
                match op {
                    ADDI => set(b, v),
                    LDW => {
                        let x = b.load(Ty::I32, v, Size::Word, (AccessKind::Data, false));
                        set(b, x);
                    }
                    _ => {
                        let x = Self::reg(b, ra);
                        b.store(v, x, Size::Word, (AccessKind::Data, false));
                    }
                }
                (op == STX).then_some(Terminator::Jump(pc.wrapping_add(4)))
            }
            B => Some(Terminator::Jump(target(ra))),
            BNZ => {
                let x = Self::reg(b, ra);
                let zero = b.constant(Ty::I32, 0);
                let cond = b.cmp(CmpOp::Ne, x, zero);
                Some(Terminator::Branch {
                    cond,
                    taken: target(rb),
                    not_taken: pc + 4,
                })
            }
            JR => Some(Terminator::Indirect(Self::reg(b, ra))),
            TRAP => Some(Terminator::Trap(TrapId(u16::from(ra)))),
            WFI => Some(Terminator::Wait(WaitKind(0))),
            MOVW => {
                let x = Self::reg(b, ra);
                let sh = b.constant(Ty::I32, 16);
                let hi = b.bin(BinOp::Shl, x, sh);
                let lo = b.constant(Ty::I32, u64::from(u16::from_le_bytes([rb, c])));
                let v = b.bin(BinOp::Or, hi, lo);
                set(b, v);
                None
            }
            HLP => {
                let x = Self::reg(b, ra);
                let v = b.call_ret(Ty::I32, HelperId(u16::from(rb)), &[x]);
                set(b, v);
                None
            }
            ENT => {
                let v = b.constant(Ty::I32, u64::from(ra));
                b.set_reg(ENTRY_REG, v);
                None
            }
            _ => Some(Terminator::Trap(TrapId(0xFF))),
        }
    }
}
