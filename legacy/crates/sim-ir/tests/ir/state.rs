//! A deterministic `EvalState` for tests: sparse byte memory with a faulting region, register file,
//! helpers that read the register file and an event log.

use std::collections::BTreeMap;

use sim_ir::eval::EvalState;
use sim_ir::testgen::mix;
use sim_ir::{AccessKind, HelperId, RegId, Size, Ty};
use sim_types::Addr;

/// Addresses at or above this fault.
pub(crate) const FAULT_BASE: u32 = 0xF000_0000;
/// This helper faults.
pub(crate) const FAULTING_HELPER: HelperId = HelperId(0xFFFF);

/// Register types used by generated blocks.
pub(crate) const REG_TYPES: [Ty; 16] = [
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I1,
    Ty::I1,
    Ty::I1,
    Ty::I1,
    Ty::I8,
    Ty::I16,
    Ty::I64,
    Ty::I32,
];

/// Observable side effects in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Store(u32, Size, u32, (AccessKind, bool)),
    Helper(HelperId, Vec<u64>, Vec<u64>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TestState {
    pub regs: Vec<u64>,
    pub mem: BTreeMap<u32, u8>,
    pub log: Vec<Event>,
}

impl TestState {
    /// Registers seeded from `seed`, masked to [`REG_TYPES`].
    pub(crate) fn seeded(seed: u64) -> Self {
        let regs = REG_TYPES
            .iter()
            .zip(0u64..)
            .map(|(t, i)| mix(seed ^ i) & t.mask())
            .collect();
        Self {
            regs,
            mem: BTreeMap::new(),
            log: Vec::new(),
        }
    }

    fn byte(&self, a: u32) -> u8 {
        self.mem
            .get(&a)
            .copied()
            .unwrap_or(mix(u64::from(a)).to_le_bytes()[0])
    }
}

impl EvalState for TestState {
    type Fault = u32;

    fn reg(&mut self, reg: RegId) -> u64 {
        self.regs[usize::from(reg.0)]
    }

    fn set_reg(&mut self, reg: RegId, value: u64) {
        self.regs[usize::from(reg.0)] = value;
    }

    fn load(&mut self, addr: Addr, size: Size, _kind: (AccessKind, bool)) -> Result<u32, u32> {
        let a = addr.get();
        if a >= FAULT_BASE {
            return Err(a);
        }
        let bytes = size.bits() / 8;
        Ok((0..bytes).fold(0, |acc, i| {
            acc | u32::from(self.byte(a.wrapping_add(i))) << (8 * i)
        }))
    }

    fn store(
        &mut self,
        addr: Addr,
        size: Size,
        value: u32,
        kind: (AccessKind, bool),
    ) -> Result<(), u32> {
        let a = addr.get();
        if a >= FAULT_BASE {
            return Err(a);
        }
        for i in 0..size.bits() / 8 {
            self.mem
                .insert(a.wrapping_add(i), value.to_le_bytes()[i as usize]);
        }
        self.log.push(Event::Store(a, size, value, kind));
        Ok(())
    }

    fn helper(&mut self, id: HelperId, args: &[u64]) -> Result<u64, u32> {
        if id == FAULTING_HELPER {
            return Err(0xDEAD);
        }
        self.log
            .push(Event::Helper(id, args.to_vec(), self.regs.clone()));
        let seed = args
            .iter()
            .chain(&self.regs)
            .fold(u64::from(id.0), |acc, x| mix(acc ^ x));
        // Helpers may write guest state: the low register gets the seed, like an MSR would.
        self.regs[0] = seed & 0xFFFF_FFFF;
        Ok(seed)
    }
}
