//! Builder: every method appends the documented op and the result is well-formed.

use sim_ir::*;

#[test]
fn builder_emits_every_op_kind() {
    let mut b = Builder::new(0x40);
    b.instr(0x40, 4);
    let r = b.get_reg(Ty::I32, RegId(1));
    let k = b.constant(Ty::I32, 4);
    let sum = b.bin(BinOp::Add, r, k);
    let neg = b.un(UnOp::Neg, sum);
    let wide = b.convert(UnOp::ZeroExtend, Ty::I64, neg);
    let c = b.cmp(CmpOp::LtUnsigned, r, k);
    let sel = b.select(c, r, k);
    let (s, carry, ov) = b.add_carry(r, k, c);
    let (d, _, _) = b.sub_borrow(r, k, c);
    let ld = b.load_signed(Ty::I32, sel, Size::Half, (AccessKind::Stack, false));
    b.store(sel, ld, Size::Byte, (AccessKind::Data, false));
    let failed = b.cmp(CmpOp::Eq, ld, k);
    b.call(HelperId(1), &[s, d]);
    let h = b.call_ret(Ty::I64, HelperId(2), &[wide]);
    let skip = b.label();
    let other = b.label();
    assert_ne!(skip, other);
    b.branch_if(failed, skip);
    b.set_reg(RegId(2), s);
    b.bind(skip);
    b.bind(other);
    b.set_reg(RegId(3), h);
    let block = b
        .finish(Terminator::Branch {
            cond: carry,
            taken: 0x80,
            not_taken: 0x44,
        })
        .unwrap();
    assert_eq!(block.entry_pc(), 0x40);
    assert_eq!(block.ops().len(), 20);
    let indices: Vec<u32> = [r, k, sum, neg, wide, c, sel, s, carry, ov]
        .iter()
        .map(|v| v.index())
        .collect();
    assert_eq!(indices, (0..10).collect::<Vec<_>>());
    assert_eq!(
        (wide.ty(), c.ty(), carry.ty(), failed.ty()),
        (Ty::I64, Ty::I1, Ty::I1, Ty::I1)
    );
}

#[test]
fn multi_result_ops_record_their_operands() {
    let mut b = Builder::new(0);
    b.instr(0, 1);
    let r = b.get_reg(Ty::I32, RegId(1));
    let k = b.constant(Ty::I32, 4);
    let c = b.cmp(CmpOp::LtUnsigned, r, k);
    let (s, carry, ov) = b.add_carry(r, k, c);
    let (d, borrow, ov2) = b.sub_borrow(r, k, c);
    let wide = b.convert(UnOp::ZeroExtend, Ty::I64, s);
    let h = b.call_ret(Ty::I64, HelperId(2), &[wide]);
    b.set_reg(RegId(2), d);
    b.set_reg(RegId(3), h);
    let block = b.finish(Terminator::Jump(4)).unwrap();
    let carry_op = Op::AddCarry {
        res: s,
        carry: Some(carry),
        overflow: Some(ov),
        a: r,
        b: k,
        carry_in: c,
    };
    let borrow_op = Op::SubBorrow {
        res: d,
        borrow: Some(borrow),
        overflow: Some(ov2),
        a: r,
        b: k,
        borrow_in: c,
    };
    let helper_op = Op::Helper {
        dst: Some(h),
        id: HelperId(2),
        args: [wide].as_slice().into(),
    };
    assert_eq!(block.ops()[4..6], [carry_op, borrow_op]);
    assert_eq!(block.ops()[7], helper_op);
}

#[test]
fn finish_reports_front_end_bugs() {
    let mut b = Builder::new(0);
    b.instr(4, 1);
    assert_eq!(
        b.finish(Terminator::Jump(8)),
        Err(VerifyError::NoEntryInstrStart)
    );
}

#[test]
fn memory_kinds_name_their_access_kind_and_privilege() {
    let kinds = [
        (AccessKind::Data, false),
        (AccessKind::Data, true),
        (AccessKind::Stack, false),
        (AccessKind::VectorFetch, false),
    ];
    assert_eq!(
        kinds.map(|k| {
            let mut b = Builder::new(0);
            b.instr(0, 1);
            let a = b.get_reg(Ty::I32, RegId(0));
            let _ = b.load(Ty::I32, a, Size::Word, k);
            match b.finish(Terminator::Jump(4)).unwrap().ops().last() {
                Some(&Op::Load {
                    kind, unprivileged, ..
                }) => (kind, unprivileged),
                op => panic!("not a load: {op:?}"),
            }
        }),
        [
            (AccessKind::Data, false),
            (AccessKind::Data, true),
            (AccessKind::Stack, false),
            (AccessKind::VectorFetch, false)
        ],
        "an unprivileged load or store is a data access made unprivileged"
    );
}

/// A block with every op kind and three register accesses: `r1: I32` read, `r2: I32` and `r3: I8` written.
fn every_op_kind() -> Block {
    let mut b = Builder::new(0x40);
    b.instr(0x40, 4);
    let r = b.get_reg(Ty::I32, RegId(1));
    let k = b.constant(Ty::I32, 4);
    let sum = b.bin(BinOp::Add, r, k);
    let neg = b.un(UnOp::Neg, sum);
    let c = b.cmp(CmpOp::LtUnsigned, r, k);
    let sel = b.select(c, r, neg);
    let (s, carry, _) = b.add_carry(r, k, c);
    let (d, _, _) = b.sub_borrow(r, k, c);
    let ld = b.load_signed(Ty::I32, sel, Size::Half, (AccessKind::Stack, false));
    b.store(sel, ld, Size::Byte, (AccessKind::Data, false));
    b.call(HelperId(1), &[s, d]);
    let skip = b.label();
    b.branch_if(carry, skip);
    b.set_reg(RegId(2), s);
    b.bind(skip);
    let byte = b.constant(Ty::I8, 7);
    b.set_reg(RegId(3), byte);
    b.finish(Terminator::Indirect(ld)).unwrap()
}

/// Mapping the registers calls the map once per access in program order with the access's type and changes
/// nothing else: mapped there and back, the block is the same.
#[test]
fn mapping_the_registers_visits_each_access_in_order_and_keeps_every_other_op() {
    let block = every_op_kind();
    let mut seen = Vec::new();
    let mapped = block
        .clone()
        .try_map_regs(|r, ty| {
            seen.push((r, ty));
            Ok::<_, ()>(u32::from(r.0) + 100)
        })
        .unwrap();
    assert_eq!(
        seen,
        [(RegId(1), Ty::I32), (RegId(2), Ty::I32), (RegId(3), Ty::I8)]
    );
    assert!(matches!(mapped.ops()[1], Op::GetReg(_, 101)));
    assert_eq!(
        (mapped.entry_pc(), mapped.exit()),
        (block.entry_pc(), block.exit())
    );
    let back = mapped
        .try_map_regs(|r, _| Ok::<_, ()>(RegId(u16::try_from(r - 100).unwrap())))
        .unwrap();
    assert_eq!(back, block);
}

/// The first error of the map ends the mapping and is its result.
#[test]
fn the_first_mapping_error_is_the_result() {
    let mut calls = 0;
    let r = every_op_kind().try_map_regs(|r, _| {
        calls += 1;
        if r == RegId(2) { Err(r) } else { Ok(r) }
    });
    assert_eq!((r, calls), (Err(RegId(2)), 2));
}
