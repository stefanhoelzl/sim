//! The author's test of a frame beside the System Control Space (specs/architecture/interrupts.md, "The core's own
//! registers"), on a chip with a RAM right below it: a return's frame with no word in the space
//! is loaded, and one with a word there is refused. Each runs with the fast path on and off, whole and cut at every
//! cycle, and ends alike. Every expected value is worked out by hand from the rule cited at its test, never taken from a
//! run of the code. The cycles are the test's cost classes: BX 3, a return 10, an entry 12, BKPT 3.

use super::{BKPT, BX_LR, CODE, FLASH, FLASH_SIZE, MSP, RAM, RAM_SIZE, SV_CALL, T, THREAD_PSP};
use super::{cost, handler, machine};
use sim::memory::{Bus, Chip, Shape, Target};
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Freq, Instant};
use sim::{Budget, CoreState};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits, Stop};
use sim_engine::__private::without_fast_path;
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::{Flash, Ram};

/// The RAM below the System Control Space, which begins at its end [DDI0553 rB.z §B8.2 p.266].
pub(super) const BELOW: u32 = 0xE000_D000;
pub(super) const BELOW_SIZE: u32 = 0x1000;
/// `BusFault` [§B3.9 p.80], its enable in SHCSR [§D1.2.233 p.1836], and UNSTKERR in CFSR [§D1.2.7 p.1467-1469].
const BUS_FAULT: u32 = 5;
const BUSFAULTENA: u32 = 1 << 17;
const UNSTKERR: u32 = 1 << 11;

/// The test chip's memories with the RAM below the space.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Memories {
    flash: Flash<FLASH_SIZE>,
    ram: Ram<RAM_SIZE>,
    below: Ram<BELOW_SIZE>,
}

impl Chip for Memories {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<Flash<FLASH_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.flash, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
        },
        Target {
            base: BELOW,
            shape: Shape::of::<Ram<BELOW_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.below, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.below, view, access, value),
        },
    ];
}

/// `SVCall`'s handler at its return by BX LR to Thread mode on the process stack, whose frame is at `frame` in the RAM
/// below the space, of the values 1 to 6, the BKPT behind the BX, and the xPSR's T; `BusFault` enabled.
pub(super) fn returning(frame: u32) -> (Core<Armv8m>, TrackedBus<Memories>) {
    // The flash of the other tests' machine: its vectors and its handlers.
    let flash = machine(&[BX_LR, BKPT], &[]);
    let flash = flash.bus.bus().view(FLASH).expect("the flash has a view");
    let mut bus = Bus::new(Memories {
        flash: Flash,
        ram: Ram,
        below: Ram,
    });
    let own = bus.view_mut(FLASH).expect("the flash has a view");
    own.copy_from_slice(flash);
    let words = [1, 2, 3, 4, 5, 6, CODE + 2, T]
        .map(u32::to_le_bytes)
        .concat();
    let at = (frame - BELOW) as usize;
    let below = bus.view_mut(BELOW).expect("the RAM has a view");
    for (byte, value) in below[at..].iter_mut().zip(words) {
        *byte = value;
    }
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, cost).expect("the test's costs fit a charge");
    arch.reset(&bus, FLASH, true);
    let s = arch.state_mut();
    (s.ipsr, s.active, s.lr) = (SV_CALL, 1 << SV_CALL, THREAD_PSP);
    (s.sp, s.other_sp, s.shcsr) = (MSP, frame, BUSFAULTENA);
    (Core::new(arch), TrackedBus::new(bus))
}

/// The state and the cycles once the return of the frame at `frame` halts, by runs of `step` cycles at most.
fn halted(frame: u32, fast: bool, step: u64) -> (Armv8mState, u64) {
    let (mut core, mut bus) = returning(frame);
    run_to_halt(&mut core, &mut bus, fast, step)
}

/// The state and the cycles once `core` halts, by runs of `step` cycles at most.
pub(super) fn run_to_halt<C: Chip>(
    core: &mut Core<Armv8m>,
    bus: &mut TrackedBus<C>,
    fast: bool,
    step: u64,
) -> (Armv8mState, u64) {
    let translator = if fast {
        Translator::new()
    } else {
        without_fast_path()
    };
    let mut translator = translator.expect("the translator builds");
    let freq = Freq::from_hz(160_000_000).expect("a nonzero frequency");
    let clock = Clock::new(freq, Instant::from_ps(0));
    let mut cycles = 0;
    loop {
        assert!(cycles < 1_000, "a halt");
        let budget = Budget {
            clock: CoreClock::new(clock.renumbered(CycleAt::new(cycles))),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(step),
        };
        let progress = translator.run(core, bus, budget);
        cycles += progress.cycles.get();
        if let CoreState::Stopped { stop, .. } = progress.core {
            assert_eq!(stop, Stop::Halted);
            return (*core.arch().state(), cycles);
        }
    }
}

/// The frame of 32 bytes that ends at the space's first address holds no word of it, so `PopStack` loads it from the
/// memory there [§E2.1.330 p.2056-2058]: the return goes to the BKPT with the frame's registers. The next higher one,
/// whose last word is the space's first, is refused, one of the outcomes of [§B8.2 p.267, RRJHJ], the board's: UNSTKERR,
/// and nothing loaded.
#[test]
fn a_frame_below_the_space_is_loaded_and_one_into_it_is_refused() {
    let last = BELOW + BELOW_SIZE - 0x20;
    for fast in [true, false] {
        let (s, cycles) = halted(last, fast, 1_000);
        assert_eq!((s.pc, s.ipsr, s.cfsr), (CODE + 2, 0, 0), "{fast}");
        assert_eq!(s.r[..4], [1, 2, 3, 4], "{fast}");
        assert_eq!((s.r[12], s.lr, s.sp), (5, 6, last + 0x20), "{fast}");
        assert_eq!(cycles, 3 + 10 + 3, "{fast}");
        assert_eq!(halted(last, fast, 1), (s, cycles), "cut, {fast}");
        let (s, cycles) = halted(last + 4, fast, 1_000);
        assert_eq!((s.pc, s.cfsr), (handler(BUS_FAULT), UNSTKERR), "{fast}");
        assert_eq!((s.r[0], s.r[12], s.other_sp), (0, 0, last + 4), "{fast}");
        assert_eq!(halted(last + 4, fast, 1), (s, cycles), "cut, {fast}");
    }
}
