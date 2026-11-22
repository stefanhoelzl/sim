//! Vector generator: random instances of a class's encodings with edge-biased operand state, run on all
//! oracles; agreeing results become vectors, disagreements are shrunk and recorded.
//!
//! Memory: a candidate first runs on the first oracle (which must trace accesses) with large random
//! "probe" windows around PC, the data area and SP. The bytes it touched (widened to aligned words) become
//! the vector's memory blocks; all oracles then run on that reduced snapshot, so the stored vector is
//! exactly what was compared.

use std::collections::BTreeMap;

use super::classes::Class;
use super::encoding::{Encoding, Fields, FpMode, ItMode, Setup};
use super::oracle::{Access, InstrOracle, OracleError, layout};
use super::rng::Rng;
use super::state::{
    CpuSnapshot, Exception, Exclusive, FixedContext, FpState, MemBlock, Outcome, XPSR_GE,
    XPSR_NZCV, XPSR_Q, XPSR_T, it_to_xpsr,
};
use super::vector::{Disagreement, FORMAT, Vector, VectorFile, format_of, insn_hex};

/// Architecture profile of the generated vectors.
pub const ISA: &str = "armv8m.main+dsp";

/// Generator settings.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GenConfig {
    /// Number of agreeing vectors wanted.
    pub count: usize,
    /// Seed (mixed with the class name).
    pub seed: u64,
    /// Disagreements recorded (shrunk and written out) per encoding; further ones are only counted.
    pub records_per_encoding: usize,
}

/// What a generator run produced.
#[derive(Debug)]
pub(crate) struct GenResult {
    /// The agreeing vectors.
    pub file: VectorFile,
    /// Recorded (shrunk) disagreements.
    pub disagreements: Vec<Disagreement>,
    /// Number of disagreeing candidates per encoding (recorded or not).
    pub disagreement_counts: BTreeMap<String, usize>,
    /// Candidates tried.
    pub attempts: usize,
    /// Candidates dropped because they accessed memory outside the probe windows.
    pub rejected: usize,
}

impl GenResult {
    /// No vectors yet: the file header for `class` and `seed` on `oracles`.
    fn empty(class: &Class, seed: u64, oracles: &[Box<dyn InstrOracle>]) -> Self {
        Self {
            file: VectorFile {
                format: FORMAT,
                class: class.name.into(),
                isa: ISA.into(),
                seed,
                oracles: oracles.iter().map(|o| o.name().to_string()).collect(),
                tests: Vec::new(),
            },
            disagreements: Vec::new(),
            disagreement_counts: BTreeMap::new(),
            attempts: 0,
            rejected: 0,
        }
    }

    /// Stores a vector the oracles agree on. The file lists the oracles that took part in every vector.
    fn accept(
        &mut self,
        enc: &Encoding,
        insn: &[u8],
        initial: CpuSnapshot,
        mut outcomes: Vec<(String, Outcome)>,
    ) {
        let index = self.file.tests.len();
        self.file
            .oracles
            .retain(|name| outcomes.iter().any(|(took_part, _)| took_part == name));
        self.file.tests.push(Vector {
            name: format!(
                "{}/{index:04} {} {}",
                self.file.class,
                enc.name,
                insn_hex(insn)
            ),
            encoding: enc.name.into(),
            insn: insn_hex(insn),
            initial,
            outcome: outcomes.swap_remove(0).1,
        });
    }
}

/// Generates vectors for `class`. `oracles[0]` must trace memory accesses ([`InstrOracle::accesses`]).
///
/// # Errors
/// Oracle failures, or if the first oracle cannot trace accesses.
pub(crate) fn generate(
    class: &Class,
    cfg: &GenConfig,
    oracles: &mut [Box<dyn InstrOracle>],
) -> Result<GenResult, OracleError> {
    let mut rng = Rng::new(cfg.seed ^ name_hash(class.name));
    let mut result = GenResult::empty(class, cfg.seed, oracles);
    let max_attempts = cfg.count * 20 + 100;
    while result.file.tests.len() < cfg.count && result.attempts < max_attempts {
        result.attempts += 1;
        let enc = &rng.pick(class.encodings);
        let Some(fields) = enc.sample(&mut rng) else {
            continue;
        };
        let insn = fields.bytes();
        let Some(snapshot) = prepare(&mut rng, enc, &fields, &insn, oracles)? else {
            result.rejected += 1;
            continue;
        };
        let outcomes = run_all(oracles, &snapshot, &insn)?;
        let Some((_, first)) = outcomes.first() else {
            // no oracle supports the snapshot
            result.rejected += 1;
            continue;
        };
        if agree(&outcomes) && platform_fault(first) {
            result.rejected += 1;
            continue;
        }
        if agree(&outcomes) {
            result.accept(enc, &insn, snapshot, outcomes);
            continue;
        }
        let seen = result
            .disagreement_counts
            .entry(enc.name.to_string())
            .or_insert(0);
        *seen += 1;
        if *seen <= cfg.records_per_encoding {
            let shrunk = shrink(&snapshot, &insn, enc, &fields, oracles)?;
            let outcomes = run_all(oracles, &shrunk, &insn)?;
            result.disagreements.push(Disagreement {
                id: format!(
                    "{}-s{}-{}-{}",
                    class.name,
                    cfg.seed,
                    enc.name.replace('/', "_"),
                    *seen
                ),
                class: class.name.into(),
                encoding: enc.name.into(),
                insn: insn_hex(&insn),
                initial: shrunk,
                outcomes: outcomes.into_iter().collect(),
            });
        }
    }
    result.file.format = format_of(&result.file.tests);
    Ok(result)
}

fn name_hash(name: &str) -> u64 {
    name.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// Builds the random state, probes its memory accesses and returns the reduced snapshot, or `None` if the
/// instruction touched memory outside the probe windows.
fn prepare(
    rng: &mut Rng,
    enc: &Encoding,
    fields: &Fields,
    insn: &[u8],
    oracles: &mut [Box<dyn InstrOracle>],
) -> Result<Option<CpuSnapshot>, OracleError> {
    let state = random_state(rng, enc, fields);
    let windows = probe_windows(rng, &state, insn);
    let probe = CpuSnapshot {
        mem: windows.clone(),
        ..state.clone()
    };
    let first = first_oracle(oracles)?;
    first.step(&probe, insn)?;
    let accesses = first
        .accesses()
        .ok_or_else(|| OracleError::Engine(format!("{} cannot trace accesses", first.name())))?;
    Ok(reduce(&windows, accesses).map(|mem| CpuSnapshot { mem, ..state }))
}

fn first_oracle(
    oracles: &mut [Box<dyn InstrOracle>],
) -> Result<&mut Box<dyn InstrOracle>, OracleError> {
    oracles
        .first_mut()
        .ok_or_else(|| OracleError::Engine("no oracle".into()))
}

/// Oracle limits (the vector filter): the monitor always gets the store's own address and size. QEMU and Unicorn
/// track the exact address and size of the load-exclusive, so a store to another address or of another size fails
/// there (observed: `ldst_exclusive` seed 2 with a random monitor size, 1 of 3 stores), while the M33 monitor's
/// reservation granule is the whole address space (100230 r1p0-08 §2.5 p.26; DDI0553 rB.z §B9.1 "Exclusive access instructions" (ERG)
/// allows an IMPLEMENTATION DEFINED granule), so such a vector would encode the oracles' limit, not the core.
/// Exclusives to the PPB bypass the monitor (100230 §C.9 p.125) and are not generated: Unicorn maps only the RAM
/// window, so it has no PPB. The front-end's own unit tests cover both (`exclusives`, `ppb_exclusives_bypass_the_monitor`).
///
/// The exclusive monitor a vector starts with: for a store-exclusive, usually set for the store's address; for an
/// encoding that only clears or ignores it, sometimes set for any data address.
fn monitor_state(rng: &mut Rng, setup: &Setup, f: &Fields, regs: &[u32; 16]) -> Option<Exclusive> {
    let n = usize::try_from(f.get('n')).unwrap_or(15);
    setup
        .excl_store
        .filter(|_| rng.chance(70))
        .and_then(|size| {
            let offset = setup.excl_imm.map_or(0, |c| f.get(c) * 4);
            let addr = regs[n].wrapping_add(offset);
            (n < 13 && addr.is_multiple_of(u32::from(size))).then_some(Exclusive { addr, size })
        })
        .or_else(|| {
            setup.excl_anywhere.then_some(())?;
            rng.chance(70).then_some(())?;
            let size = rng.pick(&[1u8, 2, 4]);
            let addr = (layout::DATA + rng.below(layout::DATA_SIZE)) & !(u32::from(size) - 1);
            Some(Exclusive { addr, size })
        })
}

fn random_state(rng: &mut Rng, enc: &Encoding, f: &Fields) -> CpuSnapshot {
    let mut regs = [0u32; 16];
    for r in regs.iter_mut().take(15) {
        *r = rng.operand();
    }
    regs[13] = layout::STACK + 0x600 + 4 * rng.below(0x100);
    regs[15] = layout::CODE + 0x2000 + 2 * rng.below((layout::CODE_SIZE - 0x4000) / 2);
    let setup = enc.setup;
    let reg = |c: char| usize::try_from(f.get(c)).unwrap_or(15);
    if let Some(c) = setup.index {
        regs[reg(c)] = rng
            .pick(&SMALL_INDEX)
            .wrapping_add(rng.below(2) * rng.below(64));
    }
    if let Some(c) = setup.base.filter(|c| !matches!(reg(*c), 13 | 15)) {
        let p = layout::DATA + 0x6000 + rng.below(0x4000);
        regs[reg(c)] = if rng.chance(90) { p & !3 } else { p };
    }
    if let Some(c) = setup.target.filter(|c| !matches!(reg(*c), 13 | 15)) {
        regs[reg(c)] =
            (layout::CODE + 2 * rng.below(layout::CODE_SIZE / 2)) | u32::from(rng.chance(90));
    }
    if let Some(c) = setup.aligned {
        regs[reg(c)] &= !3;
    }
    let it = match setup.it {
        ItMode::None => 0,
        ItMode::Any => (rng.below(14) << 4) | (1 + rng.below(15)),
        ItMode::Last => (rng.below(14) << 4) | 0b1000,
    };
    let it = u8::try_from(it).unwrap_or(0);
    let xpsr = (rng.next_u32() & (XPSR_NZCV | XPSR_Q | XPSR_GE)) | XPSR_T | it_to_xpsr(it);
    let exclusive = monitor_state(rng, &setup, f, &regs);
    let (fp, mut fixed) = fp_state(rng, setup.fp);
    if setup.stack_limit {
        fixed.get_or_insert_with(FixedContext::default).msplim = Some(stack_limit(rng, regs[13]));
    }
    CpuSnapshot {
        regs,
        xpsr,
        mem: Vec::new(),
        exclusive,
        fp,
        fixed,
    }
}

/// An `MSPLIM` (a multiple of 8) around `sp`: half the time within a few words, so that the checked value
/// often lands on or next to the limit, else within 256 bytes either way.
fn stack_limit(rng: &mut Rng, sp: u32) -> u32 {
    let delta = if rng.chance(50) {
        (i64::from(rng.below(9)) - 4) * 8
    } else {
        i64::from(rng.below(0x200)) - 0x100
    };
    sp.wrapping_add_signed(i32::try_from(delta).unwrap_or(0)) & !7
}

/// The FP registers (edge-biased S0-S31, random FPSCR) and the context registers a vector of `mode` carries.
fn fp_state(rng: &mut Rng, mode: FpMode) -> (Option<FpState>, Option<FixedContext>) {
    let fixed = match mode {
        FpMode::Off => return (None, None),
        FpMode::Active => None,
        FpMode::NoAccess => Some(FixedContext {
            cpacr: Some(0),
            ..FixedContext::default()
        }),
        FpMode::Inactive => Some(FixedContext {
            fpdscr: Some(rng.fpdscr()),
            control_fpca: Some(false),
            ..FixedContext::default()
        }),
    };
    let mut s = [0; 32];
    for word in &mut s {
        *word = rng.fp_operand();
    }
    let fpscr = rng.fpscr();
    (Some(FpState { s, fpscr }), fixed)
}

const SMALL_INDEX: [u32; 16] = [
    0,
    1,
    2,
    3,
    4,
    7,
    8,
    16,
    31,
    32,
    0xFFFF_FFFF,
    0xFFFF_FFFE,
    0xFFFF_FFFC,
    0xFFFF_FFF8,
    0xFFFF_FFE0,
    5,
];

/// Random memory around PC (with the instruction in place), the data area and SP.
fn probe_windows(rng: &mut Rng, state: &CpuSnapshot, insn: &[u8]) -> Vec<MemBlock> {
    let pc = state.regs[15];
    let spans = [
        ((pc & !3) - 0x1010, 0x2030),
        (layout::DATA + layout::DATA_SIZE / 2 - 0x2400, 0x4800),
        ((state.regs[13] & !3) - 0x1100, 0x2200),
    ];
    let mut windows: Vec<MemBlock> = spans
        .iter()
        .map(|&(addr, len)| MemBlock {
            addr,
            data: (0..len / 4)
                .flat_map(|_| rng.operand().to_le_bytes())
                .collect(),
        })
        .collect();
    let at = usize::try_from(pc - windows[0].addr).unwrap_or(0);
    windows[0].data[at..at + insn.len()].copy_from_slice(insn);
    windows
}

/// Word-aligned blocks covering `accesses`, with contents from `windows`; `None` if an access is outside.
fn reduce(windows: &[MemBlock], accesses: &[Access]) -> Option<Vec<MemBlock>> {
    let mut ranges: Vec<(u64, u64)> = accesses
        .iter()
        .map(|a| {
            (
                u64::from(a.addr & !3),
                (u64::from(a.addr) + u64::from(a.size) + 3) & !3,
            )
        })
        .collect();
    ranges.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
        .into_iter()
        .map(|(start, end)| {
            let w = windows
                .iter()
                .find(|w| u64::from(w.addr) <= start && end <= w.end())?;
            // inside a window, so both offsets fit in usize and `start` in u32
            let from = usize::try_from(start - u64::from(w.addr)).unwrap_or(0);
            let to = usize::try_from(end - u64::from(w.addr)).unwrap_or(0);
            let addr = u32::try_from(start).unwrap_or(0);
            Some(MemBlock {
                addr,
                data: w.data[from..to].to_vec(),
            })
        })
        .collect()
}

/// Memory-system faults depend on the oracle platform's memory map, not on the instruction (L2 covers
/// them); such candidates are dropped.
fn platform_fault(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Exception(Exception::BusFault | Exception::MemManage | Exception::SecureFault)
    )
}

/// The outcome of each oracle that supports `snap` ([`InstrOracle::supports`]), with its name.
fn run_all(
    oracles: &mut [Box<dyn InstrOracle>],
    snap: &CpuSnapshot,
    insn: &[u8],
) -> Result<Vec<(String, Outcome)>, OracleError> {
    oracles
        .iter_mut()
        .filter(|o| o.supports(snap))
        .map(|o| Ok((o.name().to_string(), o.step(snap, insn)?)))
        .collect()
}

fn agree(outcomes: &[(String, Outcome)]) -> bool {
    outcomes.windows(2).all(|w| w[0].1 == w[1].1)
}

/// True if the oracles still disagree on `snap` and the tracing oracle stayed inside the memory blocks.
fn still_disagrees(
    oracles: &mut [Box<dyn InstrOracle>],
    snap: &CpuSnapshot,
    insn: &[u8],
) -> Result<bool, OracleError> {
    let outcomes = run_all(oracles, snap, insn)?;
    let inside = first_oracle(oracles)?.accesses().is_none_or(|acc| {
        acc.iter()
            .all(|a| snap.mem.iter().any(|b| b.contains(a.addr, a.size)))
    });
    Ok(inside && !agree(&outcomes))
}

/// Simplifies operand registers and flags while the disagreement persists. Registers that hold addresses
/// (SP, PC, base/index/target operands) are kept.
fn shrink(
    snap: &CpuSnapshot,
    insn: &[u8],
    enc: &Encoding,
    f: &Fields,
    oracles: &mut [Box<dyn InstrOracle>],
) -> Result<CpuSnapshot, OracleError> {
    let setup = enc.setup;
    let keep: Vec<u32> = [setup.base, setup.index, setup.target]
        .into_iter()
        .flatten()
        .map(|c| f.get(c))
        .collect();
    let mut best = snap.clone();
    for _ in 0..3 {
        let registers = simplify_registers(&mut best, &keep, insn, oracles)?;
        let flags = clear_flags(&mut best, insn, oracles)?;
        if !(registers || flags) {
            break;
        }
    }
    Ok(best)
}

/// Replaces each operand register (not SP, PC or `keep`) by its first simpler value that keeps the
/// disagreement. Returns whether anything changed.
fn simplify_registers(
    best: &mut CpuSnapshot,
    keep: &[u32],
    insn: &[u8],
    oracles: &mut [Box<dyn InstrOracle>],
) -> Result<bool, OracleError> {
    let mut changed = false;
    for r in (0..15).filter(|r| *r != 13 && !keep.contains(&u32::try_from(*r).unwrap_or(15))) {
        for c in simpler_values(best.regs[r]) {
            let mut cand = best.clone();
            cand.regs[r] = c;
            if still_disagrees(oracles, &cand, insn)? {
                *best = cand;
                changed = true;
                break;
            }
        }
    }
    Ok(changed)
}

/// Clears each set NZCVQ / GE flag whose removal keeps the disagreement. Returns whether anything changed.
fn clear_flags(
    best: &mut CpuSnapshot,
    insn: &[u8],
    oracles: &mut [Box<dyn InstrOracle>],
) -> Result<bool, OracleError> {
    let mut changed = false;
    let set = best.xpsr;
    for bit in (16..20).chain(27..32).filter(|bit| set & (1 << bit) != 0) {
        let cand = CpuSnapshot {
            xpsr: best.xpsr & !(1 << bit),
            ..best.clone()
        };
        if still_disagrees(oracles, &cand, insn)? {
            *best = cand;
            changed = true;
        }
    }
    Ok(changed)
}

/// Candidate replacements for `v` that are strictly simpler (fewer set bits, then smaller).
fn simpler_values(v: u32) -> Vec<u32> {
    let mut out: Vec<u32> = [
        0,
        1,
        0x8000_0000,
        0x7FFF_FFFF,
        0xFFFF_FFFF,
        v >> 16,
        v >> 8,
        v >> 1,
        v & 0xFFFF,
        v & 0xFF,
        v & v.wrapping_sub(1),
    ]
    .into_iter()
    .filter(|c| (c.count_ones(), *c) < (v.count_ones(), v))
    .collect();
    out.sort_by_key(|c| (c.count_ones(), *c));
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::super::classes::find;
    use super::super::encoding::any;
    use super::super::state::{FinalState, changed_runs};
    use super::*;

    /// A tiny reference oracle: executes `ADDS r0, r0, r1`-like semantics for any insn by reading the word at
    /// r2 if `reads` is set; optionally disagrees when r1 has bit 0 set.
    struct Toy {
        name: &'static str,
        trace: Option<Vec<Access>>,
        quirk: bool,
        read_at: Option<u32>,
        fail_at: usize,
        calls: usize,
    }

    impl Toy {
        /// The traced read: at `read_at`, or at r2 if `read_at` is 0.
        fn read_access(&self, init: &CpuSnapshot) -> Option<Access> {
            let addr = self.read_at?;
            Some(Access {
                addr: if addr == 0 { init.regs[2] } else { addr },
                size: 4,
                write: false,
            })
        }
    }

    impl InstrOracle for Toy {
        fn name(&self) -> &str {
            self.name
        }
        fn step(&mut self, init: &CpuSnapshot, insn: &[u8]) -> Result<Outcome, OracleError> {
            self.calls += 1;
            if insn.is_empty() || self.calls == self.fail_at {
                return Err(OracleError::Engine("injected".into()));
            }
            let mut regs = init.regs;
            regs[0] = regs[0].wrapping_add(regs[1]);
            regs[15] += u32::try_from(insn.len()).unwrap();
            let access = self.read_access(init);
            if let Some(t) = self.trace.as_mut() {
                t.clear();
                t.extend(access);
            }
            if self.quirk && init.regs[1] & 1 == 1 && init.xpsr & (1 << 31) != 0 {
                return Ok(Outcome::Exception(Exception::Other("quirk".into())));
            }
            Ok(Outcome::Final(Box::new(FinalState {
                regs,
                xpsr: init.xpsr,
                writes: changed_runs(&init.mem, &init.mem),
                fp: init.fp.clone(),
            })))
        }
        fn accesses(&self) -> Option<&[Access]> {
            self.trace.as_deref()
        }
    }

    fn toy(
        name: &'static str,
        trace: bool,
        quirk: bool,
        read_at: Option<u32>,
    ) -> Box<dyn InstrOracle> {
        Box::new(Toy {
            name,
            trace: trace.then(Vec::new),
            quirk,
            read_at,
            fail_at: 0,
            calls: 0,
        })
    }

    fn failing(fail_at: usize) -> Box<dyn InstrOracle> {
        Box::new(Toy {
            name: "f",
            trace: Some(Vec::new()),
            quirk: false,
            read_at: None,
            fail_at,
            calls: 0,
        })
    }

    #[test]
    fn clrex_gets_a_monitor_anywhere_in_the_data_window_and_stores_keep_their_own_size() {
        let class = find("ldst_exclusive").unwrap();
        let mut rng = Rng::new(9);
        let mut sizes = [false; 5];
        let mut clrex = 0;
        let mut stores = 0;
        for _ in 0..400 {
            let enc = rng.pick(class.encodings);
            let fields = enc.sample(&mut rng).unwrap();
            let state = random_state(&mut rng, &enc, &fields);
            let Some(m) = state.exclusive else {
                continue;
            };
            if let Some(size) = enc.setup.excl_store {
                let n = usize::try_from(fields.get('n')).unwrap();
                let offset = enc.setup.excl_imm.map_or(0, |c| fields.get(c) * 4);
                assert_eq!((m.addr, m.size), (state.regs[n].wrapping_add(offset), size));
                stores += 1;
            }
            assert_eq!(m.addr % u32::from(m.size), 0);
            assert!((layout::DATA..layout::DATA + layout::DATA_SIZE + 0x8000).contains(&m.addr));
            sizes[usize::from(m.size)] = true;
            clrex += usize::from(enc.name == "CLREX_T1");
        }
        assert_eq!(sizes, [false, true, true, false, true]);
        assert!(clrex > 0);
        assert!(stores > 0);
    }

    #[test]
    fn every_oracle_failure_surfaces() {
        let class = find("dp_16").unwrap();
        let cfg = GenConfig {
            count: 2,
            seed: 2,
            records_per_encoding: 1,
        };
        let mut k = 1;
        loop {
            let mut oracles = vec![failing(k), toy("b", false, true, None)];
            match generate(class, &cfg, &mut oracles) {
                Ok(r) => {
                    assert_ne!(r.disagreements.len(), 0);
                    break;
                }
                Err(e) => assert_eq!(e, OracleError::Engine("injected".into())),
            }
            k += 1;
        }
        assert!(k > 50, "{k}");
        let snap = CpuSnapshot {
            regs: [0; 16],
            xpsr: 0,
            mem: vec![],
            exclusive: None,
            fp: None,
            fixed: None,
        };
        assert_eq!(
            still_disagrees(&mut [], &snap, &[0, 0]),
            Err(OracleError::Engine("no oracle".into()))
        );
    }

    static LOADS: &[Encoding] = &[Encoding {
        name: "LDR_imm_T1",
        pattern: "011 0 1 iiiii nnn ttt",
        valid: any,
        setup: Setup {
            base: Some('n'),
            index: Some('t'),
            target: Some('t'),
            excl_store: Some(4),
            excl_imm: Some('i'),
            excl_anywhere: false,
            it: ItMode::Any,
            fp: FpMode::Off,
            aligned: None,
            stack_limit: false,
        },
    }];
    static LOAD_CLASS: Class = Class {
        name: "loads",
        encodings: LOADS,
    };

    #[test]
    fn agreeing_oracles_produce_vectors_with_probed_memory() {
        let mut oracles = vec![toy("a", true, false, Some(0)), toy("b", false, false, None)];
        let cfg = GenConfig {
            count: 12,
            seed: 5,
            records_per_encoding: 2,
        };
        let r = generate(&LOAD_CLASS, &cfg, &mut oracles).unwrap();
        assert_eq!(r.file.tests.len(), 12);
        assert_eq!(r.disagreements.len(), 0);
        assert_eq!(r.file.oracles, vec!["a", "b"]);
        let v = &r.file.tests[0];
        assert!(v.name.starts_with("loads/0000 LDR_imm_T1 "));
        assert!(
            r.file
                .tests
                .iter()
                .any(|v| v.initial.mem.len() == 1 && v.initial.mem[0].data.len() >= 4)
        );
        assert!(r.file.tests.iter().any(|v| v.initial.exclusive.is_some()));
        assert!(
            r.file
                .tests
                .iter()
                .all(|v| v.initial.xpsr & 0x0600_FC00 != 0)
        );
        // same seed, same vectors
        let again = generate(&LOAD_CLASS, &cfg, &mut oracles).unwrap();
        assert_eq!(again.file, r.file);
    }

    #[test]
    fn accesses_outside_the_windows_are_rejected() {
        let mut oracles = vec![
            toy("a", true, false, Some(0x2000_0000)),
            toy("b", false, false, None),
        ];
        let cfg = GenConfig {
            count: 1,
            seed: 1,
            records_per_encoding: 1,
        };
        let r = generate(&LOAD_CLASS, &cfg, &mut oracles).unwrap();
        assert_eq!(r.file.tests.len(), 0);
        assert_eq!(r.rejected, r.attempts);
        assert_eq!(r.attempts, 120);
    }

    #[test]
    fn disagreements_are_shrunk_recorded_and_capped() {
        let mut oracles = vec![toy("a", true, false, None), toy("b", false, true, None)];
        let class = find("dp_16").unwrap();
        let cfg = GenConfig {
            count: 20,
            seed: 2,
            records_per_encoding: 1,
        };
        let r = generate(class, &cfg, &mut oracles).unwrap();
        assert_eq!(r.file.tests.len(), 20);
        let total: usize = r.disagreement_counts.values().sum();
        assert!(total > r.disagreements.len());
        let d = &r.disagreements[0];
        assert_eq!(d.initial.regs[1], 1, "r1 shrinks to the simplest odd value");
        assert_eq!(d.initial.regs[0], 0);
        assert_eq!(
            d.initial.xpsr & (XPSR_NZCV | XPSR_Q | XPSR_GE),
            1 << 31,
            "only N is needed"
        );
        assert_eq!(d.outcomes.len(), 2);
        assert!(d.id.starts_with("dp_16-s2-"));
    }

    #[test]
    fn it_class_starts_inside_it_blocks() {
        let mut oracles = vec![toy("a", true, false, None), toy("b", false, false, None)];
        let cfg = GenConfig {
            count: 40,
            seed: 3,
            records_per_encoding: 1,
        };
        let r = generate(find("it").unwrap(), &cfg, &mut oracles).unwrap();
        let last: Vec<u32> = r
            .file
            .tests
            .iter()
            .filter(|v| v.encoding.ends_with("B_T2"))
            .map(|v| (v.initial.xpsr >> 10) & 0b11)
            .collect();
        assert_ne!(last.len(), 0);
        assert_eq!(last.iter().filter(|mask_hi| **mask_hi != 0b10).count(), 0);
    }

    #[test]
    fn accesses_outside_the_blocks_end_a_disagreement() {
        let mut oracles = vec![toy("a", true, false, Some(0)), toy("b", false, true, None)];
        let mut snap = CpuSnapshot {
            regs: [1; 16],
            xpsr: XPSR_T | (1 << 31),
            mem: vec![],
            exclusive: None,
            fp: None,
            fixed: None,
        };
        assert_eq!(still_disagrees(&mut oracles, &snap, &[0, 0]), Ok(false));
        snap.mem = vec![MemBlock {
            addr: 0,
            data: vec![0; 8],
        }];
        assert_eq!(still_disagrees(&mut oracles, &snap, &[0, 0]), Ok(true));
    }

    #[test]
    fn oracle_requirements() {
        let class = find("dp_16").unwrap();
        let cfg = GenConfig {
            count: 1,
            seed: 1,
            records_per_encoding: 1,
        };
        let mut untraced = vec![toy("a", false, false, None)];
        assert_eq!(
            generate(class, &cfg, &mut untraced).unwrap_err(),
            OracleError::Engine("a cannot trace accesses".into())
        );
        assert_eq!(
            generate(class, &cfg, &mut []).unwrap_err(),
            OracleError::Engine("no oracle".into())
        );
        let never = Class {
            name: "never",
            encodings: &[Encoding {
                name: "x",
                pattern: "0000000000000000",
                valid: |_| false,
                setup: Setup::NONE,
            }],
        };
        let mut ok = vec![toy("a", true, false, None)];
        assert_eq!(generate(&never, &cfg, &mut ok).unwrap().file.tests.len(), 0);
        let mut toys = vec![toy("a", true, false, None)];
        assert!(
            run_all(
                &mut toys,
                &CpuSnapshot {
                    regs: [0; 16],
                    xpsr: 0,
                    mem: vec![],
                    exclusive: None,
                    fp: None,
                    fixed: None
                },
                &[]
            )
            .is_err()
        );
    }

    #[test]
    fn untraced_first_oracle_does_not_block_shrinking() {
        let mut oracles = vec![toy("a", false, false, None), toy("b", false, true, None)];
        let snap = CpuSnapshot {
            regs: [3; 16],
            xpsr: XPSR_T | (1 << 31),
            mem: vec![],
            exclusive: None,
            fp: None,
            fixed: None,
        };
        let f = Fields::for_test(0x1800, "000 1100 mmm nnn ddd");
        let shrunk = shrink(&snap, &[0, 0x18], &LOADS[0], &f, &mut oracles).unwrap();
        assert_eq!(shrunk.regs[1], 1);
        assert_eq!(
            shrunk.regs[0], 3,
            "r0 is the base/index/target operand of the setup and stays"
        );
    }

    #[test]
    fn reduce_merges_and_bounds() {
        let w = vec![MemBlock {
            addr: 0x100,
            data: (0..32).collect(),
        }];
        let acc = |addr, size| Access {
            addr,
            size,
            write: false,
        };
        assert_eq!(
            reduce(&w, &[acc(0x105, 2), acc(0x10a, 1), acc(0x110, 4)]),
            Some(vec![
                MemBlock {
                    addr: 0x104,
                    data: (4..12).collect()
                },
                MemBlock {
                    addr: 0x110,
                    data: (16..20).collect()
                }
            ])
        );
        assert_eq!(reduce(&w, &[acc(0x11e, 4)]), None);
        assert_eq!(reduce(&w, &[]), Some(vec![]));
    }

    #[test]
    fn platform_faults_are_dropped() {
        let fault = |kind: Exception| platform_fault(&Outcome::Exception(kind));
        assert!(
            fault(Exception::BusFault)
                && fault(Exception::MemManage)
                && fault(Exception::SecureFault)
        );
        assert!(!fault(Exception::UndefInstr));
        let mut oracles: Vec<Box<dyn InstrOracle>> = vec![Box::new(BusFaulting(Vec::new()))];
        let cfg = GenConfig {
            count: 1,
            seed: 1,
            records_per_encoding: 1,
        };
        let r = generate(find("divide").unwrap(), &cfg, &mut oracles).unwrap();
        assert_eq!((r.file.tests.len(), r.rejected), (0, 120));
    }

    struct BusFaulting(Vec<Access>);

    impl InstrOracle for BusFaulting {
        fn name(&self) -> &'static str {
            "bus"
        }
        fn step(&mut self, _: &CpuSnapshot, _: &[u8]) -> Result<Outcome, OracleError> {
            Ok(Outcome::Exception(Exception::BusFault))
        }
        fn accesses(&self) -> Option<&[Access]> {
            Some(&self.0)
        }
    }

    /// An oracle that cannot establish FP state, like Unicorn without a system control space.
    struct NoFp(Box<dyn InstrOracle>);

    impl InstrOracle for NoFp {
        fn name(&self) -> &str {
            self.0.name()
        }
        fn step(&mut self, init: &CpuSnapshot, insn: &[u8]) -> Result<Outcome, OracleError> {
            self.0.step(init, insn)
        }
        fn accesses(&self) -> Option<&[Access]> {
            self.0.accesses()
        }
        fn supports(&self, init: &CpuSnapshot) -> bool {
            init.fp.is_none()
        }
    }

    fn fp_cfg(count: usize) -> GenConfig {
        GenConfig {
            count,
            seed: 7,
            records_per_encoding: 1,
        }
    }

    #[test]
    fn fp_vectors_carry_edge_biased_registers_and_their_context() {
        let mut oracles = vec![toy("a", true, false, None), toy("b", false, false, None)];
        let r = generate(find("fp_arith").unwrap(), &fp_cfg(60), &mut oracles).unwrap();
        assert_eq!((r.file.format, r.file.tests.len()), (2, 60));
        assert_eq!(r.file.oracles, vec!["a", "b"]);
        let initial = |i: usize| &r.file.tests[i].initial;
        // The default context (full access, active): no `fixed`.
        assert!(r.file.tests.iter().all(|v| v.initial.fixed.is_none()));
        let fp = |i: usize| initial(i).fp.clone().unwrap();
        assert!((0..60).any(|i| fp(i).s.iter().any(|w| w & 0x7FFF_FFFF == 0x7F80_0000)));
        assert!((0..60).any(|i| fp(i).fpscr != 0));
        assert!((0..60).all(|i| fp(i).fpscr & !0xF7C0_009F == 0));
        // A format 1 class keeps its format and carries no FP state.
        let plain = generate(find("dp_16").unwrap(), &fp_cfg(5), &mut oracles).unwrap();
        assert_eq!(plain.file.format, 1);
        assert!(plain.file.tests.iter().all(|v| v.initial.fp.is_none()));
    }

    #[test]
    fn contexts_without_access_or_with_a_new_fp_context_are_set_in_fixed() {
        let mut oracles = vec![toy("a", true, false, None), toy("b", false, false, None)];
        let nocp = generate(find("fp_nocp").unwrap(), &fp_cfg(30), &mut oracles).unwrap();
        let fixed = |v: &Vector| v.initial.fixed.clone().unwrap();
        assert!(nocp.file.tests.iter().all(|v| fixed(v).cpacr == Some(0)));
        let ctx = generate(find("fp_context").unwrap(), &fp_cfg(30), &mut oracles).unwrap();
        for v in &ctx.file.tests {
            assert_eq!(fixed(v).control_fpca, Some(false));
            assert_eq!(fixed(v).fpdscr.unwrap() & !0x07C0_0000, 0);
        }
        assert!(ctx.file.tests.iter().any(|v| fixed(v).fpdscr != Some(0)));
    }

    #[test]
    fn stack_limit_vectors_carry_a_limit_near_sp_and_aligned_register_operands() {
        let mut oracles = vec![toy("a", true, false, None), toy("b", false, false, None)];
        let r = generate(find("stkof").unwrap(), &fp_cfg(80), &mut oracles).unwrap();
        assert_eq!((r.file.format, r.file.tests.len()), (2, 80));
        let limit = |v: &Vector| v.initial.fixed.clone().unwrap().msplim.unwrap();
        for v in &r.file.tests {
            let (sp, msplim) = (v.initial.regs[13], limit(v));
            assert_eq!(msplim % 8, 0, "{}", v.name);
            assert!(sp.abs_diff(msplim) <= 0x100 + 8, "{}", v.name);
        }
        let diffs: Vec<i64> = r
            .file
            .tests
            .iter()
            .map(|v| i64::from(limit(v)) - i64::from(v.initial.regs[13]))
            .collect();
        assert!(
            diffs.iter().any(|d| *d > 0) && diffs.iter().any(|d| *d < 0),
            "both sides of SP"
        );
        assert!(diffs.iter().any(|d| d.abs() <= 32), "within a few words");
        // The register operand of `ADD SP, Rm` is a multiple of 4 (Unicorn keeps SP bits 1:0).
        let adds: Vec<&Vector> = r
            .file
            .tests
            .iter()
            .filter(|v| v.encoding == "stk/ADD_reg_T2")
            .collect();
        assert_ne!(adds.len(), 0);
        for v in adds {
            let m = usize::try_from(
                (u32::from_str_radix(&v.insn.replace(' ', ""), 16).unwrap() >> 3) & 0xF,
            )
            .unwrap();
            assert_eq!(v.initial.regs[m] & 3, 0, "{}", v.name);
        }
    }

    #[test]
    fn only_oracles_that_support_a_snapshot_take_part_in_its_vector() {
        let mut oracles: Vec<Box<dyn InstrOracle>> = vec![
            Box::new(NoFp(toy("a", true, false, None))),
            toy("b", false, false, None),
        ];
        let r = generate(find("fp_nocp").unwrap(), &fp_cfg(10), &mut oracles).unwrap();
        assert_eq!(r.file.tests.len(), 10);
        assert_eq!(r.file.oracles, vec!["b"]);
        // A class with FP-free vectors keeps both.
        let r = generate(find("dp_16").unwrap(), &fp_cfg(10), &mut oracles).unwrap();
        assert_eq!(r.file.oracles, vec!["a", "b"]);
        // A disagreement record names the oracles that took part.
        let mut quirky: Vec<Box<dyn InstrOracle>> = vec![
            toy("a", true, false, None),
            toy("b", false, true, None),
            Box::new(NoFp(toy("c", false, false, None))),
        ];
        let r = generate(find("dp_16").unwrap(), &fp_cfg(10), &mut quirky).unwrap();
        assert_eq!(r.disagreements[0].outcomes.len(), 3);
        let r = generate(find("fp_arith").unwrap(), &fp_cfg(16), &mut quirky).unwrap();
        assert!(r.disagreements.iter().all(|d| d.outcomes.len() == 2));
        assert_ne!(r.disagreements.len(), 0);
        // No oracle supports the snapshot: the candidate is dropped.
        let mut blind: Vec<Box<dyn InstrOracle>> =
            vec![Box::new(NoFp(toy("a", true, false, None)))];
        let r = generate(find("fp_arith").unwrap(), &fp_cfg(1), &mut blind).unwrap();
        assert_eq!((r.file.tests.len(), r.rejected, r.attempts), (0, 120, 120));
    }

    #[test]
    fn simpler_values_are_simpler() {
        assert_eq!(simpler_values(0), Vec::<u32>::new());
        assert_eq!(simpler_values(1), vec![0]);
        let s = simpler_values(0xF0F0_0001);
        assert_eq!(s[0], 0);
        assert!(
            s.iter()
                .all(|c| c.count_ones() <= 0xF0F0_0001u32.count_ones())
        );
        assert!(agree(&[]));
        assert_ne!(name_hash("a"), name_hash("b"));
    }
}
