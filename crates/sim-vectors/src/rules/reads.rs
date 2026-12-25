//! The reads each word declares against the translator's runs ([`sim_arch_armv8m::facts`]), one test per encoding:
//! the registers of its value fields of the field types (`Src`, `SrcDst`, `SrcDstPc`) and the state of its facts (the
//! flags, Q, GE, BASEPRI, the masks, SPSEL, and whether its privilege matters). A register or a kind of state is read where a
//! change of its value alone changes the run's end, its state, or its memory, unless both runs leave it as each started
//! (untouched) or both write the same. Reads only, on words that name neither SP nor the pc: the words are drawn from the
//! decoder's fields, a register R0 to R12 or LR, and the other fields from their types' test values. An address's
//! register (a base, an index, a target) holds the address its role gives, as the plan's do: it isn't varied.
//!
//! The words of an encoding run on a translator of their own at a block cap of 1, from a state of its seed: the main
//! stack selected and the process stack apart from it, privileged, the monitor set, outside an IT block. A state is
//! compared as Armv8-M holds it: the stack pointers as MSP and PSP, whichever SPSEL selects.

use core::num::NonZeroUsize;

use sim::Transfers;
use sim::desc::__private::{Encoding, EncodingField};
use sim::desc::Isa as _;
use sim::memory::{Bus, Chip, Shape, Target, Width};
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Cycles1, Freq, Instant};
use sim::{Budget, Progress};
use sim_arch_armv8m::__private::{Verdict, verdict};
use sim_arch_armv8m::facts::State;
use sim_arch_armv8m::fields::FieldKind;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits, Stop};
use sim_engine::Translator;
use sim_engine::{Core, TrackedBus};
use sim_model_bench::memory::{Flash, Ram};

use crate::cases::found;
use crate::format::Insn;
use crate::format::layout;
use crate::plan::typed::{FieldAt, values};
use crate::rng::{Rng, hash};

// The FPU's encodings.
mod fp;

/// The words of an encoding at least: more where they don't yet show each value of a field of values of its own.
const WORDS: usize = 12;

/// The draws of a word before an encoding has no more.
const DRAWS: usize = 4000;

/// The values a register takes in turn.
const VALUES: [u32; 3] = [0, 0xFFFF_FFFF, 0x1234_5679];

/// The values of GE in turn.
const GES: [u32; 3] = [0, 0xF, 0x5];

/// The values of BASEPRI in turn: none, a priority, the lowest of four bits.
const BASEPRIS: [u32; 3] = [0, 0x10, 0xF0];

/// A kind of state a word may read: one of the facts' [`State`], or its privilege.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    N,
    Z,
    C,
    V,
    Q,
    Ge,
    Basepri,
    Primask,
    Faultmask,
    Spsel,
    Privilege,
}

impl Kind {
    /// Every kind.
    const ALL: [Self; 11] = [
        Self::N,
        Self::Z,
        Self::C,
        Self::V,
        Self::Q,
        Self::Ge,
        Self::Basepri,
        Self::Primask,
        Self::Faultmask,
        Self::Spsel,
        Self::Privilege,
    ];

    /// Whether `facts` say the word reads it.
    fn declared(self, reads: State, privileged: bool) -> bool {
        match self {
            Self::N => reads.contains(State::N),
            Self::Z => reads.contains(State::Z),
            Self::C => reads.contains(State::C),
            Self::V => reads.contains(State::V),
            Self::Q => reads.contains(State::Q),
            Self::Ge => reads.contains(State::GE),
            Self::Basepri => reads.contains(State::BASEPRI),
            Self::Primask | Self::Faultmask => reads.contains(State::MASKS),
            Self::Spsel => reads.contains(State::SPSEL),
            Self::Privilege => privileged,
        }
    }

    /// The values it takes in turn, as numbers [`Kind::set`] takes.
    fn values(self) -> &'static [u32] {
        match self {
            Self::Ge => &GES,
            Self::Basepri => &BASEPRIS,
            _ => &[0, 1],
        }
    }

    /// The state `s` with the kind's value `v`, the active stack pointer moved with SPSEL.
    fn set(self, s: &mut Armv8mState, v: u32) {
        match self {
            Self::N => s.n = v,
            Self::Z => s.z = v,
            Self::C => s.c = v,
            Self::V => s.v = v,
            Self::Q => s.q = v,
            Self::Ge => s.ge = v,
            Self::Basepri => s.basepri = v,
            Self::Primask => s.primask = v,
            Self::Faultmask => s.faultmask = v,
            Self::Spsel => {
                if (s.control >> 1 & 1) != v {
                    core::mem::swap(&mut s.sp, &mut s.other_sp);
                }
                s.control = s.control & !2 | v << 1;
            }
            Self::Privilege => s.control = s.control & !1 | v,
        }
    }

    /// The kind's value in the architecture's state `s`, taken out of it.
    fn take(self, s: &mut Armv8mState) -> u32 {
        match self {
            Self::N => core::mem::take(&mut s.n),
            Self::Z => core::mem::take(&mut s.z),
            Self::C => core::mem::take(&mut s.c),
            Self::V => core::mem::take(&mut s.v),
            Self::Q => core::mem::take(&mut s.q),
            Self::Ge => core::mem::take(&mut s.ge),
            Self::Basepri => core::mem::take(&mut s.basepri),
            Self::Primask => core::mem::take(&mut s.primask),
            Self::Faultmask => core::mem::take(&mut s.faultmask),
            Self::Spsel => {
                let spsel = s.control >> 1 & 1;
                s.control &= !2;
                spsel
            }
            Self::Privilege => {
                let npriv = s.control & 1;
                s.control &= !1;
                npriv
            }
        }
    }
}

/// What a run varies: a register, or a kind of state.
#[derive(Clone, Copy, Debug)]
enum Varied {
    Register(usize),
    State(Kind),
}

impl Varied {
    /// The value it takes the `k`th time.
    fn value(self, k: usize) -> u32 {
        match self {
            Self::Register(_) => VALUES[k],
            Self::State(kind) => kind.values()[k],
        }
    }

    /// The number of values it takes.
    fn count(self) -> usize {
        match self {
            Self::Register(_) => VALUES.len(),
            Self::State(kind) => kind.values().len(),
        }
    }

    /// The state `s` with its value `v`.
    fn set(self, s: &mut Armv8mState, v: u32) {
        match self {
            Self::Register(14) => s.lr = v,
            Self::Register(n) => s.r[n] = v,
            Self::State(kind) => kind.set(s, v),
        }
    }

    /// Its value in the architecture's state `s`, taken out of it.
    fn take(self, s: &mut Armv8mState) -> u32 {
        match self {
            Self::Register(14) => core::mem::take(&mut s.lr),
            Self::Register(n) => core::mem::take(&mut s.r[n]),
            Self::State(kind) => kind.take(s),
        }
    }
}

/// The state as Armv8-M holds it: `sp` MSP and `other_sp` PSP, whichever SPSEL selects.
fn architectural(mut s: Armv8mState) -> Armv8mState {
    if s.ipsr == 0 && s.control & 2 != 0 {
        core::mem::swap(&mut s.sp, &mut s.other_sp);
    }
    s
}

/// A run's end, its state and memory without the varied value, then the value it left and the one it started from. The
/// memory is the bytes of the windows a run can write, [`WRITABLE`]: the code window is a flash, which keeps its bytes
/// under a write (`a_write_to_the_code_window_changes_nothing`).
type Ran = ((Progress<Stop>, Armv8mState, [Vec<u8>; 2]), (u32, u32));

/// The windows a run can write: the data and the stack window, RAMs.
const WRITABLE: [u32; 2] = [layout::DATA, layout::STACK];

/// Whether two runs from other values of one varied thing differ: in the rest, or in its value, unless both left it as
/// it started (untouched) or both wrote the same.
fn differ((rest, (last, first)): &Ran, (other, (other_last, other_first)): &Ran) -> bool {
    let kept = last == first && other_last == other_first;
    rest != other || !kept && last != other_last
}

/// The oracles' memories: the code, data, and stack windows.
#[derive(Clone, Debug, PartialEq)]
struct Windows {
    code: Flash<{ layout::CODE_SIZE }>,
    data: Ram<{ layout::DATA_SIZE }>,
    stack: Ram<{ layout::STACK_SIZE }>,
}

/// The chip of the oracles' memory: the code window a flash, the data and stack windows RAMs.
const CHIP: &[Target<Windows>] = &[
    Target {
        base: layout::CODE,
        shape: Shape::of::<Flash<{ layout::CODE_SIZE }>>(),
        read: |m, view, access| sim::memory::read(&mut m.code, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
    },
    Target {
        base: layout::DATA,
        shape: Shape::of::<Ram<{ layout::DATA_SIZE }>>(),
        read: |m, view, access| sim::memory::read(&mut m.data, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.data, view, access, value),
    },
    Target {
        base: layout::STACK,
        shape: Shape::of::<Ram<{ layout::STACK_SIZE }>>(),
        read: |m, view, access| sim::memory::read(&mut m.stack, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.stack, view, access, value),
    },
];

impl Chip for Windows {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

/// Each window's functions read and write through the bus: the flash's bytes and no write, the RAMs' bytes. The
/// translator's fast path serves these accesses without them (specs/architecture/access-site.md).
#[test]
fn each_window_reads_and_writes_through_the_bus() {
    let mut bus = Bus::<Windows>::new(Windows {
        code: Flash,
        data: Ram,
        stack: Ram,
    });
    let at = || Instant::from_ps(0);
    for (base, stored) in [(layout::CODE, 0), (layout::DATA, 7), (layout::STACK, 7)] {
        let word = sim::memory::Transfer::new(base, Width::W32).expect("an aligned word");
        bus.write(word, 7, at).expect("each window takes a write");
        assert_eq!(
            bus.read(word, at).map(|(value, _)| value),
            Ok(stored),
            "{base:#x}"
        );
    }
}

/// Sorted and apart, checked at compile time; the bus holds bytes over each whole window of the chip of the oracles'
/// memory.
#[test]
fn the_chip_s_description_is_sorted_and_the_bus_holds_each_window_s_bytes() {
    let sorted = CHIP
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].shape.size()) <= u64::from(w[1].base));
    assert!(sorted);
    let insn = Insn::from_word(0xBF00, false);
    let soc = memory(layout::CODE, insn);
    let lengths: Vec<usize> = CHIP
        .iter()
        .map(|t| soc.view(t.base).expect("the target is mapped").len())
        .collect();
    let sizes: Vec<usize> = CHIP.iter().map(|t| t.shape.size() as usize).collect();
    assert_eq!(sizes, lengths);
    let shapes = CHIP.iter().map(|t| t.shape).collect::<Vec<_>>();
    assert_eq!(
        shapes,
        [
            Shape::of::<Flash<{ layout::CODE_SIZE }>>(),
            Shape::of::<Ram<{ layout::DATA_SIZE }>>(),
            Shape::of::<Ram<{ layout::STACK_SIZE }>>(),
        ]
    );
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// A write to the code window changes nothing: the window is a flash.
#[test]
fn a_write_to_the_code_window_changes_nothing() {
    let insn = Insn::from_word(0xBF00, false);
    let mut soc = memory(layout::CODE, insn);
    let pieces = Transfers::split(layout::CODE, Width::W8);
    assert!(
        pieces
            .write(1, &mut |t, v| soc.write(t, v, || Instant::from_ps(0)))
            .is_ok()
    );
    assert_eq!(soc, memory(layout::CODE, insn));
}

/// The code window, zero but for the instruction at the pc, and the data and stack windows, each word a function of its
/// address, so that two stacks or two addresses load other values.
fn memory(pc: u32, insn: Insn) -> Bus<Windows> {
    let mut soc = Bus::new(Windows {
        code: Flash,
        data: Ram,
        stack: Ram,
    });
    let offset = (pc - layout::CODE) as usize;
    let bytes = insn.bytes();
    let code = soc
        .view_mut(layout::CODE)
        .expect("the code window is mapped");
    code[offset..offset + bytes.len()].copy_from_slice(&bytes);
    for base in [layout::DATA, layout::STACK] {
        let window = soc.view_mut(base).expect("the window is mapped");
        let (words, _) = window.as_chunks_mut::<4>();
        for (word, a) in words.iter_mut().zip((base..).step_by(4)) {
            *word = a.wrapping_mul(0x9E37_79B9).to_le_bytes();
        }
    }
    soc
}

/// The architecture the words run on: the DSP extension and four priority bits, as the vectors' board has, at a block
/// cap of 1.
fn arch() -> Armv8m {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let arch = Armv8m::new(config, |_| Cycles1::ONE).expect("the core builds");
    sim_arch_armv8m::__private::with_block_cap(arch, NonZeroUsize::MIN)
        .expect("the block cap applies")
}

/// The register kinds of the field types whose values a word reads or writes, and whether it reads them.
fn value_role(kind: FieldKind) -> Option<bool> {
    match kind {
        FieldKind::Src | FieldKind::SrcDst | FieldKind::SrcDstPc => Some(true),
        FieldKind::Dst | FieldKind::DstPc => Some(false),
        _ => None,
    }
}

/// Whether `kind` is a register's.
fn register(kind: FieldKind) -> bool {
    value_role(kind).is_some()
        || matches!(
            kind,
            FieldKind::Base | FieldKind::WbBase | FieldKind::Index | FieldKind::Target
        )
}

/// The width of `field`: the sum of its parts'.
fn width(field: &EncodingField<Armv8m>) -> u32 {
    field.parts().iter().map(|&(_, w)| w).sum()
}

/// A number below `n`, drawn.
fn below(rng: &mut Rng, n: usize) -> usize {
    rng.below(u32::try_from(n).expect("the value fits u32")) as usize
}

/// A register for `field`, drawn: one in four that of an earlier field of `used`, else R0 to R7 of 3 bits, R0 to R12 or
/// LR of 4; then one of `used`.
fn drawn_register(rng: &mut Rng, field: &EncodingField<Armv8m>, used: &mut Vec<u32>) -> u32 {
    let earlier = !used.is_empty() && rng.below(4) == 0;
    let v = if earlier {
        used[below(rng, used.len())]
    } else {
        let r = rng.below(if width(field) == 3 { 8 } else { 14 });
        if r == 13 { 14 } else { r }
    };
    used.push(v);
    v
}

/// The bits of `field`'s value `v` in a word: its parts, the first the highest bits of `v`.
fn deposit(field: &EncodingField<Armv8m>, v: u32) -> u32 {
    let mut below = width(field);
    field.parts().iter().fold(0, |w, &(lowest, part)| {
        below -= part;
        w | (v >> below & (u32::MAX >> (32 - part))) << lowest
    })
}

/// The value of `field` in `word`.
fn extract(field: &EncodingField<Armv8m>, word: u32) -> u32 {
    field.parts().iter().fold(0, |v, &(lowest, part)| {
        v << part | word >> lowest & (u32::MAX >> (32 - part))
    })
}

/// An encoding, the test values of its fields, and the architecture its words run on.
struct Encoded {
    at: (usize, usize),
    encoding: &'static Encoding<Armv8m>,
    /// Each field's test values (a value and a shift type's amount); none of a register or a should-be field.
    levels: Vec<Vec<(u32, u32)>>,
    arch: Armv8m,
}

impl Encoded {
    /// The encoding named `name`, `instruction encoding`.
    fn new(name: &str) -> Self {
        let mut all = Armv8m::INSTRUCTIONS
            .iter()
            .enumerate()
            .flat_map(|(i, entry)| {
                let encodings = entry.encodings().iter().enumerate();
                encodings.map(move |(e, encoding)| ((i, e), entry.name(), encoding))
            });
        let (at, _, encoding) = all
            .find(|(_, instruction, e)| format!("{instruction} {}", e.name()) == name)
            .expect("the encoding is in the instructions");
        let levels = (0..encoding.fields().len())
            .map(|k| {
                let kind = encoding.fields()[k].kind();
                let own = !register(kind) && !matches!(kind, FieldKind::ShouldBe(_));
                let typed = own.then(|| values(&FieldAt::new(at, k)));
                typed.flatten().unwrap_or_default()
            })
            .collect();
        Self {
            at,
            encoding,
            levels,
            arch: arch(),
        }
    }

    /// The field of `kind`'s index, if the encoding has one.
    fn field(&self, kind: FieldKind) -> Option<usize> {
        self.encoding.fields().iter().position(|f| f.kind() == kind)
    }

    /// A word of the encoding, if the draw gives one that executes outside an IT block at `pc`: each register field
    /// R0 to R12 or LR, one in four an earlier field's, its other fields of their test values.
    fn draw(&self, rng: &mut Rng, pc: u32) -> Option<Insn> {
        let fields = self.encoding.fields();
        let (mut word, mut used, mut amount) = (self.encoding.pattern().value(), Vec::new(), None);
        for (field, levels) in fields.iter().zip(&self.levels) {
            let v = match field.kind() {
                FieldKind::ShouldBe(v) => v,
                FieldKind::ShiftAmount => continue,
                kind if register(kind) => drawn_register(rng, field, &mut used),
                kind => {
                    let (v, shift) = levels[below(rng, levels.len())];
                    amount = amount.or((kind == FieldKind::ShiftType).then_some(shift));
                    v
                }
            };
            word |= deposit(field, v);
        }
        if let Some(k) = self.field(FieldKind::ShiftAmount) {
            word |= deposit(&fields[k], amount.unwrap_or(0));
        }
        let insn = Insn::from_word(word, self.encoding.pattern().bits() == 32);
        let halfwords = match insn {
            Insn::Narrow(hw) => [hw, 0],
            Insn::Wide(hw1, hw2) => [hw1, hw2],
        };
        let executes = verdict(&self.arch, halfwords, pc, 0) == Verdict::Instruction;
        (found(insn) == Some(self.at) && executes).then_some(insn)
    }

    /// The values of its fields of values of their own (no register, no immediate) in `word`, each with its field.
    fn own_values(&self, word: u32) -> Vec<(usize, u32)> {
        let fields = self.encoding.fields().iter().enumerate();
        let own = fields.filter(|(_, f)| {
            matches!(
                f.kind(),
                FieldKind::SysM
                    | FieldKind::MsrMask
                    | FieldKind::Hint
                    | FieldKind::Op
                    | FieldKind::FirstCond
                    | FieldKind::Rotate
                    | FieldKind::RegShiftType
            )
        });
        own.map(|(k, f)| (k, extract(f, word))).collect()
    }

    /// The words: [`WORDS`] at least, and more until each value of each field of values of its own is in one.
    fn words(&self, rng: &mut Rng) -> Vec<(Insn, u32)> {
        let pattern = self.encoding.pattern().value();
        let own = self.own_values(pattern);
        let mut wanted: Vec<(usize, u32)> = own
            .iter()
            .flat_map(|&(k, _)| self.levels[k].iter().map(move |&(v, _)| (k, v)))
            .collect();
        let mut words: Vec<(Insn, u32)> = Vec::new();
        for _ in 0..DRAWS {
            if words.len() >= WORDS && wanted.is_empty() {
                break;
            }
            let pc = layout::CODE + 0x2000 + 4 * rng.below(0x1000);
            let drawn = self
                .draw(rng, pc)
                .map(|insn| (insn, self.own_values(insn.word())));
            let Some((insn, own)) = drawn else {
                continue;
            };
            if words.len() < WORDS || own.iter().any(|v| wanted.contains(v)) {
                wanted.retain(|v| !own.contains(v));
                words.push((insn, pc));
            }
        }
        words
    }

    /// A state for `insn` at `pc`: random registers, a base in the data window, a small index, a target in the code
    /// window, random flags, MSP selected and PSP apart, privileged, the monitor set, outside an IT block.
    fn state(&self, rng: &mut Rng, insn: Insn, pc: u32) -> Armv8mState {
        let mut s = Armv8mState {
            sp: layout::STACK + 0x800,
            other_sp: layout::STACK + 0x600,
            lr: rng.next_u32(),
            n: rng.below(2),
            z: rng.below(2),
            c: rng.below(2),
            v: rng.below(2),
            q: rng.below(2),
            ge: rng.below(16),
            t: 1,
            exclusive: 1,
            event: 1,
            pc,
            ..Armv8mState::default()
        };
        for r in &mut s.r {
            *r = rng.next_u32();
        }
        for field in self.encoding.fields() {
            let n = extract(field, insn.word()) as usize;
            let v = match field.kind() {
                FieldKind::Base | FieldKind::WbBase => {
                    layout::DATA + 0x1000 + (rng.below(0x1000) & !3)
                }
                FieldKind::Index => 4,
                FieldKind::Target => (layout::CODE + 2 * rng.below(layout::CODE_SIZE / 2)) | 1,
                _ => continue,
            };
            Varied::Register(n).set(&mut s, v);
        }
        s
    }
}

/// A word's runs on a translator and a core of their own: each run starts from the memory of [`memory`], its data and
/// stack windows written back through the bus (a change of the core's bus, so the translator translates the word
/// again, as for a new core), the code window being a flash no run changes.
struct Runs {
    translator: Translator<Armv8m, Windows>,
    core: Core<Armv8m>,
    bus: TrackedBus<Windows>,
    /// The bytes of the data and the stack window before a run.
    start: [Vec<u8>; 2],
    base: Armv8mState,
}

impl Runs {
    /// The runs of `insn` at the pc of `base`.
    fn new(encoded: &Encoded, insn: Insn, base: &Armv8mState) -> Self {
        let bus = memory(base.pc, insn);
        let start = WRITABLE.map(|window| bus.view(window).expect("the window is mapped").to_vec());
        let mut arch = encoded.arch.clone();
        *arch.state_mut() = *base;
        let core = Core::new(arch);
        Self {
            translator: Translator::new().expect("the translator builds"),
            core,
            bus: TrackedBus::new(bus),
            start,
            base: *base,
        }
    }

    /// The run from the base state with `varied` at its `k`th value, as [`Ran`].
    fn run(&mut self, varied: Varied, k: usize) -> Ran {
        let mut state = self.base;
        let v = varied.value(k);
        varied.set(&mut state, v);
        let core = &mut self.core;
        *core.arch_mut().state_mut() = state;
        for (window, bytes) in WRITABLE.iter().zip(&self.start) {
            let view = self.bus.bus_mut().view_mut(*window);
            view.expect("the window is mapped").copy_from_slice(bytes);
        }
        let budget = Budget {
            clock: CoreClock::new(Clock::new(
                Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
                Instant::from_ps(0),
            )),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(1),
        };
        let end = self.translator.run(core, &mut self.bus, budget);
        let left = *core.arch().state();
        // A fault the word raised, taken in the run, its frame stacked: what the word shows is its cause and its return
        // address, as the state before it; the frame, the entry's registers, and its escalation or lockup are the
        // exception model's (specs/architecture/exceptions.md, "Taking an exception"), which stacks every flag.
        let entered = left.ipsr != state.ipsr || left.execution_state != state.execution_state;
        let mut after = if entered {
            Armv8mState {
                cfsr: left.cfsr,
                bfar: left.bfar,
                ret: left.ret,
                ..state
            }
        } else {
            left
        };
        after = architectural(after);
        let last = varied.take(&mut after);
        let mut first = architectural(state);
        let started = varied.take(&mut first);
        let bytes = if entered {
            self.start.clone()
        } else {
            WRITABLE.map(|window| {
                self.bus
                    .bus()
                    .view(window)
                    .expect("the window is mapped")
                    .to_vec()
            })
        };
        // The entry's end and cycles, also the exception model's: the run's end as of none.
        let end = if entered {
            Progress {
                cycles: CycleCount::new(0),
                core: sim::CoreState::Running,
            }
        } else {
            end
        };
        ((end, after, bytes), (last, started))
    }

    /// Whether a change of `varied` alone changes the run.
    fn reads(&mut self, varied: Varied) -> bool {
        let runs: Vec<Ran> = (0..varied.count()).map(|k| self.run(varied, k)).collect();
        runs.iter()
            .enumerate()
            .any(|(k, a)| runs[k + 1..].iter().any(|b| differ(a, b)))
    }
}

/// What the runs of an encoding's words found: per field, whether its register was seen read (where every field that
/// names it agrees on its role); per kind, the words that declare it and those that show it; and each disagreement.
#[derive(Default)]
struct Seen {
    fields: Vec<Option<bool>>,
    declared: Vec<Kind>,
    shown: Vec<Kind>,
    wrong: Vec<String>,
}

/// The registers of `insn`'s value fields, each with the fields that name it: a register every field of which holds a
/// value and agrees whether it is read; one an address's field names too, or of fields that disagree, isn't varied.
fn registers(encoded: &Encoded, insn: Insn) -> Vec<(usize, Vec<usize>)> {
    let fields = encoded.encoding.fields();
    let mut out: Vec<(usize, Option<bool>, Vec<usize>)> = Vec::new();
    let named = fields
        .iter()
        .enumerate()
        .filter(|(_, f)| register(f.kind()));
    for (k, field) in named {
        let n = extract(field, insn.word()) as usize;
        let role = value_role(field.kind());
        match out.iter_mut().find(|(r, ..)| *r == n) {
            Some((_, reads, at)) if role.is_some() && role == *reads => at.push(k),
            Some((_, reads, at)) => {
                *reads = None;
                at.clear();
            }
            None => out.push((n, role, role.map_or(Vec::new(), |_| vec![k]))),
        }
    }
    let varied = out.into_iter().filter(|(_, _, at)| !at.is_empty());
    varied.map(|(n, _, at)| (n, at)).collect()
}

/// The runs of `insn` at `pc` against its facts: each register of a value field and each kind of state.
fn check_word(encoded: &Encoded, (insn, pc): (Insn, u32), rng: &mut Rng, seen: &mut Seen) {
    let facts = encoded
        .encoding
        .facts(insn.word())
        .expect("the word has facts");
    let base = encoded.state(rng, insn, pc);
    let mut runs = Runs::new(encoded, insn, &base);
    for (n, at) in registers(encoded, insn) {
        let read = runs.reads(Varied::Register(n));
        for k in at {
            seen.fields[k] = Some(seen.fields[k].unwrap_or(false) || read);
        }
    }
    for kind in Kind::ALL {
        let declared = kind.declared(facts.reads, facts.privileged);
        let shown = runs.reads(Varied::State(kind));
        seen.declared.extend(declared.then_some(kind));
        seen.shown.extend(shown.then_some(kind));
        let undeclared = format!("{:08x}: reads {kind:?}, undeclared", insn.word());
        seen.wrong
            .extend((shown && !declared).then_some(undeclared));
    }
}

/// The reads the words of the encoding named `name` declare are those the translator's runs show.
pub(super) fn the_declared_reads_are_the_translators(name: &str) {
    let encoded = Encoded::new(name);
    let mut rng = Rng::new(hash(name));
    let words = encoded.words(&mut rng);
    assert!(!words.is_empty(), "{name}: no word executes");
    let mut seen = Seen {
        fields: vec![None; encoded.encoding.fields().len()],
        ..Seen::default()
    };
    for word in words {
        check_word(&encoded, word, &mut rng, &mut seen);
    }
    for (k, field) in encoded.encoding.fields().iter().enumerate() {
        let (declared, read) = (value_role(field.kind()), seen.fields[k]);
        let differs = declared.is_some() && read.is_some() && declared != read;
        let message = format!("{}: read {read:?}, declared {declared:?}", field.name());
        seen.wrong.extend(differs.then_some(message));
        let untested = format!("{}: untested", field.name());
        seen.wrong
            .extend((declared.is_some() && read.is_none()).then_some(untested));
    }
    for kind in Kind::ALL {
        let never = seen.declared.contains(&kind) && !seen.shown.contains(&kind);
        seen.wrong
            .extend(never.then_some(format!("{kind:?}: declared, never read")));
    }
    seen.wrong.dedup();
    assert!(seen.wrong.is_empty(), "{name}: {:#?}", seen.wrong);
}

/// The list names each encoding of the tables once, in their order.
#[test]
fn each_encoding_has_its_test() {
    let all: Vec<String> = Armv8m::INSTRUCTIONS
        .iter()
        .flat_map(|entry| {
            let encodings = entry.encodings().iter();
            encodings.map(move |e| format!("{} {}", entry.name(), e.name()))
        })
        .collect();
    assert_eq!(ENCODINGS, all);
}

/// The check `check` of the encoding `name`.
fn check(name: &str, check: fn(&str)) {
    check(name);
}

sim_test_support::test_each!(check; const ENCODINGS: &[&str] = [
    add_immediate_t1 = "ADD (immediate) T1",
    add_immediate_t2 = "ADD (immediate) T2",
    add_immediate_t3 = "ADD (immediate) T3",
    add_immediate_t4 = "ADD (immediate) T4",
    add_sp_plus_immediate_t1 = "ADD (SP plus immediate) T1",
    add_sp_plus_immediate_t2 = "ADD (SP plus immediate) T2",
    add_sp_plus_immediate_t3 = "ADD (SP plus immediate) T3",
    add_sp_plus_immediate_t4 = "ADD (SP plus immediate) T4",
    add_register_t1 = "ADD (register) T1",
    add_register_t2 = "ADD (register) T2",
    add_register_t3 = "ADD (register) T3",
    cmn_immediate_t1 = "CMN (immediate) T1",
    cmp_immediate_t1 = "CMP (immediate) T1",
    cmp_immediate_t2 = "CMP (immediate) T2",
    mov_immediate_t1 = "MOV (immediate) T1",
    mov_immediate_t2 = "MOV (immediate) T2",
    mov_immediate_t3 = "MOV (immediate) T3",
    mov_register_t1 = "MOV (register) T1",
    mov_register_t2 = "MOV (register) T2",
    mov_register_t3 = "MOV (register) T3",
    mul_t1 = "MUL T1",
    mul_t2 = "MUL T2",
    and_immediate_t1 = "AND (immediate) T1",
    and_register_t1 = "AND (register) T1",
    and_register_t2 = "AND (register) T2",
    bic_immediate_t1 = "BIC (immediate) T1",
    bic_register_t1 = "BIC (register) T1",
    bic_register_t2 = "BIC (register) T2",
    orr_immediate_t1 = "ORR (immediate) T1",
    orr_register_t1 = "ORR (register) T1",
    orr_register_t2 = "ORR (register) T2",
    orn_immediate_t1 = "ORN (immediate) T1",
    orn_register_t1 = "ORN (register) T1",
    eor_immediate_t1 = "EOR (immediate) T1",
    eor_register_t1 = "EOR (register) T1",
    eor_register_t2 = "EOR (register) T2",
    mvn_immediate_t1 = "MVN (immediate) T1",
    mvn_register_t1 = "MVN (register) T1",
    mvn_register_t2 = "MVN (register) T2",
    tst_immediate_t1 = "TST (immediate) T1",
    tst_register_t1 = "TST (register) T1",
    tst_register_t2 = "TST (register) T2",
    teq_immediate_t1 = "TEQ (immediate) T1",
    teq_register_t1 = "TEQ (register) T1",
    adc_immediate_t1 = "ADC (immediate) T1",
    adc_register_t1 = "ADC (register) T1",
    adc_register_t2 = "ADC (register) T2",
    sbc_immediate_t1 = "SBC (immediate) T1",
    sbc_register_t1 = "SBC (register) T1",
    sbc_register_t2 = "SBC (register) T2",
    sub_immediate_t1 = "SUB (immediate) T1",
    sub_immediate_t2 = "SUB (immediate) T2",
    sub_immediate_t3 = "SUB (immediate) T3",
    sub_immediate_t4 = "SUB (immediate) T4",
    sub_register_t1 = "SUB (register) T1",
    sub_register_t2 = "SUB (register) T2",
    rsb_immediate_t1 = "RSB (immediate) T1",
    rsb_immediate_t2 = "RSB (immediate) T2",
    rsb_register_t1 = "RSB (register) T1",
    cmp_register_t1 = "CMP (register) T1",
    cmp_register_t2 = "CMP (register) T2",
    cmp_register_t3 = "CMP (register) T3",
    cmn_register_t1 = "CMN (register) T1",
    cmn_register_t2 = "CMN (register) T2",
    add_sp_plus_register_t1 = "ADD (SP plus register) T1",
    add_sp_plus_register_t2 = "ADD (SP plus register) T2",
    add_sp_plus_register_t3 = "ADD (SP plus register) T3",
    sub_sp_minus_immediate_t1 = "SUB (SP minus immediate) T1",
    sub_sp_minus_immediate_t2 = "SUB (SP minus immediate) T2",
    sub_sp_minus_immediate_t3 = "SUB (SP minus immediate) T3",
    sub_sp_minus_register_t1 = "SUB (SP minus register) T1",
    adr_t1 = "ADR T1",
    adr_t2 = "ADR T2",
    adr_t3 = "ADR T3",
    movt_t1 = "MOVT T1",
    mov_movs_register_shifted_register_t1 = "MOV, MOVS (register-shifted register) T1",
    mov_movs_register_shifted_register_t2 = "MOV, MOVS (register-shifted register) T2",
    mla_t1 = "MLA T1",
    mls_t1 = "MLS T1",
    umull_t1 = "UMULL T1",
    umlal_t1 = "UMLAL T1",
    smull_t1 = "SMULL T1",
    smlal_t1 = "SMLAL T1",
    udiv_t1 = "UDIV T1",
    sdiv_t1 = "SDIV T1",
    clz_t1 = "CLZ T1",
    rbit_t1 = "RBIT T1",
    rev_t1 = "REV T1",
    rev_t2 = "REV T2",
    rev16_t1 = "REV16 T1",
    rev16_t2 = "REV16 T2",
    revsh_t1 = "REVSH T1",
    revsh_t2 = "REVSH T2",
    ubfx_t1 = "UBFX T1",
    sbfx_t1 = "SBFX T1",
    bfi_t1 = "BFI T1",
    bfc_t1 = "BFC T1",
    uxtb_t1 = "UXTB T1",
    uxtb_t2 = "UXTB T2",
    uxth_t1 = "UXTH T1",
    uxth_t2 = "UXTH T2",
    sxtb_t1 = "SXTB T1",
    sxtb_t2 = "SXTB T2",
    sxth_t1 = "SXTH T1",
    sxth_t2 = "SXTH T2",
    smulbb_smulbt_smultb_smultt_t1 = "SMULBB, SMULBT, SMULTB, SMULTT T1",
    smlabb_smlabt_smlatb_smlatt_t1 = "SMLABB, SMLABT, SMLATB, SMLATT T1",
    uxtab_t1 = "UXTAB T1",
    uxtah_t1 = "UXTAH T1",
    sxtab_t1 = "SXTAB T1",
    sxtah_t1 = "SXTAH T1",
    smulwb_smulwt_t1 = "SMULWB, SMULWT T1",
    smlawb_smlawt_t1 = "SMLAWB, SMLAWT T1",
    smuad_smuadx_t1 = "SMUAD, SMUADX T1",
    smusd_smusdx_t1 = "SMUSD, SMUSDX T1",
    smlad_smladx_t1 = "SMLAD, SMLADX T1",
    smlsd_smlsdx_t1 = "SMLSD, SMLSDX T1",
    smmul_smmulr_t1 = "SMMUL, SMMULR T1",
    smmla_smmlar_t1 = "SMMLA, SMMLAR T1",
    smmls_smmlsr_t1 = "SMMLS, SMMLSR T1",
    smlalbb_smlalbt_smlaltb_smlaltt_t1 = "SMLALBB, SMLALBT, SMLALTB, SMLALTT T1",
    smlald_smlaldx_t1 = "SMLALD, SMLALDX T1",
    smlsld_smlsldx_t1 = "SMLSLD, SMLSLDX T1",
    umaal_t1 = "UMAAL T1",
    usad8_t1 = "USAD8 T1",
    usada8_t1 = "USADA8 T1",
    ssat16_t1 = "SSAT16 T1",
    usat16_t1 = "USAT16 T1",
    qadd_t1 = "QADD T1",
    qsub_t1 = "QSUB T1",
    qdadd_t1 = "QDADD T1",
    qdsub_t1 = "QDSUB T1",
    sadd8_t1 = "SADD8 T1",
    sadd16_t1 = "SADD16 T1",
    ssub8_t1 = "SSUB8 T1",
    ssub16_t1 = "SSUB16 T1",
    sasx_t1 = "SASX T1",
    ssax_t1 = "SSAX T1",
    qadd8_t1 = "QADD8 T1",
    qadd16_t1 = "QADD16 T1",
    qsub8_t1 = "QSUB8 T1",
    qsub16_t1 = "QSUB16 T1",
    qasx_t1 = "QASX T1",
    qsax_t1 = "QSAX T1",
    shadd8_t1 = "SHADD8 T1",
    shadd16_t1 = "SHADD16 T1",
    shsub8_t1 = "SHSUB8 T1",
    shsub16_t1 = "SHSUB16 T1",
    shasx_t1 = "SHASX T1",
    shsax_t1 = "SHSAX T1",
    uadd8_t1 = "UADD8 T1",
    uadd16_t1 = "UADD16 T1",
    usub8_t1 = "USUB8 T1",
    usub16_t1 = "USUB16 T1",
    uasx_t1 = "UASX T1",
    usax_t1 = "USAX T1",
    uqadd8_t1 = "UQADD8 T1",
    uqadd16_t1 = "UQADD16 T1",
    uqsub8_t1 = "UQSUB8 T1",
    uqsub16_t1 = "UQSUB16 T1",
    uqasx_t1 = "UQASX T1",
    uqsax_t1 = "UQSAX T1",
    uhadd8_t1 = "UHADD8 T1",
    uhadd16_t1 = "UHADD16 T1",
    uhsub8_t1 = "UHSUB8 T1",
    uhsub16_t1 = "UHSUB16 T1",
    uhasx_t1 = "UHASX T1",
    uhsax_t1 = "UHSAX T1",
    sel_t1 = "SEL T1",
    pkhbt_pkhtb_t1 = "PKHBT, PKHTB T1",
    sxtb16_t1 = "SXTB16 T1",
    uxtb16_t1 = "UXTB16 T1",
    sxtab16_t1 = "SXTAB16 T1",
    uxtab16_t1 = "UXTAB16 T1",
    ssat_t1 = "SSAT T1",
    usat_t1 = "USAT T1",
    ldrex_t1 = "LDREX T1",
    ldrexb_t1 = "LDREXB T1",
    ldrexh_t1 = "LDREXH T1",
    strex_t1 = "STREX T1",
    strexb_t1 = "STREXB T1",
    strexh_t1 = "STREXH T1",
    clrex_t1 = "CLREX T1",
    lda_t1 = "LDA T1",
    ldab_t1 = "LDAB T1",
    ldah_t1 = "LDAH T1",
    stl_t1 = "STL T1",
    stlb_t1 = "STLB T1",
    stlh_t1 = "STLH T1",
    ldaex_t1 = "LDAEX T1",
    ldaexb_t1 = "LDAEXB T1",
    ldaexh_t1 = "LDAEXH T1",
    stlex_t1 = "STLEX T1",
    stlexb_t1 = "STLEXB T1",
    stlexh_t1 = "STLEXH T1",
    ldrt_t1 = "LDRT T1",
    strt_t1 = "STRT T1",
    ldrbt_t1 = "LDRBT T1",
    strbt_t1 = "STRBT T1",
    ldrht_t1 = "LDRHT T1",
    strht_t1 = "STRHT T1",
    ldrsbt_t1 = "LDRSBT T1",
    ldrsht_t1 = "LDRSHT T1",
    pld_literal_t1 = "PLD (literal) T1",
    pld_pldw_immediate_t1 = "PLD, PLDW (immediate) T1",
    pld_pldw_immediate_t2 = "PLD, PLDW (immediate) T2",
    pld_pldw_register_t1 = "PLD, PLDW (register) T1",
    pli_immediate_literal_t1 = "PLI (immediate, literal) T1",
    pli_immediate_literal_t2 = "PLI (immediate, literal) T2",
    pli_immediate_literal_t3 = "PLI (immediate, literal) T3",
    pli_register_t1 = "PLI (register) T1",
    reserved_hint_t1 = "Reserved hint T1",
    reserved_hint_t2 = "Reserved hint T2",
    reserved_hint_register = "Reserved hint REGISTER",
    reserved_hint_negative = "Reserved hint NEGATIVE",
    reserved_hint_positive = "Reserved hint POSITIVE",
    reserved_hint_literal = "Reserved hint LITERAL",
    mrs_t1 = "MRS T1",
    msr_register_t1 = "MSR (register) T1",
    cps_t1 = "CPS T1",
    dmb_t1 = "DMB T1",
    dsb_t1 = "DSB T1",
    isb_t1 = "ISB T1",
    csdb_t1 = "CSDB T1",
    ssbb_t1 = "SSBB T1",
    pssbb_t1 = "PSSBB T1",
    svc_t1 = "SVC T1",
    yield_t1 = "YIELD T1",
    yield_t2 = "YIELD T2",
    sev_t1 = "SEV T1",
    sev_t2 = "SEV T2",
    wfe_t1 = "WFE T1",
    wfe_t2 = "WFE T2",
    wfi_t1 = "WFI T1",
    wfi_t2 = "WFI T2",
    nocp_t1 = "NOCP T1",
    nocp_t2 = "NOCP T2",
    ldr_immediate_t1 = "LDR (immediate) T1",
    ldr_immediate_t2 = "LDR (immediate) T2",
    ldr_immediate_t3 = "LDR (immediate) T3",
    ldr_immediate_t4 = "LDR (immediate) T4",
    ldr_literal_t1 = "LDR (literal) T1",
    ldr_literal_t2 = "LDR (literal) T2",
    ldr_register_t1 = "LDR (register) T1",
    ldr_register_t2 = "LDR (register) T2",
    ldrb_immediate_t1 = "LDRB (immediate) T1",
    ldrb_immediate_t2 = "LDRB (immediate) T2",
    ldrb_immediate_t3 = "LDRB (immediate) T3",
    ldrb_literal_t1 = "LDRB (literal) T1",
    ldrb_register_t1 = "LDRB (register) T1",
    ldrb_register_t2 = "LDRB (register) T2",
    ldrh_immediate_t1 = "LDRH (immediate) T1",
    ldrh_immediate_t2 = "LDRH (immediate) T2",
    ldrh_immediate_t3 = "LDRH (immediate) T3",
    ldrh_literal_t1 = "LDRH (literal) T1",
    ldrh_register_t1 = "LDRH (register) T1",
    ldrh_register_t2 = "LDRH (register) T2",
    ldrsb_immediate_t1 = "LDRSB (immediate) T1",
    ldrsb_immediate_t2 = "LDRSB (immediate) T2",
    ldrsb_literal_t1 = "LDRSB (literal) T1",
    ldrsb_register_t1 = "LDRSB (register) T1",
    ldrsb_register_t2 = "LDRSB (register) T2",
    ldrsh_immediate_t1 = "LDRSH (immediate) T1",
    ldrsh_immediate_t2 = "LDRSH (immediate) T2",
    ldrsh_literal_t1 = "LDRSH (literal) T1",
    ldrsh_register_t1 = "LDRSH (register) T1",
    ldrsh_register_t2 = "LDRSH (register) T2",
    str_immediate_t1 = "STR (immediate) T1",
    str_immediate_t2 = "STR (immediate) T2",
    str_immediate_t3 = "STR (immediate) T3",
    str_immediate_t4 = "STR (immediate) T4",
    str_register_t1 = "STR (register) T1",
    str_register_t2 = "STR (register) T2",
    strb_immediate_t1 = "STRB (immediate) T1",
    strb_immediate_t2 = "STRB (immediate) T2",
    strb_immediate_t3 = "STRB (immediate) T3",
    strb_register_t1 = "STRB (register) T1",
    strb_register_t2 = "STRB (register) T2",
    strh_immediate_t1 = "STRH (immediate) T1",
    strh_immediate_t2 = "STRH (immediate) T2",
    strh_immediate_t3 = "STRH (immediate) T3",
    strh_register_t1 = "STRH (register) T1",
    strh_register_t2 = "STRH (register) T2",
    ldrd_immediate_t1 = "LDRD (immediate) T1",
    ldrd_literal_t1 = "LDRD (literal) T1",
    strd_immediate_t1 = "STRD (immediate) T1",
    ldm_ldmia_ldmfd_t1 = "LDM, LDMIA, LDMFD T1",
    ldm_ldmia_ldmfd_t2 = "LDM, LDMIA, LDMFD T2",
    ldm_ldmia_ldmfd_t3 = "LDM, LDMIA, LDMFD T3",
    ldmdb_ldmea_t1 = "LDMDB, LDMEA T1",
    stm_stmia_stmea_t1 = "STM, STMIA, STMEA T1",
    stm_stmia_stmea_t2 = "STM, STMIA, STMEA T2",
    stmdb_stmfd_t1 = "STMDB, STMFD T1",
    stmdb_stmfd_t2 = "STMDB, STMFD T2",
    b_t1 = "B T1",
    b_t2 = "B T2",
    b_t3 = "B T3",
    b_t4 = "B T4",
    bl_t1 = "BL T1",
    bx_bxns_t1 = "BX, BXNS T1",
    it_t1 = "IT T1",
    blx_blxns_t1 = "BLX, BLXNS T1",
    cbnz_cbz_t1 = "CBNZ, CBZ T1",
    tbb_tbh_t1 = "TBB, TBH T1",
    nop_t1 = "NOP T1",
    nop_t2 = "NOP T2",
    bkpt_t1 = "BKPT T1",
    udf_t1 = "UDF T1",
    udf_t2 = "UDF T2",
]; [
    the_declared_reads_are_the_translators = crate::reads::the_declared_reads_are_the_translators,
    its_rows_at_an_offset_are_accesses = crate::plan::tests::its_rows_at_an_offset_are_accesses,
    its_rows_in_it_blocks_have_an_effect = crate::plan::tests::its_rows_in_it_blocks_have_an_effect,
]);
