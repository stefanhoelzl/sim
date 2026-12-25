//! The reads each word of the FPU declares against the translator's runs, one test per encoding, as [`super`]'s of the
//! core's: the S registers of its facts, the APSR's N, Z, C, and V, and FPSCR's `RMode`, FZ, DN, AHP, condition flags, and
//! cumulative bits, each of these alone, since an instruction that sets one keeps the others. A context is active and
//! CP10 on, so that the FP check, whose reads are no word's facts, changes nothing.
//!
//! What a word reads shows only with some operands (a rounding with an inexact result, FZ with a subnormal number, DN
//! with a NaN), so each word runs from several states, some with every S register of one of these kinds.

use sim_arch_armv8m::{FpState, Fpu};

use super::{
    Armv8m, Armv8mState, Budget, Clock, Core, CoreClock, CycleAt, CycleCount, EncodingField,
    FieldKind, Freq, Insn, Instant, NonZeroUsize, Rng, State, TrackedBus, Translator, Verdict,
    WRITABLE, Windows, below, deposit, drawn_register, extract, hash, layout, memory, register,
};
use crate::plan::fp::{HALVES, NUMBERS, TO_INTEGERS};
use crate::plan::hints;
use crate::plan::typed::{FieldAt, bits, values};
use crate::tables::{Set, encoding, entry};

/// The words of an encoding, and the states each runs from: fewer of a load or a store, which moves its words as they are
/// whatever their kind.
const WORDS: usize = 8;
const STATES: usize = 9;
const STATES_OF_AN_ACCESS: usize = 3;

/// What a run varies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Varied {
    /// An S register.
    Single(u32),
    /// A flag of the APSR.
    Flag(State),
    /// Bits of FPSCR, the lowest at this place, of this width.
    Fpscr(State, u32, u32),
}

/// The state the words of the FPU may read.
const STATE: [Varied; 15] = [
    Varied::Flag(State::N),
    Varied::Flag(State::Z),
    Varied::Flag(State::C),
    Varied::Flag(State::V),
    Varied::Fpscr(State::RMODE, 22, 2),
    Varied::Fpscr(State::FZ, 24, 1),
    Varied::Fpscr(State::DN, 25, 1),
    Varied::Fpscr(State::AHP, 26, 1),
    Varied::Fpscr(State::FP_FLAGS, 28, 4),
    Varied::Fpscr(State::CUMULATIVE, 0, 1),
    Varied::Fpscr(State::CUMULATIVE, 1, 1),
    Varied::Fpscr(State::CUMULATIVE, 2, 1),
    Varied::Fpscr(State::CUMULATIVE, 3, 1),
    Varied::Fpscr(State::CUMULATIVE, 4, 1),
    Varied::Fpscr(State::CUMULATIVE, 7, 1),
];

impl Varied {
    /// The values it takes in turn: of an S register the one of `s` and two others, of four flags none and all, else every
    /// one.
    fn values(self, s: &Armv8mState) -> Vec<u32> {
        match self {
            Self::Single(n) => vec![s.fp.s()[n as usize], 0x3FC0_1234, 0xC120_5678],
            Self::Flag(_) => vec![0, 1],
            Self::Fpscr(_, _, 4) => vec![0, 0xF],
            Self::Fpscr(_, _, width) => (0..1 << width).collect(),
        }
    }

    /// Sets it in `s` to `v`; its value before.
    fn replace(self, s: &mut Armv8mState, v: u32) -> u32 {
        match self {
            Self::Single(n) => {
                let mut singles = s.fp.s();
                let was = std::mem::replace(&mut singles[n as usize], v);
                s.fp.set_s(singles);
                was
            }
            Self::Flag(flag) => {
                let slot = [&mut s.n, &mut s.z, &mut s.c, &mut s.v];
                let of = [State::N, State::Z, State::C, State::V];
                let at = of.iter().position(|&f| f == flag).expect("a flag");
                std::mem::replace(slot.into_iter().nth(at).expect("its word"), v)
            }
            Self::Fpscr(_, at, width) => {
                let mask = (1 << width) - 1;
                let fpscr = s.fp.fpscr();
                s.fp.set_fpscr(fpscr & !(mask << at) | v << at);
                fpscr >> at & mask
            }
        }
    }

    /// Whether `facts` say the word reads it.
    fn declared(self, facts: &sim_arch_armv8m::facts::Facts) -> bool {
        match self {
            Self::Single(n) => facts.singles >> n & 1 == 1,
            Self::Flag(s) | Self::Fpscr(s, ..) => facts.reads.contains(s),
        }
    }
}

/// An encoding of the FPU, with the test values of its fields, those of its hint too.
struct Encoded {
    at: (usize, usize),
    levels: Vec<Vec<(u32, u32)>>,
}

impl Encoded {
    fn new(name: &str) -> Self {
        let (instruction, e) = name.rsplit_once(' ').expect("an instruction's encoding");
        let named = |i: &usize| entry(*i).name() == instruction;
        let i = Set::Fpu.instructions().find(named).expect("the FPU has it");
        let mut encodings = entry(i).encodings().iter();
        let e = encodings.position(|x| x.name() == e).expect("it has it");
        let at = (i, e);
        let hint = hints::of(instruction, encoding(at).name());
        let fields = encoding(at).fields().iter().enumerate();
        let levels = fields.map(|(k, field)| {
            let own = values(&FieldAt::new(at, k)).unwrap_or_default();
            let more = hint.more_of(field.name());
            own.into_iter().chain(more).collect()
        });
        Self {
            at,
            levels: levels.collect(),
        }
    }

    fn fields(&self) -> &'static [EncodingField<Armv8m>] {
        encoding(self.at).fields()
    }

    /// The S or D registers that `word`'s fields name.
    fn registers(&self, word: u32) -> Vec<u32> {
        let named = self.fields().iter().filter(|f| of_the_fpu(f.kind()));
        named.map(|f| bits(f).extract(word)).collect()
    }

    /// A word that executes outside an IT block at `pc`, if the draw gives one: an FP register one in four an earlier
    /// field's.
    fn draw(&self, rng: &mut Rng, pc: u32) -> Option<Insn> {
        let mut word = encoding(self.at).pattern().value();
        let (mut used, mut singles) = (Vec::new(), Vec::new());
        for (field, levels) in self.fields().iter().zip(&self.levels) {
            word |= match field.kind() {
                FieldKind::ShouldBe(v) => deposit(field, v),
                kind if of_the_fpu(kind) => bits(field).deposit(drawn(rng, &mut singles)),
                kind if register(kind) => deposit(field, drawn_register(rng, field, &mut used)),
                _ => deposit(field, levels[below(rng, levels.len())].0),
            };
        }
        let insn = Insn::from_word(word, true);
        let executes = Set::Fpu.verdict(insn, pc, 0) == Verdict::Instruction;
        (Set::Fpu.found(insn) == Some(self.at) && executes).then_some(insn)
    }

    /// The state `k` for `insn` at `pc`: a base in the data window; the S registers of one in three subnormal numbers, of
    /// one in three NaNs, else of the plan's values; every bit of FPSCR random.
    fn state(&self, rng: &mut Rng, (insn, pc): (Insn, u32), k: usize) -> Armv8mState {
        let mut fp = FpState::new(Fpu::FPV5_SINGLE);
        fp.set_cpacr(0xF << 20);
        let lists = [NUMBERS, TO_INTEGERS, HALVES];
        fp.set_s(std::array::from_fn(|_| match k % 3 {
            0 => rng.next_u32() & 0x807F_FFFF | 1,
            1 => rng.next_u32() | 0x7F80_0001,
            _ => {
                let list = lists[below(rng, lists.len())][below(rng, 3)];
                list[below(rng, list.len())].value
            }
        }));
        fp.set_fpscr(rng.next_u32() & crate::format::FPSCR_BITS);
        let mut s = Armv8mState {
            r: std::array::from_fn(|_| rng.next_u32()),
            sp: layout::STACK + 0x800,
            other_sp: layout::STACK + 0x600,
            lr: rng.next_u32(),
            n: rng.below(2),
            z: rng.below(2),
            c: rng.below(2),
            v: rng.below(2),
            t: 1,
            control: 1 << 2,
            pc,
            fp,
            ..Armv8mState::default()
        };
        let bases = [FieldKind::Base, FieldKind::WbBase];
        for field in self.fields().iter().filter(|f| bases.contains(&f.kind())) {
            let address = layout::DATA + 0x1000 + (rng.below(0x1000) & !3);
            match extract(field, insn.word()) {
                14 => s.lr = address,
                n => s.r[n as usize] = address,
            }
        }
        s
    }
}

/// The number of an FP register, one in four one of `used`, then one of them.
fn drawn(rng: &mut Rng, used: &mut Vec<u32>) -> u32 {
    let earlier = !used.is_empty() && rng.below(4) == 0;
    let n = if earlier {
        used[below(rng, used.len())]
    } else {
        rng.below(32)
    };
    used.push(n);
    n
}

/// Whether `kind` is an FP register's.
const fn of_the_fpu(kind: FieldKind) -> bool {
    matches!(kind, FieldKind::Single(_) | FieldKind::Double(_))
}

/// A word's runs on a translator of its own.
struct Runs {
    translator: Translator<Armv8m, Windows>,
    core: Core<Armv8m>,
    bus: TrackedBus<Windows>,
    /// The bytes of the windows a run can write before it.
    start: [Vec<u8>; 2],
}

/// A run's state and memory without the varied value, and that value after it and before it.
type Ran = ((Armv8mState, [Vec<u8>; 2]), (u32, u32));

impl Runs {
    fn new(insn: Insn, pc: u32) -> Self {
        let bus = memory(pc, insn);
        let start = WRITABLE.map(|window| bus.view(window).expect("a window").to_vec());
        let arch = Set::Fpu.arch().clone();
        let arch = sim_arch_armv8m::__private::with_block_cap(arch, NonZeroUsize::MIN);
        Self {
            translator: Translator::new().expect("the translator builds"),
            core: Core::new(arch.expect("the block cap applies")),
            bus: TrackedBus::new(bus),
            start,
        }
    }

    /// The run from `base` with `varied` at `v`.
    fn run(&mut self, base: &Armv8mState, varied: Varied, v: u32) -> Ran {
        let mut state = *base;
        varied.replace(&mut state, v);
        let core = &mut self.core;
        *core.arch_mut().state_mut() = state;
        for (window, bytes) in WRITABLE.iter().zip(&self.start) {
            let view = self.bus.bus_mut().view_mut(*window);
            view.expect("a window").copy_from_slice(bytes);
        }
        let hz = Freq::from_hz(160_000_000).expect("160 MHz is a frequency");
        let budget = Budget {
            clock: CoreClock::new(Clock::new(hz, Instant::from_ps(0))),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(1),
        };
        self.translator.run(core, &mut self.bus, budget);
        let mut after = *core.arch().state();
        assert_eq!((after.ipsr, after.pc), (0, base.pc + 4), "it completes");
        let last = varied.replace(&mut after, 0);
        let bytes = WRITABLE.map(|window| self.bus.bus().view(window).expect("a window").to_vec());
        ((after, bytes), (last, v))
    }

    /// Whether a change of `varied` alone changes the run from `base`, unless each run leaves it as it was.
    fn reads(&mut self, base: &Armv8mState, varied: Varied) -> bool {
        let values = varied.values(base).into_iter();
        let runs: Vec<Ran> = values.map(|v| self.run(base, varied, v)).collect();
        let differ = |a: &Ran, b: &Ran| {
            let kept = a.1.0 == a.1.1 && b.1.0 == b.1.1;
            a.0 != b.0 || !kept && a.1.0 != b.1.0
        };
        let each = runs.iter().enumerate();
        each.into_iter()
            .any(|(k, a)| runs[k + 1..].iter().any(|b| differ(a, b)))
    }
}

/// The S registers and the state that the words of the encoding named `name` declare are those the runs show: none of a
/// word shows undeclared, and each of the state, and each field's S register, that some word declares shows in some.
pub(super) fn the_declared_reads_are_the_translators(name: &str) {
    let encoded = Encoded::new(name);
    let mut rng = Rng::new(hash(name));
    let mut words = Vec::new();
    for _ in 0..4000 {
        let pc = layout::CODE + 0x2000 + 4 * rng.below(0x1000);
        words.extend(encoded.draw(&mut rng, pc).map(|insn| (insn, pc)));
        if words.len() == WORDS {
            break;
        }
    }
    assert!(!words.is_empty(), "{name}: no word executes");
    let (mut declared, mut shown) = (Vec::new(), Vec::new());
    for (insn, pc) in words {
        let facts = encoding(encoded.at).facts(insn.word()).expect("facts");
        let registers = encoded.registers(insn.word());
        let named = registers.iter().copied();
        let all = named.chain((0..32).filter(|n| facts.singles >> n & 1 == 1));
        let mut all: Vec<u32> = all.collect();
        all.sort_unstable();
        all.dedup();
        // A list's first registers and its last stand for the rest.
        all.retain(|&n| at_an_end(facts.singles, n) || registers.contains(&n));
        let varied: Vec<Varied> = all.into_iter().map(Varied::Single).chain(STATE).collect();
        let mut runs = Runs::new(insn, pc);
        let states = facts.access.map_or(STATES, |_| STATES_OF_AN_ACCESS);
        for k in 0..states {
            let base = encoded.state(&mut rng, (insn, pc), k);
            for &v in &varied {
                let key = key(v, &registers);
                let known = v.declared(&facts);
                // A declared read is to show once: its further runs could tell nothing.
                let settled = known && key.is_none_or(|k| shown.contains(&k));
                let read = !settled && runs.reads(&base, v);
                assert!(!read || known, "{insn}: reads {v:?}, undeclared");
                declared.extend(key.filter(|_| known));
                shown.extend(key.filter(|_| read));
            }
        }
    }
    let never = declared.iter().find(|k| !shown.contains(k));
    assert_eq!(never, None, "{name}: declared, never read");
}

/// Whether S`n` is at an end of the registers `singles`.
const fn at_an_end(singles: u32, n: u32) -> bool {
    n == singles.trailing_zeros() || n + 1 == singles.bit_width()
}

/// What of the encoding is to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    State(Varied),
    /// The S register of the FP field of this number.
    Field(usize),
}

/// What of the encoding `varied` is: the state, or the field of `registers` that alone names the S register, if one does.
fn key(varied: Varied, registers: &[u32]) -> Option<Key> {
    let Varied::Single(n) = varied else {
        return Some(Key::State(varied));
    };
    let mut fields = (0..registers.len()).filter(|&k| registers[k] == n);
    let first = fields.next()?;
    fields.next().is_none().then_some(Key::Field(first))
}

/// The list names each encoding of the FPU's tables once, in their order.
#[test]
fn each_encoding_of_the_fpu_has_its_test() {
    let all: Vec<String> = Set::Fpu
        .instructions()
        .flat_map(|i| {
            let encodings = entry(i).encodings().iter();
            encodings.map(move |e| format!("{} {}", entry(i).name(), e.name()))
        })
        .collect();
    assert_eq!(ENCODINGS, all);
}

/// The check `check` of the encoding `name`.
fn check(name: &str, check: fn(&str)) {
    check(name);
}

sim_test_support::test_each!(check; const ENCODINGS: &[&str] = [
    vldr_t1 = "VLDR T1",
    vldr_t2 = "VLDR T2",
    vstr_t1 = "VSTR T1",
    vstr_t2 = "VSTR T2",
    vldm_t1 = "VLDM T1",
    vldm_t2 = "VLDM T2",
    vstm_t1 = "VSTM T1",
    vstm_t2 = "VSTM T2",
    vmov_between_general_purpose_register_and_single_precision_register_t1 = "VMOV (between general-purpose register and single-precision register) T1",
    vmov_between_general_purpose_register_and_single_precision_register_t2 = "VMOV (between general-purpose register and single-precision register) T2",
    vmov_between_two_general_purpose_registers_and_two_single_precision_registers_t1 = "VMOV (between two general-purpose registers and two single-precision registers) T1",
    vmov_between_two_general_purpose_registers_and_two_single_precision_registers_t2 = "VMOV (between two general-purpose registers and two single-precision registers) T2",
    vmov_immediate_t2 = "VMOV (immediate) T2",
    vmov_register_t2 = "VMOV (register) T2",
    vabs_t2 = "VABS T2",
    vneg_t2 = "VNEG T2",
    vsel_t1 = "VSEL T1",
    vmrs_t1 = "VMRS T1",
    vmsr_t1 = "VMSR T1",
    vadd_t2 = "VADD T2",
    vsub_t2 = "VSUB T2",
    vmul_t2 = "VMUL T2",
    vnmul_t2 = "VNMUL T2",
    vdiv_t1 = "VDIV T1",
    vmaxnm_t2 = "VMAXNM T2",
    vminnm_t2 = "VMINNM T2",
    vmla_t2 = "VMLA T2",
    vmls_t2 = "VMLS T2",
    vnmla_t1 = "VNMLA T1",
    vnmls_t1 = "VNMLS T1",
    vfma_t2 = "VFMA T2",
    vfms_t2 = "VFMS T2",
    vfnma_t1 = "VFNMA T1",
    vfnms_t1 = "VFNMS T1",
    vsqrt_t1 = "VSQRT T1",
    vrintr_t1 = "VRINTR T1",
    vrintx_t1 = "VRINTX T1",
    vrintz_t1 = "VRINTZ T1",
    vrinta_t1 = "VRINTA T1",
    vrintn_t1 = "VRINTN T1",
    vrintp_t1 = "VRINTP T1",
    vrintm_t1 = "VRINTM T1",
    vcvta_t1 = "VCVTA T1",
    vcvtn_t1 = "VCVTN T1",
    vcvtp_t1 = "VCVTP T1",
    vcvtm_t1 = "VCVTM T1",
    vcvt_floating_point_to_integer_t1 = "VCVT (floating-point to integer) T1",
    vcvtr_t1 = "VCVTR T1",
    vcvt_integer_to_floating_point_t1 = "VCVT (integer to floating-point) T1",
    vcvt_between_floating_point_and_fixed_point_t1 = "VCVT (between floating-point and fixed-point) T1",
    vcvtb_t1 = "VCVTB T1",
    vcvtt_t1 = "VCVTT T1",
    vcmp_t1 = "VCMP T1",
    vcmp_t2 = "VCMP T2",
    vcmpe_t1 = "VCMPE T1",
    vcmpe_t2 = "VCMPE T2",
]; [
    the_declared_reads_are_the_translators = super::the_declared_reads_are_the_translators,
]);
