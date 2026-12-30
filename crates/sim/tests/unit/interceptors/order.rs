//! Two interceptors whose ranges overlap, in both orders of the chip's list: an access meets the earlier first, whoever
//! makes it.

use sim::Transfers;
use sim::memory::{
    AddressRange, Bus, Chip, Interceptor, Master, Shape, Step, Target, WakeUntil, Width,
};
use sim::time::SimDuration;

use super::toy::{Regs, at, input, output, plain, ps, word};

const RAM: u32 = 0x1000;
const ONE: u32 = 0x2000;
const TWO: u32 = 0x2100;
const OTHER: u32 = 0x2200;

/// The first interceptor's range, words 4 to 7 both ways, and the second's, a write of words 6 to 9.
fn ranges() -> [AddressRange; 2] {
    [output(RAM + 16, 4), input(RAM + 24, 4)]
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    step: Step,
    /// The interceptors called, by their number, and the instant up to which.
    calls: Vec<(usize, u64)>,
}

/// The registers of a master at `base`: a write wakes it that many picoseconds later.
const fn registers(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Regs<0x100>>(),
        read: |_, _, _| Ok(0),
        write: |_, view, access, delay| {
            view.wake_at(Some(at(&access) + SimDuration::from_ps(delay.into())));
            Ok(())
        },
    }
}

/// The master of interceptor `K`: its wake-up sets its range.
const fn master<const K: usize>(target: u32) -> Master<Toy> {
    Master {
        target,
        wake: |_, view, _| {
            view.intercept(ranges()[K]);
            None
        },
        answer: |_, _, _, _| None,
    }
}

/// Interceptor `K`: it logs its call, and adds a byte to a word that shows which came last.
const fn interceptor<const K: usize>(target: u32) -> Interceptor<Toy> {
    Interceptor {
        target,
        catch_up: |toy, bytes, through| {
            toy.calls.push((K, through.as_ps()));
            let digit = u32::try_from(K).expect("0 or 1") + 1;
            let word = bytes.load(RAM, Width::W32).expect("plain bytes");
            bytes
                .store(RAM, Width::W32, word << 4 | digit)
                .expect("plain bytes");
        },
    }
}

/// The chip: the list in the masters' order, or `REVERSED`.
struct Board<const REVERSED: bool>;

impl<const REVERSED: bool> Chip for Board<REVERSED> {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        plain::<_, 0x400>(RAM),
        registers(ONE),
        registers(TWO),
        registers(OTHER),
    ];
    const MASTERS: &'static [Master<Toy>] = &[
        master::<0>(ONE),
        Master {
            target: OTHER,
            wake: |toy, _, _| Some(toy.step),
            answer: |_, _, _, _| None,
        },
        master::<1>(TWO),
    ];
    const INTERCEPTORS: &'static [Interceptor<Toy>] = if REVERSED {
        &[interceptor::<1>(TWO), interceptor::<0>(ONE)]
    } else {
        &[interceptor::<0>(ONE), interceptor::<1>(TWO)]
    };
}

/// The calls of each act, on a chip whose list is `REVERSED` or not, with its two ranges set at 100 ps.
fn check<const REVERSED: bool>() {
    let both = |first: u64, second: u64| {
        let calls = [(0, first), (1, second)];
        if REVERSED {
            [calls[1], calls[0]]
        } else {
            calls
        }
    };
    let mut bus = Bus::<Board<REVERSED>>::new(Toy {
        step: Step::Read(word(RAM)),
        calls: vec![],
    });
    for base in [ONE, TWO] {
        bus.write(word(base), 0, || ps(100)).expect("a register");
        bus.wake_each(ps(100), WakeUntil::Due, |_| ());
    }
    bus.state_mut().calls.clear();
    let mut calls = |act: &mut dyn FnMut(&mut Bus<Board<REVERSED>>)| {
        act(&mut bus);
        core::mem::take(&mut bus.state_mut().calls)
    };
    // The core's accesses: a write of word 6 meets both; a read of it, and a write of word 4, the first alone; a write
    // of word 9, the second; words 3 and 10, none.
    for (k, write, expected) in [
        (6, true, &both(200, 200)[..]),
        (6, false, &[(0, 200)]),
        (4, true, &[(0, 200)]),
        (9, true, &[(1, 200)]),
        (3, true, &[]),
        (10, true, &[]),
    ] {
        let transfer = word(RAM + 4 * k);
        let seen = calls(&mut |bus| {
            if write {
                bus.write(transfer, 1, || ps(200)).expect("a write");
            } else {
                bus.read(transfer, || ps(200)).expect("a read");
            }
        });
        assert_eq!(seen, expected, "word {k}");
    }
    // A split write over word 6's end: each of its three transfers calls both.
    let split = calls(&mut |bus| {
        Transfers::split(RAM + 25, Width::W32)
            .write(0, |t, value| bus.write(t, value, || ps(210)))
            .expect("plain bytes");
    });
    assert_eq!(split, [both(210, 210); 3].concat());
    // The master between the two in the masters' list: the first has had its turn at the instant, the second hasn't.
    let by_master = calls(&mut |bus| {
        bus.state_mut().step = Step::Write(word(RAM + 24), 5);
        bus.write(word(OTHER), 100, || ps(220)).expect("a register");
        bus.wake_each(ps(320), WakeUntil::Due, |_| ());
    });
    assert_eq!(by_master, both(320, 319));
    // Host code goes on.
    assert_eq!(calls(&mut |bus| bus.wake(ps(400))), both(400, 400));
    let last = bus.fetch(RAM, Width::W32).expect("plain bytes") & 0xFF;
    assert_eq!(last, if REVERSED { 0x21 } else { 0x12 });
}

#[test]
fn the_earlier_of_the_list_is_called_first() {
    check::<false>();
}

#[test]
fn a_reversed_list_calls_in_its_order() {
    check::<true>();
}
