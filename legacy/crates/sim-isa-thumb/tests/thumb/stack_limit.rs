//! The stack limit checks of SP writes (specs/architecture/fp-and-stack-limit.md "Stack limits"): which instructions check
//! which value, where the check sits, what it costs while no limit was ever set, and what is not checked.

use sim_ir::Op;
use sim_isa_thumb::{Gpr, Helper, StateReg, Trap, UsageFault};

use crate::blocks::{PC, cpu};
use crate::cpu::{Cpu, Outcome, UNALIGNED, exec, step, translate_at};

pub(crate) const SP: u32 = 0x2000_1000;
pub(crate) const STKOF: Outcome = Outcome::Exception(Trap::Usage(UsageFault::StackOverflow));
const CPACR_FULL: u32 = 0xF << 20;

/// One SP-writing form: the code, the registers it reads, and the value the check must compare (the new SP
/// for data processing, the lower of the old and the new SP for writeback forms, §7.2).
pub(crate) struct Form {
    pub(crate) name: &'static str,
    code: &'static [u16],
    /// The value checked against the limit.
    pub(crate) checked: u32,
    /// The SP after the instruction.
    pub(crate) new_sp: u32,
    /// R0 and R1 before it.
    r: [u32; 2],
}

const fn form(name: &'static str, code: &'static [u16], checked: u32, new_sp: u32) -> Form {
    Form {
        name,
        code,
        checked,
        new_sp,
        r: [0; 2],
    }
}

impl Form {
    const fn with(mut self, r0: u32, r1: u32) -> Self {
        self.r = [r0, r1];
        self
    }
}

/// Every encoding family that writes SP through `RSPCheck` (§7.2), moving it down and up.
pub(crate) fn forms() -> Vec<Form> {
    vec![
        form("sub sp, #8 (T1)", &[0xB082], SP - 8, SP - 8),
        form("add sp, #8 (T2)", &[0xB002], SP + 8, SP + 8),
        form("sub.w sp, sp, #16", &[0xF1AD, 0x0D10], SP - 16, SP - 16),
        form("add.w sp, sp, #16", &[0xF10D, 0x0D10], SP + 16, SP + 16),
        form("subw sp, sp, #16", &[0xF2AD, 0x0D10], SP - 16, SP - 16),
        form("addw sp, sp, #16", &[0xF20D, 0x0D10], SP + 16, SP + 16),
        form("mov sp, r0", &[0x4685], SP - 32, SP - 32).with(SP - 32, 0),
        form("mov.w sp, r0", &[0xEA4F, 0x0D00], SP - 32, SP - 32).with(SP - 32, 0),
        form("add sp, r1 (16-bit)", &[0x448D], SP - 12, SP - 12).with(0, (-12_i32).cast_unsigned()),
        form("push {r0}", &[0xB401], SP - 4, SP - 4),
        form("push {r0-r2, lr}", &[0xB507], SP - 16, SP - 16),
        form("pop {r0}", &[0xBC01], SP, SP + 4),
        form("pop {r0-r2}", &[0xBC07], SP, SP + 12),
        form("stmdb sp!, {r0, r1}", &[0xE92D, 0x0003], SP - 8, SP - 8),
        form("ldmia sp!, {r0, r1}", &[0xE8BD, 0x0003], SP, SP + 8),
        form("ldmdb sp!, {r0, r1}", &[0xE93D, 0x0003], SP - 8, SP - 8),
        form("stmia sp!, {r0, r1}", &[0xE8AD, 0x0003], SP, SP + 8),
        form("str r0, [sp, #-4]!", &[0xF84D, 0x0D04], SP - 4, SP - 4),
        form("str r0, [sp], #-4", &[0xF84D, 0x0904], SP - 4, SP - 4),
        form("str r0, [sp, #4]!", &[0xF84D, 0x0F04], SP, SP + 4),
        form("ldr r0, [sp], #4", &[0xF85D, 0x0B04], SP, SP + 4),
        form("ldr r0, [sp, #-4]!", &[0xF85D, 0x0D04], SP - 4, SP - 4),
        form("strb r0, [sp, #-1]!", &[0xF80D, 0x0D01], SP - 4, SP - 4),
        form("ldrh r0, [sp], #2", &[0xF83D, 0x0B02], SP, SP),
        form("strd r0, r1, [sp, #-8]!", &[0xE96D, 0x0102], SP - 8, SP - 8),
        form("ldrd r0, r1, [sp], #8", &[0xE8FD, 0x0102], SP, SP + 8),
        form("vpush {s0}", &[0xED2D, 0x0A01], SP - 4, SP - 4),
        form("vpop {s0, s1}", &[0xECBD, 0x0A02], SP, SP + 8),
    ]
}

/// A CPU for `f` with SP at [`SP`], FP enabled (for VPUSH/VPOP) and the limit at `splim`.
pub(crate) fn limited(f: &Form, splim: u32) -> Cpu {
    let mut c = with_code(f.code, splim);
    (c.regs[0], c.regs[1]) = (f.r[0], f.r[1]);
    c
}

/// A CPU for `code` with SP at [`SP`], FP enabled and the limit at `splim`.
fn with_code(code: &[u16], splim: u32) -> Cpu {
    let mut c = cpu(code);
    c.cpacr = CPACR_FULL;
    c.splim = splim;
    c.stack_limits = true;
    c
}

fn ops_of(c: &Cpu) -> Vec<Op> {
    translate_at(c, 1).block.ops().to_vec()
}

fn is_check(op: &Op) -> bool {
    matches!(op, Op::Helper { id, .. } if Helper::from_id(*id) == Some(Helper::StackCheck))
}

fn reads_splim(op: &Op) -> bool {
    matches!(op, Op::GetReg(_, reg) if *reg == StateReg::Splim.id())
}

fn has_check_code(ops: &[Op]) -> bool {
    ops.iter().any(|op| is_check(op) || reads_splim(op))
}

#[test]
fn a_write_to_sp_at_the_limit_completes_without_calling_the_check() {
    for f in forms() {
        let mut c = limited(&f, f.checked);
        assert_eq!(step(&mut c), Outcome::Completed, "{}", f.name);
        assert_eq!(c.regs[13], f.new_sp, "{}", f.name);
        assert!(
            c.helpers.iter().all(|h| h.0 != Helper::StackCheck),
            "{}: the compare passes, no call",
            f.name
        );
    }
}

#[test]
fn a_write_to_sp_below_the_limit_raises_stkof_with_nothing_written_or_accessed() {
    for f in forms() {
        let mut c = limited(&f, f.checked + 4);
        let before = c.clone();
        assert_eq!(step(&mut c), STKOF, "{}", f.name);
        assert_eq!(
            c.helpers
                .iter()
                .filter(|h| h.0 == Helper::StackCheck)
                .collect::<Vec<_>>(),
            [&(Helper::StackCheck, vec![u64::from(f.checked)])],
            "{}: the checked value",
            f.name
        );
        assert_eq!(c.kinds, [], "{}: no access", f.name);
        assert_eq!(c.mem, before.mem, "{}: memory unchanged", f.name);
        assert_eq!(
            c.regs, before.regs,
            "{}: SP and registers unchanged",
            f.name
        );
    }
}

#[test]
fn the_check_precedes_the_first_access_and_the_sp_write() {
    for f in forms() {
        let ops = ops_of(&limited(&f, f.checked));
        let check = ops.iter().position(is_check).expect("a check");
        let first = ops
            .iter()
            .position(|op| {
                matches!(op, Op::Load { .. } | Op::Store { .. })
                    || matches!(op, Op::SetReg(reg, _) if *reg == StateReg::Gpr(Gpr::SP).id())
            })
            .expect("an access or the SP write");
        assert!(
            check < first,
            "{}: check {check}, first effect {first}",
            f.name
        );
        assert_eq!(
            ops.iter().filter(|op| is_check(op)).count(),
            1,
            "{}",
            f.name
        );
    }
}

#[test]
fn without_a_limit_no_code_is_emitted() {
    for f in forms() {
        let mut c = limited(&f, 0);
        c.stack_limits = false;
        assert!(!has_check_code(&ops_of(&c)), "{}", f.name);
        assert_eq!(step(&mut c), Outcome::Completed, "{}", f.name);
        assert_eq!(c.regs[13], f.new_sp, "{}", f.name);
        assert_eq!(
            c.helpers
                .iter()
                .filter(|h| h.0 == Helper::StackCheck)
                .count(),
            0
        );
    }
}

#[test]
fn the_limit_is_read_once_per_block() {
    // push {r0}; push {r1}; sub sp, #8
    let c = with_code(&[0xB401, 0xB402, 0xB082], 0);
    let ops = translate_at(&c, 3).block.ops().to_vec();
    assert_eq!(ops.iter().filter(|op| reads_splim(op)).count(), 1);
    assert_eq!(ops.iter().filter(|op| is_check(op)).count(), 3);
}

#[test]
fn instructions_that_do_not_write_sp_emit_no_check() {
    // movs r0, #1; adds r0, #1; ldr r0, [r1]; str r0, [r1, #4]; add r0, sp, #8; ldr r0, [sp, #4];
    // str r0, [sp, #-4] (an access below SP, not a modification of it)
    let code = [
        0x2001, 0x3001, 0x6808, 0x6048, 0xA802, 0x9801, 0xF84D, 0x0C04,
    ];
    let c = with_code(&code, SP);
    assert!(!has_check_code(translate_at(&c, 7).block.ops()));
}

#[test]
fn a_conditional_sp_write_checks_only_when_it_executes() {
    // it ne; subne sp, #8 with the limit between SP - 8 and SP
    for (z, outcome) in [(false, STKOF), (true, Outcome::Completed)] {
        let mut c = with_code(&[0xBF18, 0xB082], SP - 4);
        c.z = z;
        assert_eq!(exec(&mut c, 2).0, outcome, "z = {z}");
        assert_eq!(c.regs[13], SP, "z = {z}: SP is not written either way");
    }
}

#[test]
fn stkof_comes_before_unaligned() {
    // str r0, [sp, #-3]!: the address SP - 3 is misaligned, the new SP is SP - 4.
    let mut c = with_code(&[0xF84D, 0x0D03], SP);
    c.unalign_trp = true;
    assert_eq!(step(&mut c), STKOF);
    let mut c = with_code(&[0xF84D, 0x0D03], SP - 4);
    c.unalign_trp = true;
    assert_eq!(step(&mut c), Outcome::Exception(UNALIGNED));
}

#[test]
fn the_new_sp_is_checked_without_its_bits_1_0() {
    // mov sp, r0 with r0 = limit + 3: SP becomes the limit, which does not violate it.
    let mut c = with_code(&[0x4685], SP - 64);
    c.regs[0] = SP - 64 + 3;
    assert_eq!(step(&mut c), Outcome::Completed);
    assert_eq!(c.regs[13], SP - 64);
    // r0 = limit - 1: SP would become limit - 4.
    let mut c = with_code(&[0x4685], SP - 64);
    c.regs[0] = SP - 64 - 1;
    assert_eq!(step(&mut c), STKOF);
    assert_eq!(c.helpers[0].1, [u64::from(SP - 64 - 4)]);
}

#[test]
fn ldr_to_sp_is_not_checked() {
    // ldr.w sp, [r0] with a value below the limit (§7.1 RBRLT, §11 Q5).
    let mut c = with_code(&[0xF8D0, 0xD000], SP);
    c.regs[0] = 0x2000_0800;
    c.write_bytes(0x2000_0800, &(SP - 0x800).to_le_bytes());
    assert!(!has_check_code(&ops_of(&c)));
    assert_eq!(step(&mut c), Outcome::Completed);
    assert_eq!(c.regs[13], SP - 0x800);
}

#[test]
fn the_check_reports_the_faulting_instruction_and_keeps_the_earlier_ones() {
    // movs r0, #1; sub sp, #8
    let mut c = with_code(&[0x2001, 0xB082], SP);
    let (outcome, _) = exec(&mut c, 2);
    assert_eq!(outcome, STKOF);
    assert_eq!(c.starts.last().map(|s| s.0), Some(PC + 2), "the SP write");
    assert_eq!(c.regs[0], 1, "the first instruction completed");
}
