//! The author's test of an entry that stores the FP context into a RAM at address 0, on a chip whose first memory for a
//! store it is: a small number left in the address register would be an address of it. The expected values are worked
//! out by hand from `PushStack` [DDI0553 rB.z §E2.1.335 p.2061-2062].

use super::below_scs::run_to_halt;
use super::fp::built;
use super::lazy::{context, frame_words};
use super::{BKPT, FLASH, FLASH_SIZE, RAM_SIZE, SV_CALL, SVC, handler};
use sim::memory::{Bus, Chip, Shape, Target};
use sim_engine::{Core, TrackedBus};
use sim_model_bench::memory::{Flash, Ram};

/// The test chip's memories, the RAM at address 0.
#[derive(Clone, Debug, PartialEq)]
struct Memories {
    flash: Flash<FLASH_SIZE>,
    ram: Ram<RAM_SIZE>,
}

impl Chip for Memories {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: 0,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
        },
        Target {
            base: FLASH,
            shape: Shape::of::<Flash<FLASH_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.flash, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.flash, view, access, value),
        },
    ];
}

/// SVC from a thread with an FP context, LSPEN 0, SP 0x1000: the 17 words lie in the frame, and address 0 to 0x47 stays.
#[test]
fn an_entry_stores_the_context_into_its_frame() {
    let from = built(&[SVC, BKPT], &[], |s| {
        context(s);
        s.fp.set_fpccr(1 << 31);
        s.sp = 0x1000;
    });
    let mut bus: Bus<Memories> = Bus::new(Memories {
        flash: Flash,
        ram: Ram,
    });
    let flash = from.bus.bus().view(FLASH).expect("the flash has a view");
    let own = bus.view_mut(FLASH).expect("the flash has a view");
    own.copy_from_slice(flash);
    let mut core = Core::new(from.core.arch().clone());
    let mut bus = TrackedBus::new(bus);
    let (s, _) = run_to_halt(&mut core, &mut bus, true, 1_000);
    assert_eq!((s.pc, s.cfsr, s.sp), (handler(SV_CALL), 0, 0x1000 - 0x68));
    let ram = bus.bus().view(0).expect("the RAM has a view");
    let stored = frame_words().map(u32::to_le_bytes).concat();
    assert_eq!(ram[0x1000 - 0x48..][..68], stored);
    assert_eq!(ram[..0x48], [0; 0x48]);
}
