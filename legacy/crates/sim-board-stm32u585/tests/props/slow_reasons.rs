//! Why accesses left the fast path (profiling.md "MMIO and slow-path reasons"): on the board's benchmark and TIM/DMA
//! firmware every slow load and store is booked once with one reason, so the reasons add up to the engine's
//! `slow_loads` and `slow_stores` (`framework/engine` counters of the profile), and the booking is the same in the
//! interpreted, the compiled and the deterministic hybrid run. Deferred writers give `grant`s. The per-register
//! counts are the `mmio` counter, less the semihosting probe's accesses, plus the accesses the register image served
//! (profiling.md "MMIO and slow-path reasons"), the same in every tier, and a counting recorder counts what the full
//! one counts.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::{Compiler, EngineConfig, Execution, Exit, Recorder, Warmup};
use sim_profile::Counter;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const S2_CONST: &[u8] = include_bytes!("../firmware/s2-const.elf");
const S2_PTR: &[u8] = include_bytes!("../firmware/s2-ptr.elf");
const S3_TIMER: &[u8] = include_bytes!("../firmware/s3-timer.elf");
const TIM_DMA: &[u8] = include_bytes!("../firmware/tim-dma-t0.elf");
const DEFERRAL: &[u8] = include_bytes!("../firmware/deferral-read.elf");

/// What a profile counts: the access keys that left the fast path by `(kind reason)`, `[slow_loads, slow_stores]`,
/// the accesses per register and PC (`guest:<pc> ◄ mmio ◄ reg:<register>`), and the `mmio` counter.
#[derive(Debug, PartialEq, Eq)]
struct Booked {
    reasons: BTreeMap<String, i64>,
    slow: [i64; 2],
    registers: BTreeMap<(String, u64), i64>,
    mmio: i64,
}
/// The tiers: compiled first, interpreted only, and the deterministic hybrid (no workers).
fn tiers() -> [EngineConfig; 3] {
    [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        EngineConfig::production().with_execution(Execution::Compile {
            warmup: Some(Warmup {
                threshold: NonZeroU32::new(2).unwrap(),
                compiler: Compiler::MainThread,
            }),
        }),
    ]
}

/// The board of `elf` with `recorder`, run to its exit, or 10 s of simulated time.
fn ran(elf: &[u8], tiering: EngineConfig, recorder: Recorder) -> Board<MemConsole> {
    let mut board = Board::with_recorder(Bench::new(), MemConsole::new(), tiering, recorder);
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    for _ in 0..40 {
        let exit = board
            .machine()
            .run_for(SimDuration::from_ps(250_000_000_000))
            .unwrap();
        if exit != Exit::TimeReached {
            break;
        }
    }
    board
}

/// The run counters of a counting recorder, the perf runner's warm-up recorder, on `elf` in the warm-up tier:
/// `[slow_loads, slow_stores, mmio]`.
fn counted(elf: &[u8]) -> [i64; 3] {
    let mut board = ran(elf, tiers()[2], Recorder::counting());
    let counts = board.machine().profiler().counts();
    [Counter::SlowLoads, Counter::SlowStores, Counter::Mmio]
        .map(|c| i64::try_from(counts[c]).unwrap())
}

/// A profiled run of `elf` (to its exit, or 10 s of simulated time).
fn booked(elf: &[u8], tiering: EngineConfig) -> Booked {
    let mut board = ran(elf, tiering, Recorder::full());
    let profile = board.machine().profiler().collect();
    let mut booked = Booked {
        reasons: BTreeMap::new(),
        slow: [0; 2],
        registers: BTreeMap::new(),
        mmio: 0,
    };
    for (stack, values) in profile.samples() {
        match &stack.frames[..] {
            [_, a, r] if a.name == "access" && !r.name.ends_with(" fast") => {
                *booked.reasons.entry(r.name.clone()).or_insert(0) += values[1];
            }
            [f, e, c] if f.name == "framework" && e.name == "engine" => match c.name.as_str() {
                "slow_loads" => booked.slow[0] = values[1],
                "slow_stores" => booked.slow[1] = values[1],
                "mmio" => booked.mmio = values[1],
                _ => {}
            },
            [root, m, reg, model @ ..]
                if root.name.starts_with("guest:")
                    && m.name == "mmio"
                    && reg.name.starts_with("reg:")
                    && model.len() <= 1 =>
            {
                let key = (reg.name.clone(), root.address.unwrap_or(0));
                *booked.registers.entry(key).or_insert(0) += values[1];
            }
            _ => {}
        }
    }
    booked
}

/// The accesses of the semihosting probe to the core's debug registers (`sim-semihost` `probe.rs`), which `mmio`
/// counts and no guest-rooted register frame holds: `DHCSR` written at the attach; per call that returns, `DFSR`
/// read, the PC, r0 and r1 read and r0 and the PC written (each a `DCRSR` and a `DCRDR` access), `DFSR` and `DHCSR`
/// written; for the exit call the reads only.
const ATTACH: i64 = 1;
const CALL: i64 = 1 + 2 * 3 + 2 * 2 + 2;
const EXIT: i64 = 1 + 2 * 3;

/// The probe's accesses ([`ATTACH`]) of a firmware that prints two lines (`bench_printf`'s line and `BENCH-END`,
/// one `SYS_WRITE0` each) and exits.
const PRINTS_AND_EXITS: i64 = ATTACH + 2 * CALL + EXIT;

/// What a firmware's profile holds: the reasons (kind and reason) it books at least once, the accesses the image
/// serves, and the probe's accesses to the core's debug registers, both counted by hand from the firmware.
struct Expected<'a> {
    reasons: &'a [&'a str],
    served: i64,
    probe: i64,
}

/// The reasons of `elf` in every tier: they add up to the engine's counts, are equal across the tiers, and include
/// each of the expected ones with at least one access; the per-register counts are equal across the tiers too, and
/// add up to `mmio`, less the probe's accesses, plus the accesses the image served. A counting recorder in the warm-up
/// tier counts the same `slow_loads`, `slow_stores`, and `mmio`: an access the image serves counts in none of them,
/// whether the full recorder's planning sends it to the slow path or not. Returns the reasons of the first tier.
#[track_caller]
fn check(elf: &[u8], want: &Expected<'_>) -> BTreeMap<String, i64> {
    // The tiers run side by side: each run is a board of its own.
    let (runs, counted) = std::thread::scope(|scope| {
        let runs = tiers().map(|tiering| scope.spawn(move || booked(elf, tiering)));
        let counted = scope.spawn(|| counted(elf));
        (runs.map(|run| run.join().unwrap()), counted.join().unwrap())
    });
    let Booked {
        reasons,
        slow: [loads, stores],
        registers,
        mmio,
    } = &runs[0];
    let sum = |kind: &str| -> i64 {
        reasons
            .iter()
            .filter(|(k, _)| k.starts_with(kind))
            .map(|(_, n)| n)
            .sum()
    };
    assert_eq!(
        [sum("load "), sum("store ")],
        [*loads, *stores],
        "{reasons:?}"
    );
    assert!(*loads + *stores > 0, "the run has slow accesses");
    for reason in want.reasons {
        let n = reasons.get(*reason).copied().unwrap_or(0);
        assert!(n > 0, "{reason}: {reasons:?}");
    }
    let Expected { served, probe, .. } = want;
    assert_eq!(
        registers.values().sum::<i64>(),
        mmio - probe + served,
        "the per-register counts: mmio {mmio} less the probe's {probe} plus {served} reads the image served"
    );
    for (tiering, run) in tiers().iter().zip(&runs) {
        assert_eq!(run, &runs[0], "{tiering:?}");
    }
    assert_eq!(counted, [*loads, *stores, *mmio], "a counting recorder");
    reasons.clone()
}

/// The loads of `plat_init` (`bench/firmware/targets/u585/plat.c`) that the register image serves: a word load of a
/// register whose layout lets it load from the image, after a load of the same word learned its place: `FLASH_ACR`
/// and `RCC_AHB1ENR`. The polls of `RCC_CR` and `RCC_CFGR1` reach the model: `CR.PLL1RDY` and `CFGR1.SWS` are read
/// views, whose memo isn't green yet at the poll after the write before it.
const PLAT_INIT_SERVED: i64 = 2;

/// S2-const (`s2_mmio.c`, 1 000 iterations) also has the two `USART1_CR1` reads of each iteration's
/// read-modify-writes, but the first, whose load learns the place: 1 999. Its `USART1_ISR` reads get a view, since
/// USART1 has every field of `ISR` its parameters may rule out (absence is per instance): of its 2 000 reads, 31 make
/// the view (the word's place counts every access of the word toward the doubling wait, its first included), the end
/// of TE's idle frame clears it once, and 31 more make it again: 1 938. Together 4 000 - 63.
#[test]
fn s2_const_books_its_device_accesses_as_mmio() {
    let reasons = check(
        S2_CONST,
        &Expected {
            reasons: &["load mmio", "store mmio"],
            served: PLAT_INIT_SERVED + 4 * 1000 - 63,
            probe: PRINTS_AND_EXITS,
        },
    );
    assert!(!reasons.contains_key("load grant"), "{reasons:?}");
}

/// S2-ptr makes S2-const's 9 accesses per iteration with the addresses loaded from a register-set struct (HAL
/// style): the image serves the same reads by the same rule, 4 000 - 63.
#[test]
fn s2_ptr_books_its_device_accesses_as_mmio() {
    let reasons = check(
        S2_PTR,
        &Expected {
            reasons: &["load mmio", "store mmio"],
            served: PLAT_INIT_SERVED + 4 * 1000 - 63,
            probe: PRINTS_AND_EXITS,
        },
    );
    assert!(!reasons.contains_key("load grant"), "{reasons:?}");
}

/// S3-timer runs `plat_init`; its interrupt handler only writes the timers' `SR`.
#[test]
fn s3_timer_books_every_slow_access_once() {
    let want = Expected {
        reasons: &["load mmio", "store mmio"],
        served: PLAT_INIT_SERVED,
        probe: PRINTS_AND_EXITS,
    };
    check(S3_TIMER, &want);
}

/// `tim_dma.c`'s case t0 runs no `plat_init`: its `clocks` reads `RCC_AHB1ENR` and `RCC_APB1ENR1` once more after
/// the read-modify-write of each (the HAL's dummy read), 2 reads the image serves; the GPDMA words and the timer's
/// are only written. It prints nothing and sleeps to the end of the run.
#[test]
fn tim_dma_books_every_slow_access_once() {
    let want = Expected {
        reasons: &["load mmio", "store mmio"],
        served: 2,
        probe: ATTACH,
    };
    check(TIM_DMA, &want);
}

/// With deferred writers the core's reads of a destination mid-transfer and its writes to a source ahead of the copy
/// meet a writer's grant: those accesses are `grant`, and they are slow accesses of their own, not also `mmio`. The
/// GPDMA words the core reads are calls (a deferred writer catches its beats up first), so only `plat_init`'s loads
/// are served.
#[test]
fn deferred_writers_give_grants() {
    let want = Expected {
        reasons: &["load mmio"],
        served: PLAT_INIT_SERVED,
        probe: PRINTS_AND_EXITS,
    };
    let reasons = check(DEFERRAL, &want);
    assert!(reasons.keys().any(|k| k.ends_with(" grant")), "{reasons:?}");
}
