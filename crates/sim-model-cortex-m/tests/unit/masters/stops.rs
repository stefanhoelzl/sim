//! A run that ends by a stop of the core (specs/architecture/agenda.md, "The run loop"): the master's wake-ups up to
//! the stop's instant have run when it returns, and the lines that they moved pend; the later ones wait for a resume.

use sim_test_support::allocations;

use super::*;
use crate::PS_PER_CYCLE;

/// The program that starts the master `delay` ps after its store at cycle 9, [`STORE`]: `MOVW` and `MOVT` of r1 at
/// cycle 7, the store, and at cycle 11 `nops` NOPs of a cycle each and `last`.
fn started(delay: u64, nops: usize, last: &[u16]) -> Vec<u16> {
    let delay = u32::try_from(delay).expect("a short delay");
    let start = [&mov32(1, delay)[..], &[poke(1, START)]].concat();
    [start, vec![NOP; nops], last.to_vec()].concat()
}

/// The instant of the store of [`started`], in ps.
const STORE: u64 = 9 * PS_PER_CYCLE;

/// The core whose master wakes at `wake` ps and copies into the RAM, after its stop in one run and in slices.
fn stopped(wake: u64, nops: usize, last: u16) -> CortexM<Lone> {
    halted::<Lone>(&started(wake - STORE, nops, &[last]), last, COPY)
}

/// Where the master of [`stopped`] writes: RAM that no program runs.
const COPY: u32 = RAM + 0x80;

/// Whether the interrupt 0 pends, is active, and has its line high, in the core's state.
fn held(core: &CortexM<Lined>) -> [bool; 3] {
    let i = &core.state().interrupts;
    [i.pending(0), i.active(0), i.high(0)].map(|word| word & 1 != 0)
}

/// The program that enables interrupt 0, then [`started`]: `MOVW` and `MOVT` of r2 at cycle 7, `MOVS r3, #1`, and the
/// store to `NVIC_ISER0` [DDI0553 rB.z §D1.2.186 p.1770] take 5 cycles and 6 halfwords, so the start's store is at
/// cycle 14.
fn enabled(delay: u64, last: &[u16]) -> Vec<u16> {
    let enable = [&mov32(2, 0xE000_E100)[..], &[0x2301, str(3, 2, 0)]].concat();
    [enable, started(delay, 0, last)].concat()
}

/// Around a BKPT from cycle 13, 81 250 ps, to the halt at 87 500 ps: a wake-up at or before the halt's instant has run
/// and copied at the return, one 1 ps after it waits in the agenda.
#[test]
fn a_master_due_up_to_the_halt_has_run_at_it() {
    for wake in [81_249, 81_250, 81_251, 87_499, 87_500, 87_501] {
        let core = stopped(wake, 2, BKPT);
        assert_eq!(core.stop().map(|stop| stop.at), Some(at(14)), "{wake}");
        let copied = core.bus().fetch(COPY, Width::W16);
        let got = (&core.bus().state().wakes[..], copied, core.bus().head());
        let want = if wake <= 87_500 {
            (&[wake][..], Ok(u32::from(MOVS_7)), None)
        } else {
            (&[][..], Ok(0), Some(Instant::from_ps(wake)))
        };
        assert_eq!(got, want, "{wake}");
    }
}

/// One wake-up, at 100 001 ps, and a BKPT after 0 to 23 NOPs, at cycles 11 to 34: at every placement the halt has made
/// the wake-up or lies before it.
#[test]
fn no_placement_of_the_bkpt_lacks_a_wake_up() {
    for nops in 0..24 {
        let core = stopped(100_001, nops, BKPT);
        let halt = at(12 + nops as u64);
        assert_eq!(core.stop().map(|stop| stop.at), Some(halt));
        let woken = !core.bus().state().wakes.is_empty();
        assert_eq!(woken, halt.as_ps() >= 100_001, "{nops} NOPs");
    }
}

/// A lockup: a UDF (T1, §C2.4.259) at cycle 11, 1 cycle, escalates to `HardFault`, an entry of 12, whose own UDF at
/// cycle 24 locks the core up at cycle 25. Every wake-up up to there, at each half cycle, has run.
#[test]
fn a_master_due_up_to_a_lockup_has_run_at_it() {
    const UDF: u16 = 0xDE00;
    let end = at(25).as_ps();
    for wake in (0..32).map(|halves| end - halves * PS_PER_CYCLE / 2) {
        let core = stopped(wake, 0, UDF);
        let stop = core.stop().map(|stop| (stop.reason, stop.at));
        assert_eq!(stop, Some((sim_arch_armv8m::Stop::Lockup, at(25))));
        assert_eq!(core.bus().state().wakes, [wake]);
    }
    let core = stopped(end + 1, 0, UDF);
    assert_eq!(core.bus().head(), Some(Instant::from_ps(end + 1)));
}

/// The BKPT at cycle 16, 100 000 ps, the 12th halfword; the master raises the line 1 ps later. The interrupt pends at
/// the halt, at cycle 17, and isn't active; the resumed core takes it before the instruction after the BKPT, the
/// frame's return address [§B3.18 p.105].
#[test]
fn a_line_raised_in_the_bkpt_pends_at_the_halt() {
    let program = enabled(12_501, &[BKPT, NOP, BKPT]);
    let mut core = halted::<Lined>(&program, BKPT, DEVICE + LINE);
    let pc = CODE + 22;
    let stop = core.stop().map(|stop| (stop.pc, stop.at));
    assert_eq!(stop, Some((pc, at(17))));
    assert_eq!(held(&core), [true, false, true]);
    core.resume(pc + 2).expect("a halt");
    core.run_until(at(1_000));
    assert_eq!(core.stop().map(|stop| stop.pc), Some(ISR));
    assert_eq!(core.bus().fetch(STACK - 8, Width::W32), Ok(pc + 2));
}

/// The same line, which host code lowers at the halt: the change comes after the master's
/// (specs/architecture/signals.md, `changes-in-order`). A call on the stopped core takes no line and changes nothing;
/// after the resume the interrupt that pended is taken, and the line is low.
#[test]
fn a_line_that_host_code_lowers_at_the_halt_stays_low() {
    let program = enabled(12_501, &[BKPT, NOP, BKPT]);
    let mut core = halted::<Lined>(&program, BKPT, DEVICE + LINE);
    assert_eq!(held(&core), [true, false, true]);
    core.drive(|toy| toy.line.set(0, Digital::LOW));
    let (state, bus) = (*core.state(), core.bus().clone());
    assert_eq!(core.run_until(at(40)), at(40));
    assert_eq!((core.state(), core.cycles().get()), (&state, 17));
    assert!(core.bus() == &bus, "the chip of a stopped core");
    core.resume(CODE + 24).expect("a halt");
    core.run_until(at(1_000));
    assert_eq!(core.stop().map(|stop| stop.pc), Some(ISR));
    assert_eq!(core.bus().state().line.values()[0], Digital::LOW);
    assert_eq!(held(&core), [false, true, false]);
}

/// The BKPT at cycle 11, 68 750 ps; at 71 250 the master writes the instruction after it, `MOVS r0, #7` for `#1`. The
/// halt shows the new halfword, and the resumed core, whose block was translated with the old one, logs 7.
#[test]
fn a_write_in_the_bkpt_into_the_code_after_it_is_run_after_the_resume() {
    let program = started(15_000, 0, &[BKPT, MOVS_1, poke(0, LOG), BKPT]);
    let mut core = halted::<Lone>(&program, BKPT, CODE + 12);
    let shown = core.bus().fetch(CODE + 12, Width::W16);
    assert_eq!(shown, Ok(u32::from(MOVS_7)));
    core.resume(CODE + 12).expect("a halt");
    core.run_until(at(1_000));
    assert_eq!(logged(&core), [7]);
}

/// A deadline at 70 000 ps, inside the instruction from 68 750 to 75 000 ps, and a wake-up at 74 000. A BKPT stops the
/// core past the deadline: the call returns the deadline, and the wake-up has run, as it has inside a NOP, whose end
/// the call returns. After the resume a call with the same deadline runs no instruction.
#[test]
fn a_deadline_inside_the_bkpt_wakes_through_the_halt() {
    let t = Instant::from_ps(70_000);
    for (last, reached) in [(BKPT, t), (NOP, at(12))] {
        let program = started(74_000 - STORE, 0, &[last, NOP]);
        let mut core = machine::<Lone>(&program, BKPT, COPY);
        assert_eq!(core.run_until(t), reached);
        let stop = core.stop().map(|stop| stop.at);
        assert_eq!(stop, (last == BKPT).then_some(at(12)));
        assert_eq!(core.bus().state().wakes, [74_000]);
        if stop.is_some() {
            core.resume(CODE + 12).expect("a halt");
        }
        assert_eq!((core.run_until(t), core.cycles().get()), (at(12), 12));
    }
}

/// A loop of the start, 12 501 ps ahead, inside the BKPT behind it, and `B` back to the store (T2, §C2.4.19): each halt
/// has made its own wake-up, and once warm neither the halt nor the resume allocates (coding-guidelines.md, "Runtime
/// hygiene").
#[test]
fn a_halt_with_a_wake_up_allocates_nothing() {
    let program = started(12_501, 0, &[BKPT, 0xE7FC]);
    let mut core = machine::<Lone>(&program, BKPT, COPY);
    core.drive(|toy| {
        toy.wakes.reserve(200);
        toy.answers.reserve(400);
    });
    let halts = |core: &mut CortexM<Lone>, from: usize, to: usize| {
        for n in from..to {
            core.run_until(at(100_000));
            assert_eq!(core.bus().state().wakes.len(), n + 1);
            core.resume(CODE + 12).expect("a halt");
        }
    };
    halts(&mut core, 0, 10);
    assert_eq!(allocations(|| halts(&mut core, 10, 110)), 0);
}
