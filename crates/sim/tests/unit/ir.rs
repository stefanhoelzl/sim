//! The unit builder: the 65th instruction rejected, `Next` resolved to the next pc on the last instruction and before
//! a non-adjacent one, and the ops it records.

use sim::Slot;
use sim::ir::{BinOp, Extend, Header, MAX_INSTRUCTIONS, Unit, UnitFull};
use sim::memory::{Align, Width};
use sim::time::Cycles1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum R {
    A,
}

impl Slot for R {
    const COUNT: usize = 1;

    fn index(self) -> usize {
        self as usize
    }
}

fn header(addr: u32) -> Header {
    Header {
        addr,
        len: 2,
        cost: Cycles1::ONE,
    }
}

fn ops(unit: &Unit<R>, index: usize) -> Vec<String> {
    unit.instructions()[index]
        .ops()
        .iter()
        .map(|op| format!("{op:?}"))
        .collect()
}

#[test]
fn the_65th_instruction_is_rejected() {
    let mut rejected = None;
    let unit = Unit::<R>::build(header(0), |u, _| {
        for k in 1..MAX_INSTRUCTIONS {
            u.declare(header(2 * u32::try_from(k).unwrap()))?;
        }
        rejected = Some(u.declare(header(0x1000)).map(|_| ()));
        Ok::<(), UnitFull>(())
    })
    .unwrap();
    assert_eq!(rejected, Some(Err(UnitFull)));
    assert_eq!(unit.instructions().len(), 64);
    assert_eq!(unit.instructions()[63].addr(), 126);
    assert_eq!(unit.instructions()[62].falls_into(), Some(63));
    assert_eq!(unit.instructions()[63].falls_into(), None);
    assert_eq!(UnitFull.to_string(), "a unit holds at most 64 instructions");
}

#[test]
fn the_builders_error_is_the_units() {
    assert_eq!(Unit::<R>::build(header(0), |_, _| Err("no")), Err("no"));
}

#[test]
fn next_on_the_last_instruction_is_its_fall_through_pc() {
    let unit = Unit::<R>::build(
        Header {
            addr: 0xFFFF_FFFE,
            len: 4,
            cost: Cycles1::ONE,
        },
        |u, entry| {
            u.define(entry, |i| {
                let one = i.constant(1);
                i.branch_next(one);
            });
            Ok::<(), UnitFull>(())
        },
    )
    .unwrap();
    assert_eq!(ops(&unit, 0)[1], "Branch { cond: Temp(0), target: Next }");
    assert_eq!(unit.instructions()[0].next_pc(), 0x2);
    assert_eq!(unit.instructions()[0].falls_into(), None);
}

#[test]
fn next_before_a_non_adjacent_instruction_leaves_the_unit() {
    let unit = Unit::<R>::build(header(0x10), |u, _| {
        u.declare(header(0x20))?;
        u.declare(header(0x22))?;
        u.declare(header(0x12))?;
        Ok::<(), UnitFull>(())
    })
    .unwrap();
    let falls: Vec<_> = unit
        .instructions()
        .iter()
        .map(|i| (i.next_pc(), i.falls_into()))
        .collect();
    assert_eq!(
        falls,
        [(0x12, None), (0x22, Some(2)), (0x24, None), (0x14, None)]
    );
}

/// Two instructions: the second uses every op; the entry is defined twice.
fn sample() -> Unit<R> {
    Unit::build(header(0x10), |u, entry| {
        let second = u.declare(Header {
            addr: 0x12,
            len: 4,
            cost: Cycles1::new(3).unwrap(),
        })?;
        u.define(second, |i| {
            let reg = i.get(R::A);
            let addr = i.constant(0x20);
            let loaded = i.load(addr, Width::W16, Extend::Sign, Align::Natural);
            let sum = i.binary(BinOp::Add, reg, loaded);
            let chosen = i.select(sum, reg, loaded);
            i.store(addr, chosen, Width::W8, Align::Any);
            i.charge(sum);
            i.set(R::A, chosen);
            i.branch(sum, entry);
            i.goto(chosen);
            i.sync(reg);
        });
        u.define(entry, |i| {
            let seven = i.constant(7);
            i.set(R::A, seven);
        });
        u.define(entry, |i| {
            let pc = i.constant(0x12);
            i.goto(pc);
        });
        Ok::<(), UnitFull>(())
    })
    .unwrap()
}

#[test]
fn the_builder_records_ops_with_temporaries_per_instruction() {
    let unit = sample();
    let [entry, second] = unit.instructions() else {
        panic!("two instructions")
    };
    assert_eq!(
        (second.addr(), second.next_pc(), second.cost().get()),
        (0x12, 0x16, 3)
    );
    assert_eq!((entry.falls_into(), second.falls_into()), (Some(1), None));
    assert_eq!((entry.temps(), second.temps(), unit.temps()), (2, 5, 5));
    assert_eq!(
        ops(&unit, 1),
        [
            "Get { dst: Temp(0), slot: A }",
            "Const { dst: Temp(1), value: 32 }",
            "Load { dst: Temp(2), addr: Temp(1), width: W16, extend: Sign, align: Natural }",
            "Binary { op: Add, dst: Temp(3), a: Temp(0), b: Temp(2) }",
            "Select { dst: Temp(4), cond: Temp(3), a: Temp(0), b: Temp(2) }",
            "Store { addr: Temp(1), value: Temp(4), width: W8, align: Any }",
            "Charge { amount: Temp(3) }",
            "Set { slot: A, src: Temp(4) }",
            "Branch { cond: Temp(3), target: Instruction(0) }",
            "Goto { pc: Temp(4) }",
            "Sync { pc: Temp(0) }",
        ]
    );
    assert_eq!(
        ops(&unit, 0),
        [
            "Const { dst: Temp(0), value: 7 }",
            "Set { slot: A, src: Temp(0) }",
            "Const { dst: Temp(1), value: 18 }",
            "Goto { pc: Temp(1) }",
        ]
    );
}
