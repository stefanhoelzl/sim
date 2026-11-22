//! `APSR.N` and `APSR.Z`, which translated blocks keep as words (`sim_isa_thumb::flags`: the last flag-setting
//! result, N = bit 31, Z = word is 0) and the core converts in `xpsr()` / `set_xpsr_flags()`, through every
//! conversion on the real ISA: flag setters on operands from SRAM read by conditions (IT blocks and
//! conditional branches) and `MRS`; `MSR`; exception stacking and return; the debugger's `DCRDR`; the reset
//! value. N = Z = 1 (no result encodes it) is set mid-sequence through `MSR`, exception return and `DCRDR`.
//! Every program runs whole, in one-cycle slices, with one-instruction blocks and split once after every
//! cycle (bugs of the flag words show only when a reader runs in another block or run than the writer).

use std::num::NonZero;
use std::sync::OnceLock;

use sim_machine::{EngineConfig, ProbeId};
use sim_periph::SimDuration;

use crate::desc::TestBoard;
use crate::firmware::{NZ_DEBUG, NZ_DEBUG_BKPT, NZ_EXCEPTION, NZ_FLAGS, NZ_RESET};
use crate::models::{Access, DCRDR, DCRSR, DEBUG, DHCSR, REGSEL_XPSR, REGWNR, Script, Scripted};
use crate::support::*;

/// One processor cycle at the test machine's 100 MHz.
const CYCLE_PS: u64 = CYCLE_NS * 1000;
/// Where the programs read their entries and write their records (SRAM offsets).
const ENTRIES: u32 = 0x100;
const RECORDS: u32 = 0x400;
/// `EPSR.T`, part of every stacked and debugger-read XPSR.
const T: u32 = 1 << 24;

/// The `conds` mask of firmware.s for flags `nzcv` (bits 3..0): `ConditionHolds` of EQ .. LE in bits 0..13
/// (IT blocks) and of EQ, MI, GT in bits 16..18 (conditional branches) [DDI0553 rB.z §C1.3 p.461].
fn conds(nzcv: u32) -> u32 {
    let [n, z, c, v] = [3, 2, 1, 0].map(|bit| nzcv >> bit & 1 == 1);
    let gt = !z && n == v;
    let holds = [
        z,
        !z,
        c,
        !c,
        n,
        !n,
        v,
        !v,
        c && !z,
        !c || z,
        n == v,
        n != v,
        gt,
        !gt,
    ];
    let it = (0..).zip(holds).fold(0, |m, (k, h)| m | u32::from(h) << k);
    it | u32::from(z) << 16 | u32::from(n) << 17 | u32::from(gt) << 18
}

/// `(APSR, conds)` for an APSR holding only N, Z, C, V.
fn seen(apsr: u32) -> [u32; 2] {
    [apsr, conds(apsr >> 28)]
}

/// `apsr` with its N and Z from `res` (a flag-setting result that keeps C and V).
fn with_nz(apsr: u32, res: u32) -> u32 {
    apsr & 0x3000_0000 | (res >> 31) << 31 | u32::from(res == 0) << 30
}

/// The test machine entered at `entry` through the reset vector, with `config` and the words `sram` (SRAM
/// offset, value).
fn nz_testbed(
    entry: u32,
    config: EngineConfig,
    sram: &[(u32, u32)],
    extra: impl FnOnce(&mut TestBoard, &TestbedParts),
) -> Testbed {
    let mut r = testbed_with(0, config, extra);
    assert!(r.m.write_memory(FLASH + 4, &(entry | 1).to_le_bytes()));
    for &(off, value) in sram {
        assert!(r.m.write_memory(SRAM + off, &value.to_le_bytes()));
    }
    r
}

/// `count` words of records.
fn records(r: &Testbed, count: u32) -> Vec<u32> {
    (0..count).map(|k| r.word(RECORDS + 4 * k)).collect()
}

/// Runs the machine `make` builds (from a JIT configuration) for `total`: whole, in one-cycle slices, with
/// one-instruction blocks, and, if `every_split`, split once after every cycle (those runs spread over the
/// host's threads: each translates the program anew). Every run ends in the same state (`Testbed::fingerprint`:
/// core, models, SRAM, time). Returns the whole run.
fn runs(
    make: impl Fn(EngineConfig) -> Testbed + Sync,
    total: SimDuration,
    every_split: bool,
) -> Testbed {
    let mut whole = make(EngineConfig::default());
    whole.m.run_for(total).unwrap();
    let want = whole.fingerprint();
    let cycles = total.as_ps() / CYCLE_PS;
    let cycle = SimDuration::from_ps(CYCLE_PS);
    let mut sliced = make(EngineConfig::default());
    for _ in 0..cycles {
        sliced.m.run_for(cycle).unwrap();
    }
    assert!(sliced.fingerprint() == want, "one-cycle slices");
    let mut single = make(EngineConfig::default().with_max_block_instrs(1));
    single.m.run_for(total).unwrap();
    assert!(single.fingerprint() == want, "one-instruction blocks");
    let split_after = |k: u64| {
        let mut r = make(EngineConfig::default());
        r.m.run_for(SimDuration::from_ps(k * CYCLE_PS)).unwrap();
        r.m.run_for(SimDuration::from_ps(total.as_ps() - k * CYCLE_PS))
            .unwrap();
        assert!(r.fingerprint() == want, "split after {k} cycles");
    };
    let threads = std::thread::available_parallelism().map_or(1, NonZero::get);
    std::thread::scope(|s| {
        for first in (1..=threads).filter(|_| every_split) {
            let split_after = &split_after;
            let first = u64::try_from(first).unwrap();
            s.spawn(move || (first..cycles).step_by(threads).for_each(split_after));
        }
    });
    whole
}

/// The flags after power-on are clear (a simulator choice, `CortexMRegisters::default`), as the first
/// instruction reads them: Z clear, so its word is not 0.
#[test]
fn the_flags_are_clear_at_reset() {
    flags_are_clear_at_reset(false);
}

/// The same, with the run split after every cycle (the property tests: it takes seconds).
#[test]
fn the_flags_are_clear_at_reset_split_at_every_cycle() {
    flags_are_clear_at_reset(true);
}

fn flags_are_clear_at_reset(every_split: bool) {
    let make = |config| nz_testbed(NZ_RESET, config, &[], |_, _| {});
    let r = runs(make, us(2), every_split);
    assert_eq!(records(&r, 2), seen(0));
}

/// Operand pairs and the APSR the program sets with `MSR` before each flag setter: every NZCV combination
/// (N = Z = 1 included), with pairs whose results give each N/Z outcome, a result with bit 0 but not bit 31
/// set, carries and overflows.
const SETTER_ENTRIES: [(u32, u32); 16] = [
    (0x8000_0000, 0x8000_0001),
    (0, 0),
    (1, 0xFFFF_FFFF),
    (0x7FFF_FFFF, 1),
    (0x8000_0000, 0x8000_0000),
    (1, 1),
    (0x8000_0001, 0x8000_0001),
    (0xFFFF_FFFF, 0xFFFF_FFFF),
    (0x1234_5678, 0x8765_4321),
    (0x0001_0000, 0x0001_0000),
    (0x8000_0000, 1),
    (3, 0x8000_0000),
    (0x7FFF_FFFF, 0x7FFF_FFFF),
    (0, 0x8000_0000),
    (0xFFFF_FFFF, 1),
    (0x4000_0001, 2),
];

/// The APSR set before the flag setters of entry `i`: N = Z = 1 first, then every other combination.
fn preset(i: u32) -> u32 {
    ((i + 12) % 16) << 28
}

/// The words of a table of `(a, b, psr)` entries.
fn table(entries: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let words = (0u32..)
        .zip(entries)
        .flat_map(|(i, &(a, b))| [a, b, preset(i)]);
    let mut sram: Vec<(u32, u32)> = (0u32..)
        .zip(words)
        .map(|(k, w)| (ENTRIES + 4 * k, w))
        .collect();
    sram.push((E, u32::try_from(entries.len()).unwrap()));
    sram
}

/// Flag setters (ADDS, SUBS, ANDS, MULS) on operands from SRAM, each after `MSR APSR_nzcvq`: the conditions
/// and `MRS` see N and Z of the result (C and V of `AddWithCarry`, or kept from the `MSR`), and after the
/// `MSR` alone its N, Z, C, V, for every NZCV combination; an `MSR APSR_g` (GE only) after `MULS` keeps N and Z
/// (the core reads the words and writes them again).
#[test]
fn flag_setters_and_msr_reach_every_reader_split_at_every_cycle() {
    let sram = table(&SETTER_ENTRIES[..1]);
    let make = |config| nz_testbed(NZ_FLAGS, config, &sram, |_, _| {});
    assert_eq!(runs(make, ns(3200), true).word(A), 1, "one entry finished");
    let sram = table(&SETTER_ENTRIES);
    let make = |config| nz_testbed(NZ_FLAGS, config, &sram, |_, _| {});
    let r = runs(make, us(55), false);
    assert_eq!(r.word(A), 1, "the program finished");
    let got = records(&r, 16 * 16);
    for (i, (&(a, b), got)) in (0u32..).zip(SETTER_ENTRIES.iter().zip(got.chunks(16))) {
        let psr = preset(i);
        let (adds, add_flags) = nzcv(a, b, false);
        let (subs, sub_flags) = nzcv(a, !b, true);
        let (and, muls) = (a & b, a.wrapping_mul(b));
        let mut want = seen(psr).to_vec();
        for (res, apsr) in [
            (adds, add_flags),
            (subs, sub_flags),
            (and, with_nz(psr, and)),
            (muls, with_nz(psr, muls)),
        ] {
            want.push(res);
            want.extend(seen(apsr));
        }
        want.extend(seen(with_nz(psr, muls)));
        assert_eq!(
            got, want,
            "entry {i}: a = {a:#x}, b = {b:#x}, psr = {psr:#x}"
        );
    }
}

/// Exception entry stacks the XPSR with N and Z of the flag words, whether `MSR` (N = Z = 1 included) or a
/// flag setter wrote them; exception return restores them from the stacked XPSR, which the handler changed
/// (N, Z, C, V inverted), and the conditions and `MRS` after it see the restored flags.
#[test]
fn exception_stacking_and_return_carry_n_and_z_split_at_every_cycle() {
    let sram = table(&SETTER_ENTRIES[..1]);
    let make = |config| nz_testbed(NZ_EXCEPTION, config, &sram, |_, _| {});
    assert_eq!(runs(make, ns(2000), true).word(A), 1, "one entry finished");
    let entries = &SETTER_ENTRIES[..8];
    let sram = table(entries);
    let make = |config| nz_testbed(NZ_EXCEPTION, config, &sram, |_, _| {});
    let r = runs(make, us(20), false);
    assert_eq!(r.word(A), 1, "the program finished");
    let got = records(&r, 7 * 8);
    for (i, (&(a, b), got)) in (0u32..).zip(entries.iter().zip(got.chunks(7))) {
        let psr = preset(i);
        let (adds, flags) = nzcv(a, b, false);
        let mut want = vec![psr | T];
        want.extend(seen(psr ^ 0xF000_0000));
        want.extend([flags | T, adds]);
        want.extend(seen(flags ^ 0xF000_0000));
        assert_eq!(
            got, want,
            "entry {i}: a = {a:#x}, b = {b:#x}, psr = {psr:#x}"
        );
    }
}

/// `DCRSR.REGSEL` of the return address (the PC).
const REGSEL_PC: u32 = 15;

/// A debugger halted (BKPT) after a flag setter reads the XPSR through `DCRSR`/`DCRDR` with N and Z of the result,
/// and its write of the XPSR (N = Z = 1 included) is what the conditions and `MRS` see after it resumes past
/// the BKPT
/// [DDI0553 rB.z §D1.2.34 p.1514-1517] [DDI0553 rB.z §E2.1.95 p.1954-1959].
#[test]
fn dcrdr_reads_and_writes_n_and_z_split_at_every_cycle() {
    for (a, b, psr) in [
        (0x8000_0000, 0x8000_0001, 0xC000_0000),
        (0x7FFF_FFFF, 1, 0x2000_0000),
        (0, 0, 0xF000_0000),
        (0x8000_0001, 0, 0x4000_0000),
    ] {
        let script = Script {
            writes: vec![(DHCSR, DEBUG)],
            halted: vec![
                Access::Write(DCRSR, REGSEL_XPSR),
                Access::Read(DCRDR),
                Access::Write(DCRDR, psr | T),
                Access::Write(DCRSR, REGSEL_XPSR | REGWNR),
                Access::Write(DCRDR, NZ_DEBUG_BKPT + 2),
                Access::Write(DCRSR, REGSEL_PC | REGWNR),
            ],
            resume: true,
            ..Script::default()
        };
        let sram = [(F, a), (G, b)];
        let id = OnceLock::<ProbeId>::new();
        let make = |config| {
            nz_testbed(NZ_DEBUG, config, &sram, |d, _| {
                let probe = d.probe(Scripted::new(script.clone()));
                assert_eq!(
                    *id.get_or_init(|| probe),
                    probe,
                    "the same probe in every run"
                );
            })
        };
        let r = runs(make, us(2), true);
        assert_eq!(r.word(A), 1, "the program finished");
        let (adds, flags) = nzcv(a, b, false);
        let probe = r.m.probe::<Scripted>(*id.get().unwrap()).unwrap();
        let read = format!("read Ok({:x})", flags | T);
        assert!(
            probe.events().contains(&read.as_str()),
            "{:?}",
            probe.events()
        );
        let mut want = vec![adds];
        want.extend(seen(psr));
        assert_eq!(
            records(&r, 3),
            want,
            "a = {a:#x}, b = {b:#x}, psr = {psr:#x}"
        );
    }
}
