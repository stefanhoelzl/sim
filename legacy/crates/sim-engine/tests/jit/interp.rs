//! The interpreter's loads and stores, each path with and without the actions of the code hooks at its site, in
//! one environment type (the paths are one copy of the interpreter's loop per environment).

use std::sync::Arc;

use sim_engine::testing::{self, EverySite, SiteKind};
use sim_engine::{CodeHooks, EngineConfig, Exit};
use sim_ir::{AccessKind, Builder, RegId, Size, Terminator, Ty};

use crate::support::{
    ENTRY, Event, FAULT_BASE, MMIO, OneBlock, RAM, TestEnv, initial_byte, jit_with,
};

/// The value register 1 holds before the access (what a store writes).
const VALUE: u32 = 0x1234_5678;

/// Where an access goes, and so which path it takes.
#[derive(Clone, Copy, Debug)]
enum Target {
    /// RAM: the fast path.
    Ram,
    /// MMIO: the slow path, through the environment.
    Mmio,
    /// Unmapped: the slow path, and the environment faults.
    Unmapped,
}

impl Target {
    const ALL: [Self; 3] = [Self::Ram, Self::Mmio, Self::Unmapped];

    const fn addr(self) -> u32 {
        match self {
            Self::Ram => RAM + 0x10,
            Self::Mmio => MMIO + 0x10,
            Self::Unmapped => FAULT_BASE,
        }
    }
}

/// The word of the initial memory pattern at `addr`.
fn initial_word(addr: u32) -> u64 {
    u64::from(u32::from_le_bytes(
        [0, 1, 2, 3].map(|i| initial_byte(addr + i)),
    ))
}

/// One interpreted block that loads (or, if `store`, stores register 1) at the address in register 0, `target`'s;
/// with `acts` the hooks act at every site. Returns the exit, register 1, the environment and what the hooks
/// counted of fast accesses and slow calls.
fn access(store: bool, target: Target, acts: bool) -> (Exit<u32>, u64, TestEnv, u64, u64) {
    let every = EverySite::new();
    let hooks: Arc<dyn CodeHooks> = if acts {
        Arc::<EverySite>::clone(&every)
    } else {
        testing::no_hooks()
    };
    let mut j = jit_with(EngineConfig::interpret_only(), hooks, |_| false);
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 1);
    let addr = b.get_reg(Ty::I32, RegId(0));
    let size = Size::Word;
    if store {
        let v = b.get_reg(Ty::I32, RegId(1));
        b.store(addr, v, size, (AccessKind::Data, false));
    } else {
        let v = b.load(Ty::I32, addr, size, (AccessKind::Data, false));
        b.set_reg(RegId(1), v);
    }
    let mut env = TestEnv::new(OneBlock(b.finish(Terminator::Jump(ENTRY + 4)).unwrap()));
    env.core[0] = u64::from(target.addr());
    env.core[1] = u64::from(VALUE);
    let exit = j.step(ENTRY, &mut env).unwrap().exit;
    if store && matches!(target, Target::Ram) {
        let mut word = [0; 4];
        assert!(j.memory().read(target.addr(), &mut word));
        assert_eq!(u32::from_le_bytes(word), VALUE, "stored to RAM");
    }
    let fast = every.count(if store {
        SiteKind::FastStore
    } else {
        SiteKind::FastLoad
    });
    let slow = every.count(SiteKind::SlowCall);
    (exit, env.reg(1), env, fast, slow)
}

/// [`access`] with `store`, `target` and `acts` shows its path: the exit, the counts of the hooks, register 1 and
/// the MMIO write.
fn check(store: bool, target: Target, acts: bool) {
    let at = format!("store {store}, {target:?}, actions {acts}");
    let (exit, r1, env, fast, slow) = access(store, target, acts);
    let addr = target.addr();
    let (expected_exit, counted) = match target {
        Target::Ram => (Exit::Stepped, (1, 0)),
        Target::Mmio => (Exit::Stepped, (0, 1)),
        Target::Unmapped => (Exit::Fault(addr), (0, 1)),
    };
    assert_eq!(exit, expected_exit, "{at}");
    assert_eq!((fast, slow), if acts { counted } else { (0, 0) }, "{at}");
    let loaded = match (store, target) {
        (false, Target::Ram | Target::Mmio) => initial_word(addr),
        _ => u64::from(VALUE),
    };
    assert_eq!(r1, loaded, "{at}");
    let mmio_write = env
        .mmio
        .log
        .iter()
        .any(|e| matches!(e, Event::Write(a, ..) if *a == addr));
    assert_eq!(mmio_write, store && matches!(target, Target::Mmio), "{at}");
}

/// Fast to RAM, slow to MMIO, faulting at an unmapped address; a load sets its register unless it faults, a store
/// reaches its target. With actions, the fast access counts as fast and the slow one as a slow call; without, the
/// hooks count nothing.
#[test]
fn interpreted_accesses_take_every_path_with_and_without_actions() {
    for acts in [false, true] {
        for store in [false, true] {
            for target in Target::ALL {
                check(store, target, acts);
            }
        }
    }
}
