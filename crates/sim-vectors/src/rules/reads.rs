//! The registers each rule says its encoding reads as values ([`Rule::operands`]), against the translator's runs: a
//! register field is read where a change of its register's value alone changes the run's end, its state, or its memory.
//! A base, an index, and a target hold addresses, which the plan gives their roles, so they are left out.

use core::num::NonZeroUsize;

use sim::memory::{Access, AddressSpace, AddressSpaceBuilder};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};

use super::*;
use crate::cases::Class;
use crate::cases::{Position, allowed, found};
use crate::format::Insn;
use crate::format::layout;
use crate::plan::values::levels;
use crate::rng::{Rng, hash};

/// The rows of a plan whose runs test a rule.
const ROWS: usize = 12;

/// The values a register takes in turn.
const VALUES: [u32; 3] = [0, 0xFFFF_FFFF, 0x1234_5679];

/// The oracles' memory: the code, data, and stack windows, zero but for the instruction; the runs' states have no
/// blocks.
fn memory(state: &State, insn: Insn) -> AddressSpace {
    let windows = [
        (layout::CODE, layout::CODE_SIZE, Access::ReadOnly),
        (layout::DATA, layout::DATA_SIZE, Access::ReadWrite),
        (layout::STACK, layout::STACK_SIZE, Access::ReadWrite),
    ];
    let mut builder = AddressSpaceBuilder::new();
    for (base, size, access) in windows {
        builder
            .region(base, access, vec![0; size as usize])
            .unwrap();
    }
    builder.write(state.regs[15], &insn.bytes()).unwrap();
    builder.build()
}

/// The translator's state of `state`, the monitor set; the runs' states select MSP (CONTROL 0), so the other stack
/// pointer is PSP.
fn core_state(state: &State) -> Armv8mState {
    let bit = |n: u32| state.xpsr >> n & 1;
    let mut s = Armv8mState {
        sp: state.regs[13],
        lr: state.regs[14],
        pc: state.regs[15],
        n: bit(31),
        z: bit(30),
        c: bit(29),
        v: bit(28),
        q: bit(27),
        t: 1,
        ge: state.xpsr >> 16 & 0xF,
        itstate: (state.xpsr >> 25 & 3) | (state.xpsr >> 10 & 0x3F) << 2,
        other_sp: state.psp,
        primask: state.primask,
        faultmask: state.faultmask,
        basepri: state.basepri,
        control: state.control,
        exclusive: 1,
        event: 1,
        ..Armv8mState::default()
    };
    s.r.copy_from_slice(&state.regs[..13]);
    s
}

/// One instruction's runs on a translator of its own.
struct Runs {
    translator: Translator<Armv8m>,
    isa: Armv8m,
}

impl Runs {
    fn new() -> Self {
        let isa = Armv8m::new(
            Armv8mConfig {
                priority_bits: PriorityBits::Four,
                dsp: true,
            },
            |_| Cycles1::ONE,
        )
        .unwrap();
        Self {
            translator: Translator::new().unwrap(),
            isa: sim_isa_armv8m::__private::with_block_cap(isa, NonZeroUsize::MIN).unwrap(),
        }
    }

    /// The end, the state, and the memory of `insn` from `state`.
    fn run(&mut self, state: &State, insn: Insn) -> (RunEnd, Armv8mState, AddressSpace) {
        let mut core = Core {
            isa: self.isa.clone(),
            state: core_state(state),
            address_space: memory(state, insn),
            budget: CycleBudget::new(CycleAt::new(1)),
        };
        let end = self.translator.run(&mut core);
        (end, core.state, core.address_space)
    }
}

/// A run's end, state without the register `n`, and memory, then the register's last value and its first, `v`.
type Ran = ((RunEnd, Armv8mState, AddressSpace), (u32, u32));

/// The run `ran` from the value `v` of the register `n`, the register apart.
fn untouched(ran: (RunEnd, Armv8mState, AddressSpace), n: usize, v: u32) -> Ran {
    let (end, mut state, memory) = ran;
    let slot = if n == 14 {
        &mut state.lr
    } else {
        &mut state.r[n]
    };
    let last = std::mem::take(slot);
    ((end, state, memory), (last, v))
}

/// Whether two runs from other values of one register differ: in the rest, or in the register, unless both left it
/// with the value it started with (untouched) or both wrote the same.
fn differ((rest, (last, first)): &Ran, (other, (other_last, other_first)): &Ran) -> bool {
    let kept = last == first && other_last == other_first;
    rest != other || !kept && last != other_last
}

/// The register fields of `rule` a run can test: of 3 or 4 bits, no role, not the copy of another (CLZ's `kkkk`).
fn testable(rule: &Rule) -> Vec<char> {
    let r = &rule.roles;
    rule.fields()
        .iter()
        .filter(|(c, kind, bits)| *kind == Kind::Reg && bits.len() >= 3 && *c != 'k')
        .map(|f| f.0)
        .filter(|c| ![r.base, r.index, r.target].contains(&Some(*c)))
        .collect()
}

/// The draws of a word before an encoding has none to test.
const DRAWS: usize = 4000;

/// A word of `rule`'s pattern, its fields in random classes, its registers distinct ones of R0 to R12 and LR (a copy of
/// Rm, `k`, Rm's), if the tables find the encoding `e` of `class` for it and the rules let it stand outside an IT block.
fn word(rng: &mut Rng, (class, e): (Class, usize), rule: &Rule) -> Option<Insn> {
    let (width, _, mut word) = fixed(rule.pattern);
    let (mut used, mut rm) = (Vec::new(), 0);
    for (c, kind, bits) in rule.fields() {
        let v = match kind {
            _ if c == 'k' && rule.pattern.contains('m') => rm,
            Kind::Reg if bits.len() >= 3 => {
                let r = rng.below(if bits.len() == 3 { 8 } else { 15 });
                let r = if r == 13 { 14 } else { r };
                (!used.contains(&r)).then_some(r)?
            }
            _ => {
                let class =
                    rng.below(u32::try_from(kind.classes(bits.len())).unwrap_or(1)) as usize;
                levels(kind, bits.len())[class].0
            }
        };
        rm = if c == 'm' { v } else { rm };
        if kind == Kind::Reg && bits.len() >= 3 && c != 'k' {
            used.push(v);
        }
        word |= bits.deposit(v);
    }
    let insn = Insn::from_word(word, width == 32);
    let this = found(insn).map(|(i, e)| (Class::Described(i), e)) == Some((class, e));
    (this && allowed(rule, rule.fields_of(word), Position::Outside)).then_some(insn)
}

/// A state for `insn` of `rule`: random registers, a base in the data window, a small index, a target in the code
/// window, the pc a word of the code window, R13 the main stack pointer.
fn state(rng: &mut Rng, rule: &Rule, insn: Insn) -> State {
    let f = rule.fields_of(insn.word());
    let mut regs = [0; 16];
    for r in &mut regs {
        *r = rng.next_u32();
    }
    let roles = &rule.roles;
    let plain = |c: Option<char>| c.map(|c| f.get(c) as usize).filter(|&n| n < 13 || n == 14);
    if let Some(n) = plain(roles.base) {
        regs[n] = layout::DATA + 0x1000 + (rng.below(0x1000) & !3);
    }
    if let Some(n) = plain(roles.index) {
        regs[n] = 4;
    }
    if let Some(n) = plain(roles.target) {
        regs[n] = (layout::CODE + 2 * rng.below(layout::CODE_SIZE / 2)) | 1;
    }
    let sp = layout::STACK + 0x800;
    regs[13] = sp;
    regs[15] = layout::CODE + 0x2000 + 4 * rng.below(0x1000);
    if let Some(fix) = roles.fix {
        fix(f, &mut regs);
    }
    State {
        regs,
        xpsr: rng.next_u32() & 0xF80F_0000 | crate::format::XPSR_T,
        msp: sp,
        psp: sp - 0x200,
        primask: 0,
        faultmask: 0,
        basepri: 0,
        control: 0,
        mem: Vec::new(),
        exclusive: None,
    }
}

/// The letters the translator's runs of [`ROWS`] words of `rule`, the encoding `e` of `class`, show read, and those
/// tested.
fn read_by_runs(class: Class, e: usize, rule: &Rule) -> (Vec<char>, Vec<char>) {
    let mut rng = Rng::new(hash(&format!("{} {}", rule.instruction, rule.encoding)));
    let letters = testable(rule);
    let (mut read, mut tested) = (Vec::new(), Vec::new());
    let words: Vec<Insn> = (0..DRAWS)
        .filter_map(|_| word(&mut rng, (class, e), rule))
        .take(ROWS)
        .collect();
    for insn in words {
        let base = state(&mut rng, rule, insn);
        let f = rule.fields_of(insn.word());
        let mut runs = Runs::new();
        for &c in &letters {
            let n = f.get(c) as usize;
            let outcomes: Vec<_> = VALUES
                .iter()
                .map(|&v| {
                    let mut s = base.clone();
                    s.regs[n] = v;
                    untouched(runs.run(&s, insn), n, v)
                })
                .collect();
            tested.push(c);
            if outcomes.windows(2).any(|w| differ(&w[0], &w[1])) {
                read.push(c);
            }
        }
    }
    read.sort_unstable();
    read.dedup();
    tested.sort_unstable();
    tested.dedup();
    (read, tested)
}

/// The rules of the encodings of the instruction named `instruction` against the translator: fails with each letter the
/// runs and the list disagree on, by encoding.
fn check(instruction: &str) {
    let class = Class::all()
        .into_iter()
        .find(|c| c.name() == instruction)
        .unwrap();
    let mut wrong = Vec::new();
    for e in 0..class.encodings().len() {
        let rule = class.rule(e).unwrap();
        let (read, tested) = read_by_runs(class, e, rule);
        let mut listed: Vec<char> = rule
            .operands()
            .into_iter()
            .filter(|c| tested.contains(c))
            .collect();
        listed.sort_unstable();
        let untested: Vec<char> = rule
            .operands()
            .into_iter()
            .filter(|c| !tested.contains(c))
            .collect();
        let name = format!("{} {}", rule.instruction, rule.encoding);
        let reads = format!("{name}: the runs read {read:?}, the rule lists {listed:?}");
        wrong.extend((read != listed).then_some(reads));
        let untested_message = format!("{name}: {untested:?} untested");
        wrong.extend((!untested.is_empty()).then_some(untested_message));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The list names each described instruction once, in the tables' order.
#[test]
fn each_instruction_has_its_test() {
    let described: Vec<&str> = Class::all()
        .into_iter()
        .filter(|c| matches!(c, Class::Described(_)))
        .map(Class::name)
        .collect();
    assert_eq!(INSTRUCTIONS, described);
}

/// The register fields each rule's operands name are those the translator reads.
fn operands(instruction: &str, rule: fn(&str)) {
    rule(instruction);
}

sim_test_support::test_each!(operands; const INSTRUCTIONS: &[&str] = [
    add_immediate = "ADD (immediate)",
    add_sp_plus_immediate = "ADD (SP plus immediate)",
    add_register = "ADD (register)",
    cmn_immediate = "CMN (immediate)",
    cmp_immediate = "CMP (immediate)",
    mov_immediate = "MOV (immediate)",
    mov_register = "MOV (register)",
    mul = "MUL",
    and_immediate = "AND (immediate)",
    and_register = "AND (register)",
    bic_immediate = "BIC (immediate)",
    bic_register = "BIC (register)",
    orr_immediate = "ORR (immediate)",
    orr_register = "ORR (register)",
    orn_immediate = "ORN (immediate)",
    orn_register = "ORN (register)",
    eor_immediate = "EOR (immediate)",
    eor_register = "EOR (register)",
    mvn_immediate = "MVN (immediate)",
    mvn_register = "MVN (register)",
    tst_immediate = "TST (immediate)",
    tst_register = "TST (register)",
    teq_immediate = "TEQ (immediate)",
    teq_register = "TEQ (register)",
    adc_immediate = "ADC (immediate)",
    adc_register = "ADC (register)",
    sbc_immediate = "SBC (immediate)",
    sbc_register = "SBC (register)",
    sub_immediate = "SUB (immediate)",
    sub_register = "SUB (register)",
    rsb_immediate = "RSB (immediate)",
    rsb_register = "RSB (register)",
    cmp_register = "CMP (register)",
    cmn_register = "CMN (register)",
    add_sp_plus_register = "ADD (SP plus register)",
    sub_sp_minus_immediate = "SUB (SP minus immediate)",
    sub_sp_minus_register = "SUB (SP minus register)",
    adr = "ADR",
    movt = "MOVT",
    mov_movs_register_shifted_register = "MOV, MOVS (register-shifted register)",
    mla = "MLA",
    mls = "MLS",
    umull = "UMULL",
    umlal = "UMLAL",
    smull = "SMULL",
    smlal = "SMLAL",
    udiv = "UDIV",
    sdiv = "SDIV",
    clz = "CLZ",
    rbit = "RBIT",
    rev = "REV",
    rev16 = "REV16",
    revsh = "REVSH",
    ubfx = "UBFX",
    sbfx = "SBFX",
    bfi = "BFI",
    bfc = "BFC",
    uxtb = "UXTB",
    uxth = "UXTH",
    sxtb = "SXTB",
    sxth = "SXTH",
    smulbb_smulbt_smultb_smultt = "SMULBB, SMULBT, SMULTB, SMULTT",
    smlabb_smlabt_smlatb_smlatt = "SMLABB, SMLABT, SMLATB, SMLATT",
    uxtab = "UXTAB",
    uxtah = "UXTAH",
    sxtab = "SXTAB",
    sxtah = "SXTAH",
    smulwb_smulwt = "SMULWB, SMULWT",
    smlawb_smlawt = "SMLAWB, SMLAWT",
    smuad_smuadx = "SMUAD, SMUADX",
    smusd_smusdx = "SMUSD, SMUSDX",
    smlad_smladx = "SMLAD, SMLADX",
    smlsd_smlsdx = "SMLSD, SMLSDX",
    smmul_smmulr = "SMMUL, SMMULR",
    smmla_smmlar = "SMMLA, SMMLAR",
    smmls_smmlsr = "SMMLS, SMMLSR",
    smlalbb_smlalbt_smlaltb_smlaltt = "SMLALBB, SMLALBT, SMLALTB, SMLALTT",
    smlald_smlaldx = "SMLALD, SMLALDX",
    smlsld_smlsldx = "SMLSLD, SMLSLDX",
    umaal = "UMAAL",
    usad8 = "USAD8",
    usada8 = "USADA8",
    ssat16 = "SSAT16",
    usat16 = "USAT16",
    qadd = "QADD",
    qsub = "QSUB",
    qdadd = "QDADD",
    qdsub = "QDSUB",
    sadd8 = "SADD8",
    sadd16 = "SADD16",
    ssub8 = "SSUB8",
    ssub16 = "SSUB16",
    sasx = "SASX",
    ssax = "SSAX",
    qadd8 = "QADD8",
    qadd16 = "QADD16",
    qsub8 = "QSUB8",
    qsub16 = "QSUB16",
    qasx = "QASX",
    qsax = "QSAX",
    shadd8 = "SHADD8",
    shadd16 = "SHADD16",
    shsub8 = "SHSUB8",
    shsub16 = "SHSUB16",
    shasx = "SHASX",
    shsax = "SHSAX",
    uadd8 = "UADD8",
    uadd16 = "UADD16",
    usub8 = "USUB8",
    usub16 = "USUB16",
    uasx = "UASX",
    usax = "USAX",
    uqadd8 = "UQADD8",
    uqadd16 = "UQADD16",
    uqsub8 = "UQSUB8",
    uqsub16 = "UQSUB16",
    uqasx = "UQASX",
    uqsax = "UQSAX",
    uhadd8 = "UHADD8",
    uhadd16 = "UHADD16",
    uhsub8 = "UHSUB8",
    uhsub16 = "UHSUB16",
    uhasx = "UHASX",
    uhsax = "UHSAX",
    sel = "SEL",
    pkhbt_pkhtb = "PKHBT, PKHTB",
    sxtb16 = "SXTB16",
    uxtb16 = "UXTB16",
    sxtab16 = "SXTAB16",
    uxtab16 = "UXTAB16",
    ssat = "SSAT",
    usat = "USAT",
    ldrex = "LDREX",
    ldrexb = "LDREXB",
    ldrexh = "LDREXH",
    strex = "STREX",
    strexb = "STREXB",
    strexh = "STREXH",
    clrex = "CLREX",
    lda = "LDA",
    ldab = "LDAB",
    ldah = "LDAH",
    stl = "STL",
    stlb = "STLB",
    stlh = "STLH",
    ldaex = "LDAEX",
    ldaexb = "LDAEXB",
    ldaexh = "LDAEXH",
    stlex = "STLEX",
    stlexb = "STLEXB",
    stlexh = "STLEXH",
    ldrt = "LDRT",
    strt = "STRT",
    ldrbt = "LDRBT",
    strbt = "STRBT",
    ldrht = "LDRHT",
    strht = "STRHT",
    ldrsbt = "LDRSBT",
    ldrsht = "LDRSHT",
    pld_literal = "PLD (literal)",
    pld_pldw_immediate = "PLD, PLDW (immediate)",
    pld_pldw_register = "PLD, PLDW (register)",
    pli_immediate_literal = "PLI (immediate, literal)",
    pli_register = "PLI (register)",
    reserved_hint = "Reserved hint",
    mrs = "MRS",
    msr_register = "MSR (register)",
    cps = "CPS",
    dmb = "DMB",
    dsb = "DSB",
    isb = "ISB",
    csdb = "CSDB",
    ssbb = "SSBB",
    pssbb = "PSSBB",
    svc = "SVC",
    yield_hint = "YIELD",
    sev = "SEV",
    wfe = "WFE",
    wfi = "WFI",
    nocp = "NOCP",
    ldr_immediate = "LDR (immediate)",
    ldr_literal = "LDR (literal)",
    ldr_register = "LDR (register)",
    ldrb_immediate = "LDRB (immediate)",
    ldrb_literal = "LDRB (literal)",
    ldrb_register = "LDRB (register)",
    ldrh_immediate = "LDRH (immediate)",
    ldrh_literal = "LDRH (literal)",
    ldrh_register = "LDRH (register)",
    ldrsb_immediate = "LDRSB (immediate)",
    ldrsb_literal = "LDRSB (literal)",
    ldrsb_register = "LDRSB (register)",
    ldrsh_immediate = "LDRSH (immediate)",
    ldrsh_literal = "LDRSH (literal)",
    ldrsh_register = "LDRSH (register)",
    str_immediate = "STR (immediate)",
    str_register = "STR (register)",
    strb_immediate = "STRB (immediate)",
    strb_register = "STRB (register)",
    strh_immediate = "STRH (immediate)",
    strh_register = "STRH (register)",
    ldrd_immediate = "LDRD (immediate)",
    ldrd_literal = "LDRD (literal)",
    strd_immediate = "STRD (immediate)",
    ldm_ldmia_ldmfd = "LDM, LDMIA, LDMFD",
    ldmdb_ldmea = "LDMDB, LDMEA",
    stm_stmia_stmea = "STM, STMIA, STMEA",
    stmdb_stmfd = "STMDB, STMFD",
    b = "B",
    bl = "BL",
    bx_bxns = "BX, BXNS",
    it = "IT",
    blx_blxns = "BLX, BLXNS",
    cbnz_cbz = "CBNZ, CBZ",
    tbb_tbh = "TBB, TBH",
    nop = "NOP",
    bkpt = "BKPT",
    udf = "UDF",
]; [the_operands_are_the_registers_the_translator_reads = crate::rules::reads::check]);

/// The default list: n, m, a, and s; a mark adds what DDI0553 reads besides; a role is no value.
#[test]
fn the_operands_default_to_n_m_a_and_s_and_a_mark_adds() {
    let operands = |i: &str, e: &str| rule(i, e).unwrap().operands();
    assert_eq!(operands("MLA", "T1"), ['n', 'a', 'm']);
    assert_eq!(operands("UMULL", "T1"), ['n', 'm']);
    assert_eq!(operands("UMLAL", "T1"), ['n', 'l', 'h', 'm']);
    assert_eq!(operands("MOVT", "T1"), ['d']);
    assert_eq!(operands("STR (immediate)", "T4"), ['t']);
    assert_eq!(operands("LDR (register)", "T2"), Vec::<char>::new());
    assert_eq!(operands("BX, BXNS", "T1"), Vec::<char>::new());
    assert_eq!(operands("CPS", "T1"), Vec::<char>::new());
}
