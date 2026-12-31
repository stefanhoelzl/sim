//! The helpers of a watched target that backs no bytes (specs/architecture/route.md, "The frameless helper",
//! `rare-from-scratch`): by guest code of every form of an access, each makes its transfer once and its delivery once,
//! at the access's instant, whether it finishes on its quick path or leaves the delivery to a cold function, taken and
//! refused; a delivery whose reaction stores into the code that runs changes the next instruction; and a count on another
//! clock than the core's answers by the second function of a load.
//!
//! The cycles: the test's costs (main.rs, `cost`) at 160 MHz; the encodings follow DDI0553 rB.z, each at its
//! instruction.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Counted, MemoryView, Model,
    ModelId, Producer, Shape, Target, View, Width,
};
use sim::signal::{Change, Digital, Edges, Input, Level, Outputs};
use sim::time::{Clock, Freq, Instant, SimDuration};
use sim_arch_armv8m::Armv8m;
use sim_engine::__private::stats;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};

use crate::{B_SELF, BKPT, CODE, End, HARD_FAULT, RAM, Timed, halted, handler, run, vectors};

const FLASH_SIZE: u32 = 0x400;
/// The sink of the source's line, 64 bytes that may hold a program, and the source in Device memory.
const SINK: u32 = 0x3000_0000;
const SOURCE: u32 = 0x4000_0000;
/// The picoseconds of a cycle at 160 MHz.
const PERIOD: u64 = 6_250;

/// What an access of the source does, by its register: nothing; sets its line into the sink; sets its model's slot 1 ps
/// after it, which ends the run; both; or sets its line into the core, which ends the run too. Each is refused, after it
/// did so, 0x20 past it.
const NOTHING: u32 = 0x00;
const LINE: u32 = 0x04;
const SLOT: u32 = 0x08;
const BOTH: u32 = 0x0C;
const INPUT: u32 = 0x10;
const REFUSED: u32 = 0x20;

/// What a load reads, wider than a byte and a halfword, and what a store stores.
const LOADED: u32 = 0x8765_4321;
const STORED: u32 = 0xA1B2_C3D4;

/// The state: each transfer the source saw, its offset, its width, its instant in ps, and a store's value; the instants
/// of the sink's reactions; the model's wake-ups; and the lines.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    seen: Vec<(u32, Width, u64, Option<u32>)>,
    sunk: Vec<u64>,
    woken: u32,
    lines: Outputs<Digital, 2>,
    sink: Input<Digital>,
    core: Input<Digital>,
}

/// The source's window: callbacks both ways, no bytes.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x40,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// An access of the source, `value` a store's.
fn touched(
    toy: &mut Toy,
    view: &mut View<'_>,
    access: Access,
    value: Option<u32>,
) -> Result<(), BusFault> {
    let (offset, ps) = (access.offset(), access.instant().as_ps());
    toy.seen.push((offset, access.width(), ps, value));
    let does = offset & !REFUSED;
    if does == LINE || does == BOTH {
        toy.lines.set(TO_SINK, Digital::HIGH);
    }
    if does == SLOT || does == BOTH {
        view.wake_at(Some(access.instant() + SimDuration::from_ps(1)));
    }
    if does == INPUT {
        toy.lines.set(TO_CORE, Digital::HIGH);
    }
    if offset & REFUSED != 0 {
        return Err(BusFault::new());
    }
    Ok(())
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        Target {
            base: CODE,
            shape: Shape::of::<Flash<FLASH_SIZE>>(),
            read: |_, view, access| sim::memory::read(&mut Flash::<FLASH_SIZE>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Flash::<FLASH_SIZE>, view, access, value)
            },
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<0x100>>(),
            read: |_, view, access| sim::memory::read(&mut Ram::<0x100>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Ram::<0x100>, view, access, value)
            },
        },
        Target {
            base: SINK,
            shape: Shape::of::<Ram<0x40>>(),
            read: |_, view, access| sim::memory::read(&mut Ram::<0x40>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Ram::<0x40>, view, access, value)
            },
        },
        Target {
            base: SOURCE,
            shape: Shape::of::<Regs>(),
            read: |toy, view, access| touched(toy, view, access, None).map(|()| LOADED),
            write: |toy, view, access, value| touched(toy, view, access, Some(value)),
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Source, TO_SINK, ToSink>(),
        Connection::of::<Source, TO_CORE, ToCore>(),
    ];
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[SOURCE], |toy, _, _| toy.woken += 1)];
}

/// The lines of the outputs.
const TO_SINK: usize = 0;
const TO_CORE: usize = 1;

/// The source's outputs: its line into the sink, and the one into the core.
struct Source;

impl Producer<Board> for Source {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.lines;
}

/// The source's line into the sink, whose reaction stores `MOVS r3, #7` (T1, §C2.4.119) at the sink's word 1.
struct ToSink;

impl Consumer<Board> for ToSink {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SINK));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.sink;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) = |toy, view, change| {
        toy.sunk.push(change.at.as_ps());
        view.store(4, Width::W16, 0x2307).expect("its bytes");
    };
}

struct ToCore;

impl Consumer<Board> for ToCore {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.core;
}

/// A form of an access, by an instruction that makes one with r1, the register it loads or stores, and r2, its base.
#[derive(Clone, Copy, Debug)]
struct Form {
    code: &'static [u16],
    width: Width,
    stores: bool,
}

const fn form(code: &'static [u16], width: Width, stores: bool) -> Form {
    Form {
        code,
        width,
        stores,
    }
}

/// `LDRB`, `LDRH`, `LDR`, `LDAH`, and `LDA` of r1 from r2 (§C2.4.81, §C2.4.90, §C2.4.78, §C2.4.73, §C2.4.68), and
/// `STRB`, `STRH`, `STR`, `STLH`, and `STL` (§C2.4.226, §C2.4.233, §C2.4.224, §C2.4.221, §C2.4.216).
const LDRB: Form = form(&[0x7811], Width::W8, false);
const LDRH: Form = form(&[0x8811], Width::W16, false);
const LDR: Form = form(&[0x6811], Width::W32, false);
const LDAH: Form = form(&[0xE8D2, 0x1F9F], Width::W16, false);
const LDA: Form = form(&[0xE8D2, 0x1FAF], Width::W32, false);
const STRB: Form = form(&[0x7011], Width::W8, true);
const STRH: Form = form(&[0x8011], Width::W16, true);
const STR: Form = form(&[0x6011], Width::W32, true);
const STLH: Form = form(&[0xE8C2, 0x1F9F], Width::W16, true);
const STL: Form = form(&[0xE8C2, 0x1FAF], Width::W32, true);

/// The core of the board with `program` at `pc`, r1 [`STORED`], r2 the source's register `offset`, and r6 `back`.
fn machine(pc: u32, program: &[u16], offset: u32, back: u32) -> Timed<Board> {
    let mut bus = Bus::<Board>::new(Toy {
        seen: Vec::new(),
        sunk: Vec::new(),
        woken: 0,
        lines: Outputs::new([Digital::LOW; 2]),
        sink: Input::new(Digital::LOW),
        core: Input::new(Digital::LOW),
    });
    let bytes: Vec<u8> = program.iter().flat_map(|half| half.to_le_bytes()).collect();
    bus.view_mut(pc).expect("the code's target has bytes")[..bytes.len()].copy_from_slice(&bytes);
    let regs = [
        (access!(r[1]), STORED),
        (access!(r[2]), SOURCE + offset),
        (access!(r[6]), back | 1),
    ];
    let mut core = crate::timed_on(bus, &regs);
    core.jump(pc);
    core
}

/// The end of `core`, run on until it halts or to cycle 2 000, and whether its first run ended before that. Between two
/// runs its bus wakes what is due, and each run after the first goes to the head at the latest.
fn stopped(translator: &mut Translator<Armv8m, Board>, core: &mut Timed<Board>) -> (End, bool) {
    let mut end = run(translator, core, 2_000);
    let early = end == sim::CoreState::Running;
    while end == sim::CoreState::Running && core.now().get() < 2_000 {
        let now = core.instant();
        let head = core.bus.wake(now, Instant::MAX);
        let edge = core.clock.first_at_or_after(head).get();
        end = run(translator, core, edge.min(2_000));
    }
    (end, early)
}

/// `MOVS r0, #1` (T1, §C2.4.119), Alu 1; the access of `form` at the register `does`, taken and refused, at cycle 1's
/// edge; `BKPT`. One transfer, and one reaction of the sink where the access set its line, both at that instant; the
/// value loaded; and the run ended after the access where it set the slot or the core's line, so that the core halts in
/// a later run. A refused access did all of that and enters `HardFault`, whose handler halts.
fn made_once(does: u32, form: Form) {
    for refused in [0, REFUSED] {
        let program = [&[0x2001][..], form.code, &[BKPT]].concat();
        let mut core = machine(CODE, &program, does + refused, 0);
        let mut translator = Translator::new().expect("the translator builds");
        let (end, early) = stopped(&mut translator, &mut core);
        let label = format!("{form:?} at {:#x}", does + refused);

        let bits = |value: u32| value & (u32::MAX >> (32 - 8 * form.width.bytes()));
        let stored = form.stores.then(|| bits(STORED));
        let (line, slot) = ([LINE, BOTH].contains(&does), [SLOT, BOTH].contains(&does));
        let toy = core.bus().state();
        let expected = (
            vec![(does + refused, form.width, PERIOD, stored)],
            vec![PERIOD; usize::from(line)],
            u32::from(slot),
            Level::from(does == INPUT).into(),
        );
        let seen = (
            toy.seen.clone(),
            toy.sunk.clone(),
            toy.woken,
            toy.core.value(),
        );
        assert_eq!(seen, expected, "{label}");

        let last = CODE + 2 + 2 * u32::try_from(form.code.len()).expect("a short form");
        let (halt, r1) = match (refused, form.stores) {
            (0, false) => (last, bits(LOADED)),
            (0, true) => (last, STORED),
            _ => (handler(vectors(FLASH_SIZE), HARD_FAULT), STORED),
        };
        let ends = slot || does == INPUT;
        assert_eq!(
            (end, early, core.state().r[1]),
            (halted(halt), ends, r1),
            "{label}"
        );
    }
}

mod each_form_makes_one_transfer_and_one_delivery {
    use super::{Form, made_once};

    const BYTE: [Form; 2] = [super::LDRB, super::STRB];
    const HALFWORD: [Form; 2] = [super::LDRH, super::STRH];
    const WORD: [Form; 2] = [super::LDR, super::STR];
    const ACQUIRED: [Form; 2] = [super::LDAH, super::LDA];
    const RELEASED: [Form; 2] = [super::STLH, super::STL];

    /// The two forms of a row.
    fn of_two(does: u32, forms: [Form; 2]) {
        for form in forms {
            made_once(does, form);
        }
    }

    sim_test_support::test_each!(of_two; [
        that_does_nothing = crate::undelivered::NOTHING,
        that_sets_the_line = crate::undelivered::LINE,
        that_sets_the_slot = crate::undelivered::SLOT,
        that_sets_both = crate::undelivered::BOTH,
        that_sets_the_core_s_line = crate::undelivered::INPUT,
    ]; [
        of_a_byte = super::BYTE,
        of_a_halfword = super::HALFWORD,
        of_a_word = super::WORD,
        of_an_acquiring_load = super::ACQUIRED,
        of_a_releasing_store = super::RELEASED,
    ]);
}

/// The access of `form`, a word's, at `offset` from a program in the sink's bytes: `NOP` (T1, §C2.4.133), the access,
/// `MOVS r3, #1`, and `BKPT`. The delivery's reaction stores `MOVS r3, #7` over the third, in the block that
/// runs: it runs, whether the access ends the run or not, one flush for it after the one of the write limit that the
/// code's translation lowers. Where the access is refused, the
/// `HardFault` handler, `BX r6` (T1, §C2.4.27), goes back to it.
fn changes_the_code((form, offset): (Form, u32)) {
    const { assert!(Bus::<Board>::READS_CHANGE) };
    let program = [&[0xBF00][..], form.code, &[0x2301, BKPT]].concat();
    let mut core = machine(SINK, &program, offset, SINK + 4);
    let vectors = vectors(FLASH_SIZE);
    let at = (handler(vectors, HARD_FAULT) - CODE) as usize;
    let flash = core.bus_mut().view_mut(CODE).expect("the flash has bytes");
    flash[at..at + 2].copy_from_slice(&0x4730_u16.to_le_bytes());
    let mut translator = Translator::new().expect("the translator builds");
    // A run with no time takes the bus's key.
    run(&mut translator, &mut core, 0);
    let flushes = stats(&translator).flushes;
    let (end, _) = stopped(&mut translator, &mut core);
    let label = format!("{form:?} at {offset:#x}");
    assert_eq!((end, core.state().r[3]), (halted(SINK + 6), 7), "{label}");
    assert_eq!(core.bus().state().seen.len(), 1, "{label}");
    assert_eq!(stats(&translator).flushes, flushes + 2, "{label}");
}

sim_test_support::test_each!(changes_the_code; [
    a_load_whose_delivery_changes_the_code = (LDR, LINE),
    a_load_whose_delivery_changes_the_code_and_ends_the_run = (LDR, BOTH),
    a_refused_load_whose_delivery_changes_the_code = (LDR, LINE + REFUSED),
    a_store_whose_delivery_changes_the_code = (STR, LINE),
    a_store_whose_delivery_changes_the_code_and_ends_the_run = (STR, BOTH),
    a_refused_store_whose_delivery_changes_the_code = (STR, LINE + REFUSED),
]);

// ---- a listed count ----

/// A chip of the flash, a RAM, and a counter with a model, whose read answers its count.
struct Counts;

impl Chip for Counts {
    type State = Edges;
    const TARGETS: &'static [Target<Edges>] = &[
        Target {
            base: CODE,
            shape: Shape::of::<Flash<FLASH_SIZE>>(),
            read: |_, view, access| sim::memory::read(&mut Flash::<FLASH_SIZE>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Flash::<FLASH_SIZE>, view, access, value)
            },
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<0x100>>(),
            read: |_, view, access| sim::memory::read(&mut Ram::<0x100>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Ram::<0x100>, view, access, value)
            },
        },
        Target {
            base: SOURCE,
            shape: Shape::of::<Regs>(),
            read: |edges, _, access| {
                Ok(u32::try_from(edges.count(access.instant())).expect("a short count"))
            },
            write: |_, _, _, _| Ok(()),
        },
    ];
    const MODELS: &'static [Model<Edges>] = &[Model::at(&[SOURCE], |_, _, _| {})];
    const COUNTS: &'static [Counted<Edges>] = &[Counted {
        target: SOURCE,
        edges: |edges| edges,
    }];
}

/// `MOVS r0, #1`, Alu 1, and four `LDR` of the counter into r1, r3, r4, and r5 (T1, §C2.4.78), Load 3: at the core's
/// edges 1, 4, 7, and 10, which are 6 250, 25 000, 43 750, and 62 500 ps. A count of 160 MHz from instant 0 is those
/// edges. One of 48 MHz, 20 833 1/3 ps an edge, is 0, 1, 2, and 3. One of 160 MHz whose edge 0 lies at 30 000 ps, after
/// the core's clock began, is 0, 0, its edges at 30 000 to 42 500, and those to 61 250, 3 and 6.
#[test]
fn a_count_of_any_ratio_answers_at_the_access_s_instant() {
    const { assert!(Bus::<Counts>::reads_by_call::<2>()) };
    for (hz, zero, counts) in [
        (160_000_000, 0, [1, 4, 7, 10]),
        (48_000_000, 0, [0, 1, 2, 3]),
        (160_000_000, 30_000, [0, 0, 3, 6]),
    ] {
        let freq = Freq::from_hz(hz).expect("a frequency");
        let clock = Clock::new(freq, Instant::from_ps(zero));
        let mut bus = Bus::<Counts>::new(Edges::new(Digital::clock(clock), Instant::from_ps(0)));
        let program = [0x2001, 0x6811, 0x6813, 0x6814, 0x6815, B_SELF];
        let bytes = program.map(u16::to_le_bytes).concat();
        bus.view_mut(CODE).expect("the flash has bytes")[..bytes.len()].copy_from_slice(&bytes);
        let mut core = crate::timed_on(bus, &[(access!(r[2]), SOURCE)]);
        let mut translator = Translator::<Armv8m, Counts>::new().expect("the translator builds");
        run(&mut translator, &mut core, 200);
        let r = core.state().r;
        assert_eq!([r[1], r[3], r[4], r[5]], counts, "{hz} from {zero}");
    }
}
