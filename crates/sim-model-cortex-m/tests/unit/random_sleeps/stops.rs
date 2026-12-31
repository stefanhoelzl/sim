//! The random chips with halts: a BKPT in each handler of the lines and of `SysTick`, and at a halt host code that may
//! drive a line. One run, resumed past every halt, against runs split in slices; at each halt, every wake-up up to it
//! has run and none after it, and every halt, access, wake-up, and state is the same (specs/architecture/agenda.md,
//! "Guarantees").

use sim_arch_armv8m::Armv8mState;
use sim_model_cortex_m::Stop;

use super::*;

/// The machine of `seed` with a BKPT in each handler, between its access and its return.
fn halting(seed: u64) -> CortexM<Board> {
    let flash = flash(seed)
        .code(ISR[0], &[ldr(0, 4, 0x10), BKPT, 0x4770])
        .code(ISR[1], &[ldr(0, 6, 0), BKPT, 0x4770])
        .code(FLASH + 0x280, &[ldr(0, 4, 0xC), BKPT, 0x4770]);
    let mut bus = machine(seed).bus().clone();
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// A halt: the stop, what the chip had done, its next wake-up, and the core's state.
type Halt = (Stop, usize, Option<Instant>, Armv8mState);

/// The halt of `core`, whose chip stands exactly at the stop's instant: nothing is due there any more, and nothing
/// later has happened.
fn halt(core: &CortexM<Board>, stop: Stop) -> Halt {
    let (log, head) = (&core.bus().state().log, core.bus().head());
    assert!(head.is_none_or(|head| head > stop.at), "{head:?} {stop:?}");
    let last = log.last().map_or(0, |entry| entry.1);
    assert!(last <= stop.at.as_ps(), "{last} {stop:?}");
    (stop, log.len(), head, *core.state())
}

/// The core of `seed` run to `end` by calls whose deadlines `next` gives, resumed past every halt, at which host code
/// drives a line for one draw of two; and its halts.
fn run(
    seed: u64,
    end: Instant,
    mut next: impl FnMut(Instant) -> Instant,
) -> (CortexM<Board>, Vec<Halt>) {
    let (mut core, mut halts, mut host) = (halting(seed), Vec::new(), Draws::new(seed + 7));
    let mut t = Instant::from_ps(0);
    while t < end {
        t = next(t).min(end);
        core.run_until(t);
        while let Some(stop) = core.stop() {
            halts.push(halt(&core, stop));
            match host.below(8) {
                0 => core.drive(|toy| toy.dma.set(0, Digital::HIGH)),
                1 => core.drive(|toy| toy.timer.set(RAISED, Digital::HIGH)),
                2 => core.drive(|toy| toy.dma.set(0, Digital::LOW)),
                3 => core.drive(|toy| toy.timer.set(RAISED, Digital::LOW)),
                _ => {}
            }
            core.resume(stop.pc + 2).expect("a halt");
            core.run_until(t);
        }
    }
    (core, halts)
}

/// The chip of `seed` in one run and in slices: of half a cycle, a cycle, and a little more; of five and of 40 cycles,
/// about; and of drawn lengths up to eight cycles.
fn halts_alike(seed: u64) {
    let end = Instant::from_ps(END + seed);
    let (whole, halts) = run(seed, end, |_| end);
    assert!(!halts.is_empty(), "seed {seed}: a halt");
    for slice in [
        Some(3_125),
        Some(6_250),
        Some(7_000),
        Some(33_333),
        Some(250_001),
        None,
    ] {
        let mut draws = Draws::new(seed);
        let (cut, cut_halts) = run(seed, end, |t| {
            t + SimDuration::from_ps(slice.unwrap_or_else(|| 1 + draws.below(50_000)))
        });
        let label = format!("seed {seed}, slices of {slice:?}");
        let differs = halts.iter().zip(&cut_halts).position(|(a, b)| a != b);
        assert_eq!(differs, None, "{label}: the first different halt");
        assert_eq!(halts.len(), cut_halts.len(), "{label}: the halts");
        assert_eq!(cut.cycles(), whole.cycles(), "{label}");
        assert_eq!(cut.state(), whole.state(), "{label}");
        assert!(cut.bus() == whole.bus(), "{label}: the chip");
    }
}

// Every seed but the multiples of 5, whose PRIMASK keeps the core out of its handlers.
mod a_chip_that_halts_runs_alike_in_every_slicing {
    use super::halts_alike;

    sim_test_support::test_each!(halts_alike; [
        seed_1 = 1, seed_2 = 2, seed_3 = 3, seed_4 = 4, seed_6 = 6, seed_7 = 7, seed_8 = 8,
        seed_9 = 9, seed_11 = 11, seed_12 = 12, seed_13 = 13, seed_14 = 14, seed_16 = 16,
        seed_17 = 17, seed_18 = 18, seed_19 = 19, seed_21 = 21, seed_22 = 22, seed_23 = 23,
        seed_24 = 24, seed_26 = 26, seed_27 = 27, seed_28 = 28, seed_29 = 29, seed_31 = 31,
        seed_32 = 32, seed_33 = 33, seed_34 = 34, seed_36 = 36, seed_37 = 37, seed_38 = 38,
        seed_39 = 39,
    ]);
}
