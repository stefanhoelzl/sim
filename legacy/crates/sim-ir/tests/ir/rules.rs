//! The IR rules, checked by the builder at append: one rejected case per rule (through the typed builder API
//! where it can express the violation, else through `Block::replay`), plus the accepted edge cases.

use sim_ir::*;

const I: Op = Op::InstrStart { pc: 0, cycles: 1 };

/// A value with index `index` and type `ty`, allocated by a scratch builder (whose ops are dropped: it never
/// starts an instruction).
pub(crate) fn v(index: u32, ty: Ty) -> Val {
    let mut b = Builder::new(0);
    let mut val = b.constant(ty, 0);
    while val.index() < index {
        val = b.constant(ty, 0);
    }
    val
}

fn start() -> Builder {
    let mut b = Builder::new(0);
    b.instr(0, 1);
    b
}

fn finish(b: Builder) -> Result<Block, VerifyError> {
    b.finish(Terminator::Jump(0))
}

fn replay(ops: Vec<Op>) -> Result<Block, VerifyError> {
    Block::replay(0, ops, Terminator::Jump(0))
}

fn type_error(ops: Vec<Op>) -> &'static str {
    match replay(ops) {
        Err(VerifyError::Type { what, .. }) => what,
        other => panic!("expected a type error, got {other:?}"),
    }
}

#[test]
fn block_starts_with_instr_start_at_entry_pc() {
    assert_eq!(finish(Builder::new(0)), Err(VerifyError::NoEntryInstrStart));
    let mut labeled = Builder::new(0);
    let l = labeled.label();
    labeled.bind(l);
    assert_eq!(finish(labeled), Err(VerifyError::NoEntryInstrStart));
    let mut wrong_pc = Builder::new(0);
    wrong_pc.instr(2, 1);
    assert_eq!(finish(wrong_pc), Err(VerifyError::NoEntryInstrStart));
    assert_eq!(
        VerifyError::NoEntryInstrStart.to_string(),
        "block must start with InstrStart at its entry pc"
    );
}

#[test]
fn instructions_start_outside_conditional_regions() {
    let mut b = start();
    let c = b.constant(Ty::I1, 0);
    let l = b.label();
    b.branch_if(c, l);
    b.instr(2, 1);
    b.bind(l);
    assert_eq!(
        finish(b),
        Err(VerifyError::InstrStartInConditional { at: 3 })
    );
}

#[test]
fn values_are_defined_once() {
    let x = v(0, Ty::I32);
    let def = Op::Const(x, 1);
    assert_eq!(
        replay(vec![I, def.clone(), def]),
        Err(VerifyError::Redefined { at: 2, val: x })
    );
}

#[test]
fn values_are_defined_before_use() {
    let x = v(3, Ty::I32);
    let mut b = start();
    b.set_reg(RegId(0), x);
    assert_eq!(finish(b), Err(VerifyError::Undefined { at: 1, val: x }));
    // Defined later in program order is not defined.
    let ops = vec![I, Op::SetReg(RegId(0), x), Op::Const(x, 1)];
    assert_eq!(replay(ops), Err(VerifyError::Undefined { at: 1, val: x }));
}

#[test]
fn values_are_used_with_their_definitions_type() {
    let mut b = start();
    let x = b.constant(Ty::I32, 1);
    let x8 = v(x.index(), Ty::I8);
    b.un(UnOp::Not, x8);
    assert_eq!(
        finish(b),
        Err(VerifyError::Type {
            at: 2,
            what: "value used with a type other than its definition's"
        })
    );
}

#[test]
fn reserved_types_are_rejected_wherever_a_type_is_chosen() {
    type Def = fn(&mut Builder, Val) -> Val;
    let x = |b: &mut Builder| b.get_reg(Ty::I32, RegId(0));
    let cases: [(Ty, Def); 5] = [
        (Ty::F32, |b, _| b.constant(Ty::F32, 0)),
        (Ty::F64, |b, _| b.get_reg(Ty::F64, RegId(1))),
        (Ty::F64, |b, a| b.convert(UnOp::ZeroExtend, Ty::F64, a)),
        (Ty::F32, |b, a| {
            b.load(Ty::F32, a, Size::Word, (AccessKind::Data, false))
        }),
        (Ty::F64, |b, a| b.call_ret(Ty::F64, HelperId(0), &[a])),
    ];
    for (ty, def) in cases {
        let mut b = start();
        let a = x(&mut b);
        let val = def(&mut b, a);
        assert_eq!(val.ty(), ty);
        assert_eq!(
            finish(b),
            Err(VerifyError::ReservedType { at: 2, val }),
            "{ty:?}"
        );
    }
}

#[test]
fn values_defined_in_a_conditional_region_end_with_it() {
    let mut b = start();
    let c = b.constant(Ty::I1, 1);
    let before = b.constant(Ty::I32, 1);
    let l = b.label();
    b.branch_if(c, l);
    let inside = b.constant(Ty::I32, 2);
    b.set_reg(RegId(0), inside);
    b.bind(l);
    b.set_reg(RegId(0), before);
    let ok = b.clone();
    assert!(finish(ok).is_ok());
    b.set_reg(RegId(0), inside);
    assert_eq!(
        finish(b),
        Err(VerifyError::Undefined { at: 8, val: inside })
    );
}

/// Overlapping regions are allowed: binding a label hides every value defined after its first branch, also
/// those of a region still open.
#[test]
fn overlapping_and_nested_regions() {
    let mut b = start();
    let c = b.constant(Ty::I1, 1);
    let (outer, inner, unused) = (b.label(), b.label(), b.label());
    b.bind(unused);
    b.branch_if(c, outer);
    let x = b.constant(Ty::I8, 1);
    b.branch_if(c, inner);
    let y = b.constant(Ty::I8, 2);
    b.set_reg(RegId(1), x);
    b.branch_if(c, outer);
    b.bind(outer);
    let after = b.clone();
    b.bind(inner);
    b.set_reg(RegId(2), c);
    assert!(finish(b).is_ok());
    for hidden in [x, y] {
        let mut b = after.clone();
        b.set_reg(RegId(1), hidden);
        assert_eq!(
            finish(b),
            Err(VerifyError::Undefined {
                at: 10,
                val: hidden
            })
        );
    }
}

#[test]
fn branches_go_forward() {
    let mut b = start();
    let c = b.constant(Ty::I1, 0);
    let l = b.label();
    b.bind(l);
    b.branch_if(c, l);
    assert_eq!(
        finish(b),
        Err(VerifyError::BackwardBranch { at: 3, label: l })
    );
}

#[test]
fn labels_are_bound_once() {
    let mut b = start();
    let l = b.label();
    b.bind(l);
    b.bind(l);
    assert_eq!(
        finish(b),
        Err(VerifyError::LabelRedefined { at: 2, label: l })
    );
}

/// The first unbound branch target in label order is reported.
#[test]
fn branch_targets_are_bound() {
    let mut b = start();
    let c = b.constant(Ty::I1, 0);
    let (bound, first, second) = (b.label(), b.label(), b.label());
    b.branch_if(c, second);
    b.branch_if(c, bound);
    b.branch_if(c, first);
    b.bind(bound);
    assert_eq!(finish(b), Err(VerifyError::LabelUndefined { label: first }));
}

#[test]
fn labels_come_from_the_builder() {
    let mut b = start();
    let c = b.constant(Ty::I1, 0);
    let mine = b.label();
    let forged = LabelId(mine.0 + 1);
    b.branch_if(c, forged);
    assert_eq!(
        finish(b),
        Err(VerifyError::UnknownLabel {
            at: 2,
            label: forged
        })
    );
    let mut b = start();
    b.bind(LabelId(0));
    assert_eq!(
        finish(b),
        Err(VerifyError::UnknownLabel {
            at: 1,
            label: LabelId(0)
        })
    );
}

/// Replayed labels and values keep their indices up to [`MAX_INDEX`]: a forged index cannot make the check
/// tables grow without bound.
#[test]
fn indices_are_bounded() {
    let c = v(0, Ty::I1);
    let def_c = Op::Const(c, 0);
    let forged = LabelId(MAX_INDEX);
    assert_eq!(
        replay(vec![I, def_c.clone(), Op::BranchIf(c, forged)]),
        Err(VerifyError::IndexLimit {
            at: 2,
            index: MAX_INDEX
        })
    );
    let last = LabelId(MAX_INDEX - 1);
    let ops = vec![I, def_c, Op::BranchIf(c, last), Op::Label(last)];
    assert!(replay(ops).is_ok());
    let far = v(MAX_INDEX, Ty::I32);
    assert_eq!(
        replay(vec![I, Op::Const(far, 0)]),
        Err(VerifyError::IndexLimit {
            at: 1,
            index: MAX_INDEX
        })
    );
}

/// The test generator forges values the builder never allocates: the index and type are the given ones, also
/// past [`MAX_INDEX`], and a builder-allocated value of that index and type is equal.
#[test]
fn forged_values_carry_the_given_index_and_type() {
    let forged = sim_ir::testgen::forged_val(MAX_INDEX + 1, Ty::I16);
    assert_eq!((forged.index(), forged.ty()), (MAX_INDEX + 1, Ty::I16));
    assert_eq!(sim_ir::testgen::forged_val(5, Ty::I8), v(5, Ty::I8));
}

/// The typed builder allocates labels up to [`MAX_INDEX`] too; the next allocation is the (sticky) violation and
/// its label is unusable.
#[test]
fn allocated_labels_are_bounded() {
    let mut b = start();
    let c = b.constant(Ty::I1, 0);
    let mut last = b.label();
    while last.0 + 1 < MAX_INDEX {
        last = b.label();
    }
    b.branch_if(c, last);
    b.bind(last);
    assert!(b.clone().finish(Terminator::Jump(0)).is_ok());
    assert_eq!(b.label(), LabelId(MAX_INDEX));
    assert_eq!(
        finish(b),
        Err(VerifyError::IndexLimit {
            at: 4,
            index: MAX_INDEX
        })
    );
}

#[test]
fn registers_keep_one_type_per_block() {
    let mut b = start();
    b.get_reg(Ty::I32, RegId(2));
    b.get_reg(Ty::I8, RegId(2));
    assert_eq!(
        finish(b),
        Err(VerifyError::RegType {
            at: 2,
            reg: RegId(2)
        })
    );
}

#[test]
fn terminator_operands() {
    let mut b = start();
    let c = b.constant(Ty::I1, 0);
    let x = b.constant(Ty::I32, 0);
    let end = |t| b.clone().finish(t);
    assert!(
        end(Terminator::Branch {
            cond: c,
            taken: 1,
            not_taken: 2
        })
        .is_ok()
    );
    assert!(end(Terminator::Indirect(x)).is_ok());
    assert!(end(Terminator::Trap(TrapId(1))).is_ok());
    assert!(end(Terminator::Wait(WaitKind(1))).is_ok());
    let what = "branch condition must be I1, indirect target I32";
    assert_eq!(
        end(Terminator::Indirect(c)),
        Err(VerifyError::Type { at: 3, what })
    );
    assert_eq!(
        end(Terminator::Branch {
            cond: x,
            taken: 1,
            not_taken: 2
        }),
        Err(VerifyError::Type { at: 3, what })
    );
    let y = v(7, Ty::I32);
    assert_eq!(
        end(Terminator::Indirect(y)),
        Err(VerifyError::Undefined { at: 3, val: y })
    );
}

/// The first violation sticks: later ops are dropped unchecked, also when they break a rule themselves.
#[test]
fn the_first_violation_is_reported() {
    let mut b = start();
    let x = b.constant(Ty::I8, 0x100);
    b.get_reg(Ty::I32, RegId(2));
    b.get_reg(Ty::I8, RegId(2));
    b.set_reg(RegId(0), x);
    let first = Err(VerifyError::Type {
        at: 1,
        what: "constant does not fit its type",
    });
    assert_eq!(b.clone().finish(Terminator::Indirect(x)), first);
    assert_eq!(finish(b), first);
}

#[test]
fn constants_fit_their_type() {
    assert_eq!(
        type_error(vec![I, Op::Const(v(0, Ty::I8), 0x100)]),
        "constant does not fit its type"
    );
}

fn with(defs: &[Val], op: Op) -> Vec<Op> {
    let mut ops = vec![I];
    ops.extend(defs.iter().map(|d| Op::Const(*d, 0)));
    ops.push(op);
    ops
}

#[test]
fn binary_and_comparison_types() {
    let (a, b8, c) = (v(0, Ty::I32), v(1, Ty::I8), v(2, Ty::I1));
    let differ = "operand and result types differ";
    assert_eq!(
        type_error(with(&[a, b8], Op::Bin(v(9, Ty::I32), BinOp::Add, a, b8))),
        differ
    );
    let add_i1 = Op::Bin(v(9, Ty::I1), BinOp::Add, c, c);
    assert_eq!(
        type_error(with(&[c], add_i1)),
        "only And, Or, Xor operate on I1"
    );
    assert!(replay(with(&[c], Op::Bin(v(9, Ty::I1), BinOp::Or, c, c))).is_ok());
    let cmp_mixed = Op::Cmp(v(9, Ty::I1), CmpOp::Eq, a, b8);
    assert_eq!(
        type_error(with(&[a, b8], cmp_mixed)),
        "operand types differ"
    );
    let cmp_wide = Op::Cmp(v(9, Ty::I32), CmpOp::Eq, a, a);
    assert_eq!(
        type_error(with(&[a], cmp_wide)),
        "comparison result must be I1"
    );
    let sel_cond = Op::Select(v(9, Ty::I32), a, a, a);
    assert_eq!(
        type_error(with(&[a], sel_cond)),
        "select condition must be I1"
    );
    let sel_mixed = Op::Select(v(9, Ty::I32), c, a, b8);
    assert_eq!(type_error(with(&[a, b8, c], sel_mixed)), differ);
}

#[test]
fn unary_types() {
    let (a, b8, c) = (v(0, Ty::I32), v(1, Ty::I8), v(2, Ty::I1));
    let cases = [
        (v(9, Ty::I8), UnOp::ZeroExtend, a, "extension must widen"),
        (v(9, Ty::I32), UnOp::SignExtend, a, "extension must widen"),
        (v(9, Ty::I64), UnOp::Truncate, a, "truncation must narrow"),
        (
            v(9, Ty::I8),
            UnOp::Not,
            a,
            "operand and result types differ",
        ),
        (v(9, Ty::I1), UnOp::Neg, c, "only Not operates on I1"),
        (
            v(9, Ty::I8),
            UnOp::ByteSwap,
            b8,
            "byte swap needs I16, I32 or I64",
        ),
        (
            v(9, Ty::I32),
            UnOp::SatSigned(0),
            a,
            "saturation width out of range",
        ),
        (
            v(9, Ty::I32),
            UnOp::SatSigned(33),
            a,
            "saturation width out of range",
        ),
        (
            v(9, Ty::I32),
            UnOp::SatUnsigned(32),
            a,
            "saturation width out of range",
        ),
    ];
    for (d, op, x, msg) in cases {
        assert_eq!(
            type_error(with(&[a, b8, c], Op::Un(d, op, x))),
            msg,
            "{op:?}"
        );
    }
    let fine = [
        Op::Un(v(3, Ty::I1), UnOp::Not, c),
        Op::Un(v(4, Ty::I32), UnOp::ByteSwap, a),
        Op::Un(v(5, Ty::I32), UnOp::SatSigned(32), a),
        Op::Un(v(6, Ty::I32), UnOp::SatUnsigned(31), a),
        Op::Un(v(7, Ty::I32), UnOp::Clz, a),
        Op::Un(v(8, Ty::I64), UnOp::SignExtend, a),
        Op::Un(v(9, Ty::I8), UnOp::Truncate, a),
    ];
    let mut ops = with(&[a, b8], Op::Const(c, 1));
    ops.extend(fine);
    assert!(replay(ops).is_ok());
}

#[test]
fn carry_arithmetic_types() {
    let (a, b8, c, c1) = (v(0, Ty::I32), v(1, Ty::I8), v(2, Ty::I1), v(3, Ty::I1));
    let defs = [a, b8, c, c1];
    let add = |res: Val, x: Val, y: Val, cin: Val, flag: Option<Val>| Op::AddCarry {
        res,
        carry: flag,
        overflow: None,
        a: x,
        b: y,
        carry_in: cin,
    };
    let differ = "operand and result types differ";
    assert_eq!(
        type_error(with(&defs, add(v(9, Ty::I32), a, b8, c, None))),
        differ
    );
    assert_eq!(
        type_error(with(&defs, add(v(9, Ty::I1), c, c1, c, None))),
        "carry arithmetic needs I8..I64"
    );
    let flags = "carry in/out and overflow must be I1";
    assert_eq!(
        type_error(with(&defs, add(v(9, Ty::I32), a, a, a, None))),
        flags
    );
    assert_eq!(
        type_error(with(
            &defs,
            add(v(9, Ty::I32), a, a, c, Some(v(10, Ty::I8)))
        )),
        flags
    );
    let sub = Op::SubBorrow {
        res: v(9, Ty::I32),
        borrow: None,
        overflow: Some(v(10, Ty::I8)),
        a,
        b: a,
        borrow_in: c,
    };
    assert_eq!(type_error(with(&defs, sub)), flags);
}

#[test]
fn memory_and_branch_types() {
    let (a, b8, h, c) = (v(0, Ty::I32), v(1, Ty::I8), v(2, Ty::I16), v(3, Ty::I1));
    let defs = [a, b8, h, c];
    let load = |dst, addr| Op::Load {
        dst,
        addr,
        size: Size::Half,
        signed: true,
        kind: AccessKind::Data,
        unprivileged: false,
    };
    assert_eq!(
        type_error(with(&defs, load(v(9, Ty::I32), h))),
        "address must be I32"
    );
    assert_eq!(
        type_error(with(&defs, load(v(9, Ty::I8), a))),
        "value narrower than the access size"
    );
    let store = Op::Store {
        addr: a,
        val: b8,
        size: Size::Word,
        kind: AccessKind::Stack,
        unprivileged: false,
    };
    assert_eq!(
        type_error(with(&defs, store)),
        "value narrower than the access size"
    );
    let byte = Op::Load {
        dst: v(9, Ty::I8),
        addr: a,
        size: Size::Byte,
        signed: false,
        kind: AccessKind::Data,
        unprivileged: false,
    };
    assert!(replay(with(&defs, byte)).is_ok());
    assert_eq!(
        type_error(with(&defs, Op::BranchIf(a, LabelId(0)))),
        "branch condition must be I1"
    );
}

#[test]
fn errors_render_their_location() {
    let val = v(1, Ty::I8);
    let reg = RegId(2);
    let label = LabelId(3);
    let all = [
        (
            VerifyError::InstrStartInConditional { at: 4 },
            "op 4: InstrStart inside a conditional region",
        ),
        (
            VerifyError::Redefined { at: 4, val },
            "op 4: Val { index: 1, ty: I8 } defined twice",
        ),
        (
            VerifyError::ReservedType { at: 4, val },
            "op 4: Val { index: 1, ty: I8 } has a reserved type",
        ),
        (
            VerifyError::RegType { at: 4, reg },
            "op 4: register RegId(2) accessed with a different type",
        ),
        (VerifyError::Type { at: 4, what: "x" }, "op 4: x"),
        (
            VerifyError::BackwardBranch { at: 4, label },
            "op 4: branch to LabelId(3) is not forward",
        ),
        (
            VerifyError::LabelRedefined { at: 4, label },
            "op 4: LabelId(3) defined twice",
        ),
        (
            VerifyError::LabelUndefined { label },
            "LabelId(3) is a branch target but never defined",
        ),
        (
            VerifyError::UnknownLabel { at: 4, label },
            "op 4: LabelId(3) was not allocated by this builder",
        ),
        (
            VerifyError::IndexLimit { at: 4, index: 7 },
            "op 4: value or label index 7 is out of range",
        ),
    ];
    for (e, text) in all {
        assert_eq!(e.to_string(), text);
    }
    let undefined = VerifyError::Undefined { at: 4, val }.to_string();
    assert!(undefined.starts_with("op 4: Val { index: 1, ty: I8 } used before"));
}
