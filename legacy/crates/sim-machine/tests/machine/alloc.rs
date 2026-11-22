//! Zero allocation in the run loop (coding-guidelines.md, "Runtime hygiene"): once the code is translated
//! and the buffers have their capacity, running the busy program (interrupts, timers, a DMA started by a
//! timer, MMIO, instants with deliveries) allocates nothing, built without a recorder or with a counting one
//! (PROF1-17-no-alloc).

use sim_machine::{EngineConfig, Recorder};

use crate::models::block_copier::BlockCopier;
use crate::models::toggle::Toggle;

use crate::support::*;

/// The warm-up after which the busy program's code is translated: the interrupts reach the program at changing
/// places, and a block that starts at a new place is translated when one is first reached. Run in one call, the
/// program has reached the last of them by 500 µs (60 blocks, and none more in the 20 ms after).
const WARM_UP: u64 = 500;

/// The allocations of 5 µs of the busy program after [`WARM_UP`] µs, on a machine built with `recorder`.
fn steady_allocations(recorder: Recorder) -> u64 {
    let mut r = testbed_with(BUSY, EngineConfig::default(), |d, _| d.profiler(recorder));
    r.m.run_for(us(WARM_UP)).unwrap();
    let (blocks, log) = (r.m.jit_cache_size(), r.device().log_capacity());
    let counts = allocation_counter::measure(|| {
        r.m.run_for(us(5)).unwrap();
    });
    assert_eq!(
        r.m.jit_cache_size(),
        blocks,
        "the window translated no block"
    );
    assert_eq!(
        r.device().log_capacity(),
        log,
        "the device's own log did not grow"
    );
    counts.count_total
}

#[test]
fn the_steady_run_loop_does_not_allocate() {
    assert_eq!(steady_allocations(Recorder::off()), 0);
}

#[test]
fn prof1_17_a_counting_run_loop_does_not_allocate() {
    assert_eq!(steady_allocations(Recorder::counting()), 0);
}

/// Where the block copier's registers lie (`firmware.s` `BLOCKCP`).
const BLOCK_COPIER: u32 = 0x4000_3800;

/// The allocations of 20 µs of `block_copy_test` after 200 µs of warm-up, on a machine built with `recorder`, and
/// the blocks that ended in them and that the bus copied in one step. Every block is a deferred writer's grant
/// change at its start and its end (a flip of its grant cell's readers that makes every page of guest memory slow,
/// more than one `BTreeMap` node holds), a `Bus::copy`, and an exception whose stacking hits the stack page the
/// end's flip made slow.
fn block_copy_allocations(recorder: Recorder) -> (u64, u32, u32) {
    let mut copier = None;
    let mut r = testbed_with(BLOCK_COPY, EngineConfig::default(), |d, _| {
        d.profiler(recorder);
        let c = d.mapped("blocks", BlockCopier::default(), BLOCK_COPIER, 0x400);
        d.bus.input(c.port(()));
        c.irq().to(d.cpu.irq(2));
        copier = Some(c);
    });
    let copier = copier.unwrap().handle(&r.m);
    r.m.run_for(us(200)).unwrap();
    let before = (r.m.model(copier).blocks(), r.m.model(copier).made());
    let counts = allocation_counter::measure(|| {
        r.m.run_for(us(20)).unwrap();
    });
    let after = (r.m.model(copier).blocks(), r.m.model(copier).made());
    (counts.count_total, after.0 - before.0, after.1 - before.1)
}

/// Deferred writers' blocks, their flips and the stacking on a flipped page allocate nothing in steady state: the
/// bulk copy's chunk list, the page view's flipped list and its slow pages are buffers the machine owns.
#[test]
fn deferred_blocks_and_stacking_on_a_flipped_page_do_not_allocate() {
    for recorder in [Recorder::off(), Recorder::counting()] {
        let (allocations, blocks, made) = block_copy_allocations(recorder);
        assert!(blocks >= 5, "{blocks} blocks");
        assert_eq!(made, blocks, "every block in one step");
        assert_eq!(allocations, 0);
    }
}

/// The device of [`toggled_loop`], behind a [`Toggle`].
const LOOP_DEVICE: u32 = 0x4000_0000;
/// The store the toggle ends silently and toggles its cell at.
const LOOP_TOGGLE: u32 = LOOP_DEVICE + crate::models::TOGGLE_AT;

/// A machine whose firmware stores to the toggle in front of the device and then loads the device's register, 255
/// times (`s2_ptr_mmio` style): each store writes the toggle's cell, which flips the place of the load (its walk read
/// the cell), and the next load walks again.
fn toggled_loop() -> sim_machine::Machine {
    use crate::counts::{FLASH, SRAM, firmware, mov32};
    use sim_machine::Memory;
    let (mut d, _) = crate::desc::TestBoard::clocked(100_000_000);
    d.jit(EngineConfig::compile_first());
    d.profiler(Recorder::counting());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x1_0000, Memory::ram);
    let toggle = d.part("toggle", Toggle::default());
    let device = crate::models::device::Device::default();
    let device = d.behind(("device", device), LOOP_DEVICE, 0x400, toggle.middleware());
    d.bus.input(device.port(()));
    // str r3, [r0]; ldr r3, [r1]
    let turn = [0x6003, 0x680B];
    let body = [mov32(1, LOOP_DEVICE).as_slice(), &turn].concat();
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &firmware(LOOP_TOGGLE, &body, 255, &[])));
    m
}

/// A loop that flips the place of the same load and walks it again allocates nothing in steady state.
#[test]
fn flipping_and_walking_one_place_again_does_not_allocate() {
    use sim_profile::Counter;
    let mut m = toggled_loop();
    // Short runs end at many places of the loop: each block that starts there is translated before the window.
    for _ in 0..60 {
        m.run_for(sim_periph::SimDuration::from_ns(310).unwrap())
            .unwrap();
    }
    let before = m.profiler().counts();
    let counts = allocation_counter::measure(|| {
        m.run_for(us(5)).unwrap();
    });
    let since = m.profiler().counts().since(&before);
    assert!(since[Counter::CacheFlips] > 10, "{since:?}");
    assert_eq!(counts.count_total, 0, "{since:?}");
}

/// Where [`stalling_loop`]'s model lies.
const TICKED: u32 = 0x4000_0000;

/// A register whose write stalls until the model's next tick, every microsecond, on a timeline without a next
/// change: the tick's write of `ticks`, which the attempt read, wakes the hold.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod ticked {
    use sim_periph::model::Reply;
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, Instant, State};

    /// The description.
    pub struct Ticked {}

    struct Model {
        ticks: State<u64>,
        passed: State<u64>,
        stalls: State<u64>,
    }

    impl Model {
        /// The tick count, one more at the next whole microsecond.
        fn tick_due(&self) -> impl Timeline<Value = u64> {
            let next = *self.ticks + 1;
            Step::now(*self.ticks).then_at(Instant::from_ps(next * 1_000_000), next)
        }

        #[on(self.tick_due())]
        fn tick(&mut self) {
            *self.ticks += 1;
        }

        /// Stalls until a tick after the last write that passed.
        #[write(REG)]
        fn wait(&mut self) -> Reply<(), BusError> {
            if *self.passed == *self.ticks {
                *self.stalls += 1;
                return Reply::stall_until(&Step::now(true), false);
            }
            *self.passed = *self.ticks;
            Reply::ok(())
        }

        /// The writes that stalled.
        pub(crate) fn stalls(&self) -> u64 {
            *self.stalls
        }
    }
}

/// A machine whose firmware writes the [`ticked::Ticked`] register 255 times: each write stalls until the next tick.
fn stalling_loop() -> (sim_machine::Machine, crate::desc::Held<ticked::Ticked>) {
    use crate::counts::{FLASH, SRAM, firmware};
    use sim_machine::Memory;
    let (mut d, _) = crate::desc::TestBoard::clocked(100_000_000);
    d.jit(EngineConfig::compile_first());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x1_0000, Memory::ram);
    let ticked = d.mapped("ticked", ticked::Ticked::default(), TICKED, 0x400);
    let mut m = d.build().unwrap();
    // str r1, [r0]
    assert!(m.write_memory(FLASH, &firmware(TICKED, &[0x6001], 255, &[])));
    (m, ticked)
}

/// The repeats of a held stall allocate nothing in steady state: each stalled access's attempt records into its
/// instance's buffer and hands the reads over to the machine's hold buffer, its listing takes a free bit and a kept
/// read list and lists the reads in its model's table, the tick's flip marks the hold's bit, and the hold's end
/// forgets the listing and frees its bit.
#[test]
fn a_stalling_access_allocates_nothing() {
    let (mut m, ticked) = stalling_loop();
    let ticked = ticked.handle(&m);
    m.run_for(us(20)).unwrap();
    let before = m.model(ticked).stalls();
    let counts = allocation_counter::measure(|| {
        m.run_for(us(20)).unwrap();
    });
    let stalls = m.model(ticked).stalls() - before;
    assert!(stalls >= 19, "{stalls} stalled writes");
    assert_eq!(counts.count_total, 0);
}
