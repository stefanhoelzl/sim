//! Every act of a core on a running copy's ranges, by name, in translated code: 16 units, one each 4 cycles, into the
//! start of the large RAM, into its middle, into a small RAM, or out of the flash. A program starts the copy and acts
//! once, after as many NOPs as put the act around a unit's own instant, whole and in slices.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim_model_cortex_m::CortexM;

use super::{
    Board, CONSTANTS, Copier, Copy, FIRST, LARGE, OTHER, SMALL, START, Toy, differ, machine, wait,
};
use crate::agenda::{mov32, str};

/// Where the copy writes, and from where it reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    /// The start of the large RAM, its input above it.
    Large,
    /// The middle of the large RAM, its input above it.
    Middle,
    /// A small RAM, its input in the other.
    Small,
    /// The start of the large RAM, its input in the flash.
    Flash,
}

impl Place {
    pub(super) const fn copy(self) -> Copy {
        let (from, to) = match self {
            Self::Large => (LARGE + 0x800, LARGE),
            Self::Middle => (LARGE + 0x4800, LARGE + 0x4000),
            Self::Small => (OTHER, SMALL),
            Self::Flash => (CONSTANTS, LARGE),
        };
        Copy {
            from,
            to,
            units: 16,
            every: 4,
        }
    }
}

/// The bytes of the copy's output, and of its input.
const LEN: i32 = 64;

/// The base registers of a program: r5 the output, r7 the input. r4 holds the copier's registers, r9 its `START`, r3
/// the start's delay; r6 and r8 are stored, r0 to r2 loaded.
const OUTPUT: u16 = 5;
const INPUT: u16 = 7;
const NOP: u16 = 0xBF00;
/// `ADDS r0, r0, r1` (T1, §C2.4.6), and `SVC #0` (T1, §C2.4.250).
const ADDS: u16 = 0x1840;
const SVC: u16 = 0xDF00;

/// `LDRB`, `LDRH`, and `LDR` of r0, `STRB`, `STRH`, and `STR` of r6, at `offset` from `base`: of 12 bits up (T2 and T3,
/// §C2.4.81, .90, .78, .226, .228, .224), of 8 bits down (T3 and T4).
fn load(width: u16, base: u16, offset: i32) -> Vec<u16> {
    access(0xF810 | wide(width), base, 0, offset)
}

fn store(width: u16, base: u16, offset: i32) -> Vec<u16> {
    access(0xF800 | wide(width), base, 6, offset)
}

/// The bits of an access of `width` bytes, 1, 2, or 4, in the first halfword.
const fn wide(width: u16) -> u16 {
    (width >> 1) << 5
}

fn access(op: u16, base: u16, rt: u16, offset: i32) -> Vec<u16> {
    let up = u16::try_from(offset);
    let down = u16::try_from(-offset).unwrap_or(0);
    up.map_or(vec![op | base, rt << 12 | 0xC00 | down], |up| {
        vec![op | 0x80 | base, rt << 12 | up]
    })
}

/// What a program does once: its name, what comes before the start, and the act; whether the act starts the copy itself;
/// the stack pointer.
struct Act {
    name: String,
    before: Vec<u16>,
    body: Vec<u16>,
    starts: bool,
    sleeps: bool,
    sp: u32,
}

impl Act {
    fn new(name: impl Into<String>, body: Vec<u16>) -> Self {
        Self {
            name: name.into(),
            before: vec![],
            body,
            starts: false,
            sleeps: false,
            sp: LARGE + 0x8000,
        }
    }
}

/// The groups of acts, a test each.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Group {
    /// Loads or stores of a width at the first, inner, and last bytes of the output or of the input, just beside them,
    /// and unaligned inside and across both edges: the width and the base register.
    Loads(u16, u16),
    Stores(u16, u16),
    /// `LDM`, `STM`, `LDRD`, and `STRD`; a store and a load, twice.
    Several,
    /// The copier's registers, alone and before a load of the output.
    Registers,
    /// An exception's frame in and across a range, that of the base register; its handler loads and stores the output.
    Frames(u16),
    /// A frame whose word starts the copy, the rest of it at the output.
    StartingFrame,
    /// The start in the register's callback, which sets no slot before the end of the run.
    InCallback,
    /// The core sleeps while the copy starts, and `SysTick`'s handler loads and stores the output.
    Asleep,
    /// An `STM` whose first word starts the copy and whose others are the output's.
    StartingStm,
    /// Code of the large RAM below the ranges, first translated while they stand, or once they are gone; then an access
    /// of a range, or a store over the code.
    Code,
}

fn offsets(width: u16, place: Place) -> Vec<i32> {
    let n = i32::from(width);
    let mut offsets = vec![-n, 0, 4, 20, LEN - n, LEN];
    if width == 4 {
        offsets.extend([2, 21, LEN - 2]);
        // Below a small RAM's first byte no window lies.
        offsets.extend((place != Place::Small).then_some(-2));
    }
    offsets
}

fn single(place: Place, (width, base): (u16, u16), of: fn(u16, u16, i32) -> Vec<u16>) -> Vec<Act> {
    let act = |at| Act::new(format!("{width} bytes at {at}"), of(width, base, at));
    offsets(width, place).into_iter().map(act).collect()
}

fn several() -> Vec<Act> {
    let of = |base: u16| {
        // LDM.W and STM.W (T2, §C2.4.72, .222), LDRD and STRD (T1, §C2.4.87, .227), at offset 8.
        let twice = [
            (store as fn(_, _, _) -> _, 8),
            (load, 8),
            (store, 40),
            (load, 40),
        ];
        [
            Act::new(format!("LDM of r{base}"), vec![0xE890 | base, 0x0007]),
            Act::new(format!("STM of r{base}"), vec![0xE880 | base, 0x0146]),
            Act::new(format!("LDRD of r{base}"), vec![0xE9D0 | base, 0x0102]),
            Act::new(format!("STRD of r{base}"), vec![0xE9C0 | base, 0x6802]),
            Act::new(
                format!("a store and a load of r{base}, twice"),
                twice.iter().flat_map(|(f, at)| f(4, base, *at)).collect(),
            ),
        ]
    };
    [of(OUTPUT), of(INPUT)].into_iter().flatten().collect()
}

fn registers() -> Vec<Act> {
    // LDR r0, [r4, #COUNT]; LDR r1, [r4, #COUNT]; STR r4, [r4, #STOP]; STR r3, [r4, #START].
    let (count, again, stop, start) = (0x6820, 0x6821, 0x60A4, 0x60E3);
    vec![
        Act::new("the count", vec![count]),
        Act::new(
            "the count twice, then the output",
            [vec![count, again], load(4, OUTPUT, 12)].concat(),
        ),
        Act::new("the stop", vec![stop]),
        Act::new(
            "the stop, then the output",
            [vec![stop], load(4, OUTPUT, 32)].concat(),
        ),
        Act::new("the start again", vec![start]),
    ]
}

/// Frames below the range, across its first byte, in it, across its last, and past it, by their first byte. Below the
/// first byte of a RAM lies no memory; the flash takes no frame.
fn frames(place: Place, of: u16) -> Vec<Act> {
    let Copy { from, to, .. } = place.copy();
    let base = if of == OUTPUT { to } else { from };
    let end = base + LEN.unsigned_abs();
    let frames = [
        base - 32,
        base - 24,
        base,
        base + 4,
        base + 32,
        end - 8,
        end,
    ];
    let memories = [(LARGE, 0x1_0000), (SMALL, 0x400), (OTHER, 0x400)];
    let held = |at: &u32| {
        let holds = |&(base, len): &(u32, u32)| base <= *at && at + 32 <= base + len;
        memories.iter().any(holds)
    };
    let frame = |at| Act {
        sp: at + 32,
        ..Act::new(format!("a frame at {at:#x}"), vec![SVC])
    };
    frames.into_iter().filter(held).map(frame).collect()
}

fn starting_frames(place: Place) -> Vec<Act> {
    let after = |nops: usize| {
        let loads = [
            load(4, OUTPUT, 0),
            vec![ADDS],
            load(4, OUTPUT, 20),
            vec![ADDS, 0x6821],
        ];
        [vec![SVC], vec![NOP; nops], loads.concat()].concat()
    };
    // R3, the frame's fourth word, lies at the first copier's START, and R12 at the large RAM's first byte.
    (0..12)
        .filter(|_| matches!(place, Place::Large | Place::Flash))
        .map(|k| Act {
            sp: LARGE + 16,
            starts: true,
            ..Act::new(
                format!("a frame that starts it, {} NOPs, loads", 2 * k),
                after(2 * k),
            )
        })
        .collect()
}

fn in_callback(place: Place) -> Vec<Act> {
    let then = [
        ("loads the output", load(4, OUTPUT, 0)),
        ("loads its last word", load(4, OUTPUT, LEN - 4)),
        ("stores the input", store(4, INPUT, 4)),
        ("takes a frame", vec![SVC]),
    ];
    let acts = [0, 3, 9, 22, 41].into_iter().flat_map(|nops| {
        // STR r3, [r4, #NOW].
        then.clone().map(|(name, act)| Act {
            starts: true,
            sp: place.copy().to + 40,
            ..Act::new(
                format!("starts it in the callback, {nops} NOPs, {name}"),
                [vec![0x6063], vec![NOP; nops], act, vec![ADDS]].concat(),
            )
        })
    });
    acts.collect()
}

fn asleep() -> Vec<Act> {
    // SysTick's reload value, 90, and its control: enabled, its exception pended, the core's clock (§D1.2.241 to .243).
    let tick = [
        &mov32(1, 0xE000_E010)[..],
        &mov32(2, 90),
        &[str(2, 1, 4), str(2, 1, 8), 0x2207, str(2, 1, 0)],
    ];
    vec![Act {
        before: tick.concat(),
        sleeps: true,
        // WFI (T1, §C2.4.316), three times.
        ..Act::new("sleeps", vec![0xBF30; 3])
    }]
}

fn starting_stm(place: Place) -> Vec<Act> {
    // STM.W r9, {r3, r4, r5, r6}: the start, then three words at the same instant; the output lies behind it.
    let body = [vec![0xE889, 0x0078], load(4, OUTPUT, 0), load(4, OUTPUT, 4)].concat();
    let act = Act {
        starts: true,
        ..Act::new("an STM that starts it and runs on over its output", body)
    };
    let behind = matches!(place, Place::Large | Place::Flash);
    behind.then_some(act).into_iter().collect()
}

/// `ADDS r0, #1; BX lr` (T2, §C2.4.5; T1, §C2.4.27) at 0x2000 of the large RAM, which the program writes before the
/// start: called, then an act; the last writes `ADDS r0, #2` over the first and calls it again.
fn code(place: Place) -> Vec<Act> {
    let at = LARGE + 0x2000;
    // MOVW and MOVT of r1 and r2; STR r2, [r1]; and BLX r1 (T1, §C2.4.26).
    let write = |word| [&mov32(1, at)[..], &mov32(2, word), &[str(2, 1, 0)]].concat();
    let call = [&mov32(1, at | 1)[..], &[0x4788]].concat();
    let then = [
        ("a load of the output", load(4, OUTPUT, 0)),
        ("a store of the input", store(4, INPUT, LEN - 4)),
        (
            "a store over it, and it again",
            [write(0x4770_3002), call.clone()].concat(),
        ),
    ];
    let acts = then
        .into_iter()
        .filter(|_| place == Place::Middle)
        .map(|(name, act)| Act {
            before: write(0x4770_3001),
            ..Act::new(
                format!("a call of the RAM's code, then {name}"),
                [&call[..], &act].concat(),
            )
        });
    acts.collect()
}

impl Group {
    fn acts(self, place: Place) -> Vec<Act> {
        match self {
            Self::Loads(width, base) => single(place, (width, base), load),
            Self::Stores(width, base) => single(place, (width, base), store),
            Self::Several => several(),
            Self::Registers => registers(),
            Self::Frames(base) => frames(place, base),
            Self::StartingFrame => starting_frames(place),
            Self::InCallback => in_callback(place),
            Self::Asleep => asleep(),
            Self::StartingStm => starting_stm(place),
            Self::Code => code(place),
        }
    }
}

/// The machine of `act`, `nops` after the start, its copies lazy or eager.
fn made(place: Place, act: &Act, nops: usize, lazy: bool) -> CortexM<Board> {
    let copy = place.copy();
    let idle = Copy {
        from: OTHER + 0x200,
        to: OTHER + 0x300,
        ..copy
    };
    // Asleep, the NOPs are the start's delay: the core sleeps before it.
    let (delay, nops) = if act.sleeps {
        (40 + nops % 24, nops / 24)
    } else {
        (0, nops)
    };
    let delay = u32::try_from(delay).expect("a short delay");
    let program = [
        &mov32(4, FIRST)[..],
        &mov32(5, copy.to),
        &mov32(7, copy.from),
        &mov32(6, 0x5A5A_A5A5),
        &mov32(8, 0x1234_5678),
        &mov32(9, FIRST + START),
        &act.before,
        &mov32(3, delay),
        if act.starts { &[] } else { &[0x60E3] },
        &vec![NOP; nops],
        &act.body,
        &wait(30),
    ];
    // LDR r1, [sp, #4]; LDR r2, [r5, #8]; EORS r1, r2; STR r6, [r5, #16]; BX lr.
    let handler = [0x9901, 0x68AA, 0x4051, 0x612E, 0x4770];
    let toy = Toy::new([Copier::new(copy, lazy), Copier::new(idle, lazy)]);
    machine(toy, act.sp, &program.concat(), &handler)
}

/// When a program acts, and in what slices it runs: whole, at each phase of a unit's 4 cycles early in the copy; whole,
/// in its middle and around its end; or cut at every cycle and at every seventh.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Runs {
    Early,
    Late,
    Slices,
}

impl Runs {
    /// The NOPs before the act, and the slice. An act that starts the copy itself needs no NOPs, which move the whole
    /// program: it runs whole, at every seventh cycle, and at every one.
    const fn of(self, act: &Act) -> &'static [(usize, u64)] {
        match (self, act.starts) {
            (Self::Early, true) => &[(0, END)],
            (Self::Late, true) => &[(0, 7)],
            (Self::Slices, true) => &[(0, 1)],
            (Self::Early, false) => &[(0, END), (1, END), (2, END), (3, END), (4, END)],
            (Self::Late, false) => &[(23, END), (59, END), (60, END), (61, END), (62, END)],
            (Self::Slices, false) => &[(2, 1), (23, 1), (9, 7)],
        }
    }
}

/// The cycles that a program runs: past its halt, but where the copy writes over a frame, whose return runs on.
const END: u64 = 400;

/// The acts of `group` on the copy of `place`, lazy against eager, at `runs`.
fn check(group: Group, (place, runs): (Place, Runs)) {
    let acts = group.acts(place);
    let mut called = 0;
    for act in &acts {
        for &(nops, slice) in runs.of(act) {
            let [mut lazy, mut eager] = [true, false].map(|lazy| made(place, act, nops, lazy));
            let at = differ((&mut lazy, &mut eager), slice, END);
            let act = &act.name;
            assert_eq!(
                at, None,
                "{act}, {nops} NOPs, slices of {slice}: the first cycle that differs"
            );
            called += lazy.bus().state().called();
        }
    }
    let runs = acts.iter().any(|act| !runs.of(act).is_empty());
    assert!(!runs || called > 0, "the interceptor called");
}

mod lazy_as_eager {
    use super::check;

    sim_test_support::test_each!(check; [
        loads_of_bytes_in_the_output = crate::interceptors::acts::Group::Loads(1, crate::interceptors::acts::OUTPUT),
        loads_of_halfwords_in_the_output = crate::interceptors::acts::Group::Loads(2, crate::interceptors::acts::OUTPUT),
        loads_of_words_in_the_output = crate::interceptors::acts::Group::Loads(4, crate::interceptors::acts::OUTPUT),
        loads_of_bytes_in_the_input = crate::interceptors::acts::Group::Loads(1, crate::interceptors::acts::INPUT),
        loads_of_halfwords_in_the_input = crate::interceptors::acts::Group::Loads(2, crate::interceptors::acts::INPUT),
        loads_of_words_in_the_input = crate::interceptors::acts::Group::Loads(4, crate::interceptors::acts::INPUT),
        stores_of_bytes_in_the_output = crate::interceptors::acts::Group::Stores(1, crate::interceptors::acts::OUTPUT),
        stores_of_halfwords_in_the_output = crate::interceptors::acts::Group::Stores(2, crate::interceptors::acts::OUTPUT),
        stores_of_words_in_the_output = crate::interceptors::acts::Group::Stores(4, crate::interceptors::acts::OUTPUT),
        stores_of_bytes_in_the_input = crate::interceptors::acts::Group::Stores(1, crate::interceptors::acts::INPUT),
        stores_of_halfwords_in_the_input = crate::interceptors::acts::Group::Stores(2, crate::interceptors::acts::INPUT),
        stores_of_words_in_the_input = crate::interceptors::acts::Group::Stores(4, crate::interceptors::acts::INPUT),
        several = crate::interceptors::acts::Group::Several,
        registers = crate::interceptors::acts::Group::Registers,
        frames_on_the_output = crate::interceptors::acts::Group::Frames(crate::interceptors::acts::OUTPUT),
        frames_on_the_input = crate::interceptors::acts::Group::Frames(crate::interceptors::acts::INPUT),
        starting_frame = crate::interceptors::acts::Group::StartingFrame,
        in_callback = crate::interceptors::acts::Group::InCallback,
        asleep = crate::interceptors::acts::Group::Asleep,
        starting_stm = crate::interceptors::acts::Group::StartingStm,
        code = crate::interceptors::acts::Group::Code,
    ]; [
        large_early = (crate::interceptors::acts::Place::Large, crate::interceptors::acts::Runs::Early),
        large_late = (crate::interceptors::acts::Place::Large, crate::interceptors::acts::Runs::Late),
        large_in_slices = (crate::interceptors::acts::Place::Large, crate::interceptors::acts::Runs::Slices),
        middle_early = (crate::interceptors::acts::Place::Middle, crate::interceptors::acts::Runs::Early),
        middle_late = (crate::interceptors::acts::Place::Middle, crate::interceptors::acts::Runs::Late),
        middle_in_slices = (crate::interceptors::acts::Place::Middle, crate::interceptors::acts::Runs::Slices),
        small_early = (crate::interceptors::acts::Place::Small, crate::interceptors::acts::Runs::Early),
        small_late = (crate::interceptors::acts::Place::Small, crate::interceptors::acts::Runs::Late),
        small_in_slices = (crate::interceptors::acts::Place::Small, crate::interceptors::acts::Runs::Slices),
        flash_early = (crate::interceptors::acts::Place::Flash, crate::interceptors::acts::Runs::Early),
        flash_late = (crate::interceptors::acts::Place::Flash, crate::interceptors::acts::Runs::Late),
        flash_in_slices = (crate::interceptors::acts::Place::Flash, crate::interceptors::acts::Runs::Slices),
    ]);
}
