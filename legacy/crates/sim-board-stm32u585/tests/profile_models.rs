//! The profile of the models' work on the board's firmware (profiling.md "Models, timers, and reconcile"): the agenda's
//! firing and the handlers of the timers, the NVIC's deliveries and the settle loop are counted the same in the
//! interpreted, the compiled and the deterministic hybrid run; the entries fired are `Counter::Timers`; profiling
//! changes nothing the guest or the run's counters can see.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::{Compiler, EngineConfig, Execution, Exit, Recorder, Warmup};
use sim_profile::{Counter, RunCounts};
use sim_semihost::MemConsole;
use sim_types::{Instant, SimDuration};

const S3_TIMER: &[u8] = include_bytes!("firmware/s3-timer.elf");
const TIM_DMA: &[u8] = include_bytes!("firmware/tim-dma-t0.elf");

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

/// What a run came to: the end of the emulated time, the counters, the calls of the profile's samples by their frames,
/// and the firmware's interrupt count `ticks` where it has one.
type Run = (Instant, RunCounts, BTreeMap<String, i64>, Option<u32>);

/// `elf` for 0.5 s of simulated time in `tiering`, built with a full recorder if `profile`, else a counting one.
fn run(elf: &[u8], tiering: EngineConfig, profile: bool) -> Run {
    let recorder = if profile {
        Recorder::full()
    } else {
        Recorder::counting()
    };
    let mut board = Board::with_recorder(Bench::new(), MemConsole::new(), tiering, recorder);
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    for _ in 0..2 {
        let exit = board
            .machine()
            .run_for(SimDuration::from_ps(250_000_000_000))
            .unwrap();
        if exit != Exit::TimeReached {
            break;
        }
    }
    let calls = board
        .machine()
        .profiler()
        .collect()
        .samples()
        .map(|(stack, values)| {
            let frames: Vec<_> = stack.frames.iter().map(|f| f.name.as_str()).collect();
            (frames.join(" <- "), values[1])
        })
        .fold(BTreeMap::new(), |mut all, (frames, calls)| {
            *all.entry(frames).or_insert(0) += calls;
            all
        });
    (
        board.machine().now(),
        board.machine().profiler().counts(),
        calls,
        ticks(&mut board, elf),
    )
}

/// The word `ticks` of `elf` on `board`, the count of the timer interrupts its handler took; `None` without one.
fn ticks(board: &mut Board<MemConsole>, elf: &[u8]) -> Option<u32> {
    let image = Image::from_elf(elf).unwrap();
    let addr = image.symbols().iter().find(|s| s.name == "ticks")?.addr;
    let mut word = [0; 4];
    assert!(board.machine().read_memory(addr.get(), &mut word));
    Some(u32::from_le_bytes(word))
}

/// The calls of the samples whose pseudo-stack is `frames` (the frames joined by ` <- `).
fn calls(run: &Run, frames: &str) -> i64 {
    run.2.get(frames).copied().unwrap_or(0)
}

/// The calls of the samples whose pseudo-stack starts with `root`, has the `component`, and ends in a frame that starts
/// with `leaf`.
fn calls_ending(run: &Run, component: &str, leaf: &str) -> i64 {
    run.2
        .iter()
        .filter(|(frames, _)| {
            let parts: Vec<&str> = frames.split(" <- ").collect();
            parts.len() == 3
                && parts[0].starts_with("guest:")
                && parts[1] == component
                && parts[2].starts_with(leaf)
        })
        .map(|(_, n)| n)
        .sum()
}

/// The tier-independent figures of a run: the agenda, the handlers of the models and the settle loop.
fn models(run: &Run) -> BTreeMap<&str, i64> {
    run.2
        .iter()
        .filter(|(frames, _)| {
            ["timers", "settle", "model:", "delivery"]
                .iter()
                .any(|part| frames.contains(part))
                && !frames.contains("mmio")
                && !frames.contains(" <- plan")
        })
        .map(|(frames, n)| (frames.as_str(), *n))
        .collect()
}

/// `elf` in every tier: the entries fired are `Counter::Timers`, timer callbacks and deliveries are booked, and the
/// figures equal across the tiers. Returns the first tier's run.
#[track_caller]
fn check(elf: &[u8]) -> Run {
    // The tiers run side by side: each run is a board of its own.
    let runs = std::thread::scope(|scope| {
        let runs = tiers().map(|tiering| scope.spawn(move || run(elf, tiering, true)));
        runs.map(|run| run.join().unwrap())
    });
    let first = &runs[0];
    let fired = calls(first, "guest:(time) <- timers");
    assert_eq!(
        fired,
        i64::try_from(first.1[Counter::Timers]).unwrap(),
        "an entry fired is a timer of the counters"
    );
    assert!(fired > 0);
    let callbacks = calls_ending(first, "timers", "model:");
    assert!(
        callbacks > 0 && callbacks <= fired,
        "{callbacks} of {fired}"
    );
    let (instants, rounds) = (
        calls(first, "guest:(time) <- settle <- instant"),
        calls(first, "guest:(time) <- settle <- round"),
    );
    assert!(instants > 0 && rounds >= instants, "{instants} {rounds}");
    for (tiering, run) in tiers().iter().zip(&runs) {
        assert_eq!(models(run), models(first), "{tiering:?}");
    }
    runs.into_iter().next().unwrap()
}

/// The exception entries of a run's samples: the NVIC's `entry` and `tailchain` frames under a guest address.
fn exception_entries(run: &Run) -> i64 {
    run.2
        .iter()
        .filter(|(frames, _)| {
            let parts: Vec<&str> = frames.split(" <- ").collect();
            parts.len() == 3
                && parts[0].starts_with("guest:0x")
                && parts[1] == "nvic"
                && ["entry", "tailchain"].contains(&parts[2])
        })
        .map(|(_, n)| n)
        .sum()
}

/// The timer's interrupts reach the core: the profile books one exception entry for each interrupt the firmware's
/// handler counted.
#[test]
fn the_model_profile_of_s3_timer_is_the_same_in_every_tier() {
    let run = check(S3_TIMER);
    let taken = run.3.expect("s3-timer counts its interrupts in `ticks`");
    assert!(taken > 0, "the handler took the timer's interrupts");
    assert_eq!(
        exception_entries(&run),
        i64::from(taken),
        "one exception entry per interrupt taken"
    );
}

#[test]
fn the_model_profile_of_tim_dma_is_the_same_in_every_tier() {
    let run = check(TIM_DMA);
    assert!(
        calls_ending(&run, "settle", "commit") > 0,
        "outputs changed: {:?}",
        models(&run)
    );
}

/// Profiling changes nothing the run can see: the time reached and the counters are those of the run without it.
#[test]
fn the_model_profile_changes_nothing_the_run_can_see() {
    for elf in [S3_TIMER, TIM_DMA] {
        for tiering in tiers() {
            let plain = run(elf, tiering, false);
            let profiled = run(elf, tiering, true);
            assert_eq!((plain.0, plain.1), (profiled.0, profiled.1), "{tiering:?}");
        }
    }
}
