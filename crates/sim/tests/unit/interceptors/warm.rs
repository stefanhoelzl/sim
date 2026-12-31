//! What a catch-up's `Bytes` answer by range, and that the starts, the catch-ups, and the ends of a master's transfers
//! allocate nothing.

use core::ops::Range;

use sim::memory::{
    Bus, BusFault, Chip, Interceptor, Master, Shape, Target, TransferPlan, Transfers, View,
};
use sim_test_support::allocations;

use super::toy::{self, Regs, STORES, at, every, flash, memory, plain, ps, word, words};

const RAM: u32 = 0x1000;
const LOW: u32 = 0x2000;
const HIGH: u32 = 0x2100;
const FLASH: u32 = 0x3000;
const DMA: u32 = 0x6000;

/// The answers, in their order, and the bytes that a load read.
#[derive(Clone, Debug, PartialEq)]
struct Asked(Vec<Result<(), BusFault>>, [u8; 8]);
/// The chip whose catch-up asks them.
struct Asking;
impl Chip for Asking {
    type State = Asked;
    const TARGETS: &'static [Target<Asked>] = &[
        plain::<_, 0x100>(RAM),
        flash::<_, 64, STORES>(FLASH),
        Target {
            base: DMA,
            shape: Shape::of::<Regs<4>>(),
            read: |_, _, _| Ok(0),
            write: |_, view, _, _| {
                view.intercept(toy::output(RAM, 1));
                Ok(())
            },
        },
    ];
    const MASTERS: &'static [Master<Asked>] = &[Master {
        target: DMA,
        wake: |_, _, _| None,
        answer: |_, _, _, _| None,
    }];
    const INTERCEPTORS: &'static [Interceptor<Asked>] = &[Interceptor {
        target: DMA,
        catch_up: |asked, bytes, _| {
            let end = RAM + 0x100;
            asked.0 = vec![
                bytes.copy(RAM, RAM + 0x20, 8),
                bytes.copy(FLASH, RAM + 0x40, 8),
                bytes.copy(RAM + 1, RAM + 0x63, 5),
                bytes.copy(RAM, RAM + 0x70, 0),
                bytes.store_slice(RAM + 0x81, &[1, 2, 3]),
                bytes.load_slice(RAM + 0x7F, &mut asked.1),
                // Faults from here on.
                bytes.copy(RAM, FLASH, 8),
                bytes.copy(RAM, end - 4, 8),
                bytes.copy(end - 4, RAM + 0x20, 8),
                bytes.store_slice(FLASH, &[9]),
                bytes.store_slice(end - 1, &[9, 9]),
                bytes.load_slice(end - 1, &mut [0; 2]),
                bytes.load_slice(0x9000, &mut [0; 2]),
            ];
        },
    }];
}

/// A copy and slices of plain bytes; a fault where a direction has a callback or no bytes, and then nothing is written.
#[test]
fn a_catch_up_s_ranges_of_bytes_are_the_plain_ones() {
    let mut bus = Bus::<Asking>::new(Asked(vec![], [0; 8]));
    toy::fill(&mut bus, RAM, |k| 0x0302_0100 + 0x0404_0404 * k);
    toy::fill(&mut bus, FLASH, |k| 0xF000 + k);
    bus.write(word(DMA), 0, || ps(100)).expect("the register");
    let mut expected = memory(&bus, RAM);
    bus.wake(ps(100));
    let (done, faults) = bus.state().0.split_at(6);
    assert_eq!(done, [Ok(()); 6]);
    assert_eq!(faults, [Err(BusFault::new()); 7]);
    assert_eq!(bus.state().1, [0x7F, 0x80, 1, 2, 3, 0x84, 0x85, 0x86]);
    (expected[8], expected[9]) = (0x0302_0100, 0x0706_0504);
    (expected[16], expected[17]) = (0xF000, 0xF001);
    (expected[24], expected[25]) = (0x0162_6160, 0x0504_0302);
    expected[32] = 0x0302_0180;
    assert_eq!(memory(&bus, RAM), expected);
    assert_eq!(memory(&bus, FLASH)[0], 0xF000);
}

/// The transfers, the ranges that they reach, and the lazy ones, in number.
#[derive(Clone, Debug, PartialEq)]
struct Loops(Transfers<2>, [Range<u64>; 4], u32);
/// The chip whose master makes four starts at each write.
struct Looping;
impl Chip for Looping {
    type State = Loops;
    const TARGETS: &'static [Target<Loops>] = &[
        plain::<_, 0x400>(RAM),
        plain::<_, 0x100>(LOW),
        plain::<_, 0x100>(HIGH),
        Target {
            base: DMA,
            shape: Shape::of::<Regs<4>>(),
            read: |_, _, _| Ok(0),
            write: |Loops(transfers, ranges, lazies), view, access, _| {
                let [from, to, second, away] = ranges;
                let first = at(&access).as_ps() + 100;
                let mut start = |view: &mut View<'_>, n: usize, to: &Range<u64>| {
                    let plan = TransferPlan {
                        inputs: core::slice::from_ref(from),
                        outputs: core::slice::from_ref(to),
                        units: 8,
                        pace: Some(every(first, 100)),
                        copies: true,
                    };
                    *lazies += u32::from(transfers.start(view, n, &plan));
                };
                start(view, 1, away);
                start(view, 0, to);
                start(view, 1, to);
                start(view, 0, second);
                Ok(())
            },
        },
    ];
    const MASTERS: &'static [Master<Loops>] = &[Master {
        target: DMA,
        wake: |_, _, _| None,
        answer: |_, _, _, _| None,
    }];
    const INTERCEPTORS: &'static [Interceptor<Loops>] = &[Interceptor {
        target: DMA,
        catch_up: |loops, bytes, through| {
            loops.0.catch_up(bytes, through, |_, _, _| Ok(()));
        },
    }];
}

/// Starts, catch-ups, conflicts, and ends allocate nothing once warm.
#[test]
fn transfers_allocate_nothing() {
    let ranges = [
        words(RAM, 8),
        words(LOW, 8),
        words(HIGH, 8),
        words(RAM + 0x100, 8),
    ];
    let mut bus = Bus::<Looping>::new(Loops(Transfers::default(), ranges, 0));
    let mut round = |k: u64| {
        bus.write(word(DMA), 0, || ps(1_000 * k))
            .expect("the register");
        bus.read(word(HIGH + 8), || ps(1_000 * k + 350))
            .expect("the RAM");
        bus.wake(ps(1_000 * k + 900));
    };
    round(1);
    assert_eq!(allocations(|| (2..200).for_each(&mut round)), 0);
    // Of each round's four starts the third conflicts with the second.
    assert_eq!(bus.state().2, 3 * 199);
}
