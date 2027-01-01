//! Tests of single steps of the engine before an entry, with no code run: what each leaves where the code finds it. A
//! step left out ends the process of every test that runs code, so these see it first.

use sim::memory::{Shape, Target};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};
use sim_model_bench::memory::Flash;

use super::*;

const FLASH: u32 = 0x0800_0000;
const LEN: u32 = 0x1_0000;

/// A flash alone, a memory of the map.
struct One;

impl Chip for One {
    type State = Flash<LEN>;
    const TARGETS: &'static [Target<Flash<LEN>>] = &[Target {
        base: FLASH,
        shape: Shape::of::<Flash<LEN>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
}

/// A core at the start of the flash, which holds `B .` (T2, §C2.4.19), and its bus.
fn core() -> (Core<Armv8m>, TrackedBus<One>) {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, |_| sim::time::Cycles1::ONE).expect("a valid configuration");
    (arch.state_mut().t, arch.state_mut().pc) = (1, FLASH);
    let mut bus = Bus::<One>::new(Flash);
    bus.view_mut(FLASH).expect("the flash has bytes")[..2].copy_from_slice(&[0xFE, 0xE7]);
    (Core::new(arch), TrackedBus::new(bus))
}

fn translator() -> Translator<Armv8m, One> {
    Translator::new().expect("the translator builds")
}

/// A new stack's table has the miss stub's address in every entry, the one it is made with.
#[test]
fn a_new_stack_s_table_leads_to_the_miss_stub() {
    let stack = CodeStack::new(0x1230).expect("the stack maps");
    let leads = |entry: &Entry| (entry.pc, entry.code) == (0, 0x1230);
    assert!(stack.context().table.iter().all(leads));
}

/// The refresh of an entry with another bus: the bus's page table, and the memory's host address, that of its first byte
/// in the bus's region.
#[test]
fn a_refresh_writes_the_bus_s_table_and_its_memory_s_address() {
    let (mut core, mut bus) = core();
    let engine = &mut translator().engine;
    let space = native::pointers(&mut Running {
        arch: &mut core.arch,
        tracked: &mut bus.tracked,
    });
    let context = engine.stack.context_mut();
    (context.state, context.space) = space;
    let table = (engine.arena.memory(), engine.table);
    engine.chipset.refresh(&mut engine.stack, table);
    let context = engine.stack.context();
    assert!(core::ptr::eq(context.routes, bus.bus().routes()));
    let bytes = bus.bus().view(FLASH).expect("the flash has bytes");
    assert_eq!(context.host[0], bytes.as_ptr().addr() as u64);
}

/// A translation writes the block's code and marks the bytes it was fetched from.
#[test]
fn a_translation_writes_code_and_marks_what_it_fetched() {
    let (mut core, mut bus) = core();
    let engine = &mut translator().engine;
    engine.spend = Spend::new(CycleCount::new(1));
    let stubs = engine.stubs(&core.arch);
    let mut out = engine.out(&core.arch, stubs);
    let key = core.arch.key();
    let mut running = Running {
        arch: &mut core.arch,
        tracked: &mut bus.tracked,
    };
    let written = Engine::write(&mut running, &mut out, key, Form::Block);
    assert_eq!(written, Ok(()));
    assert!(out.finish().is_ok_and(|bytes| bytes.len() > 0));
    assert!(bus.tracked.code.marked(FLASH) && !bus.tracked.code.marked(FLASH + 4));
}
