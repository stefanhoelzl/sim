//! An exact test of an `HCLK` (processor clock) switch: DWT `CYCCNT`, `SysTick` and the CPU position at the switch
//! instant and after it, with no tolerance (timelines.md "One source per clock", ports.md "Clock ports").

use sim_machine::{Handle, Machine, Memory, ProbeId};
use sim_periph::{Instant, SimDuration};
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

use crate::desc::TestBoard;
use crate::support::{DEV, FLASH};

use mux::Mux;

/// The processor clock's mux: 100 MHz while its `REG` holds 0, else 50 MHz; it stamps the instant of each write.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
mod mux {
    use sim_periph::time::Stamp;
    use sim_periph::{Clock, FieldWrite, Instant, State};

    use crate::models::hz;

    /// The mux's description.
    pub struct Mux {}

    struct Model {
        sel: State<u32>,
        /// The instant of the last write.
        wrote_at: Stamp,
    }

    impl Model {
        /// 100 MHz at `sel` 0, else 50 MHz.
        #[continuous]
        pub fn out(&self) -> Clock {
            hz(if *self.sel == 0 {
                100_000_000
            } else {
                50_000_000
            })
        }

        #[read(REG.V)]
        fn sel_read(&self) -> u32 {
            *self.sel
        }

        #[write(REG.V)]
        fn sel_written(&mut self, req: FieldWrite<MuxReg, u32>) {
            *self.sel = req.written();
            self.wrote_at.record();
        }
    }

    impl Model {
        /// The instant of the last write, in ps.
        pub(crate) fn wrote_at_ps(&self) -> u64 {
            self.wrote_at.map_or(0, Instant::as_ps)
        }
    }
}

const DEMCR: u32 = 0xE000_EDFC;
const DWT_CTRL: u32 = 0xE000_1000;
const DWT_CYCCNT: u32 = 0xE000_1004;
const SYST_CSR: u32 = 0xE000_E010;
const SYST_RVR: u32 = 0xE000_E014;
const SYST_CVR: u32 = 0xE000_E018;
const RELOAD: u32 = 0x00FF_FFFF;

/// What the sampler saw: `(ps, CYCCNT, SysTick CVR)`.
type Seen = (u64, u32, u32);

/// Starts `CYCCNT` and `SysTick` (processor clock) when attached; at each instant of its plan (ps, ascending)
/// it samples them, and at `switch_at` it writes the mux (switch to 50 MHz) between two samples.
#[derive(Debug, Default)]
struct Sampler {
    plan: Vec<u64>,
    switch_at: Option<u64>,
    seen: Vec<Seen>,
}

fn word(t: &mut dyn DebugAccess, a: u32) -> u32 {
    let mut b = [0; 4];
    t.read(Addr::new(a), &mut b).unwrap();
    u32::from_le_bytes(b)
}

fn store(t: &mut dyn DebugAccess, a: u32, v: u32) {
    t.write(Addr::new(a), &v.to_le_bytes()).unwrap();
}

impl Sampler {
    fn sample(&mut self, t: &mut dyn DebugAccess) {
        let at = t.now().as_ps();
        self.seen.push((at, word(t, DWT_CYCCNT), word(t, SYST_CVR)));
    }

    fn next(&self, t: &mut dyn DebugAccess) {
        let now = t.now().as_ps();
        if let Some(&at) = self.plan.iter().find(|&&at| at > now) {
            t.wake_at(Instant::from_ps(at));
        }
    }
}

impl Probe for Sampler {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => {
                store(t, DEMCR, 1 << 24);
                store(t, DWT_CTRL, 1);
                store(t, SYST_RVR, RELOAD);
                store(t, SYST_CSR, 0b101);
                self.next(t);
            }
            DebugEvent::Wake => {
                self.sample(t);
                if self.switch_at == Some(t.now().as_ps()) {
                    store(t, DEV, 1);
                    self.sample(t);
                }
                self.next(t);
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

/// A core running `b .`, with `cpu_switch` after a store to the mux.
fn image(cpu_switch: bool) -> Vec<u8> {
    let entry = FLASH + 0x11;
    let mut code: Vec<u16> = Vec::new();
    if cpu_switch {
        code.extend([0x2040, 0x0600, 0x2101]); // movs r0,#0x40; lsls r0,r0,#24; movs r1,#1
        code.extend([0xBF00; 8]);
        code.push(0x6001); // str r1,[r0]
    }
    code.extend([0xBF00; 300]);
    code.push(0xE7FE); // b .
    let mut bytes: Vec<u8> = [0x2001_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    bytes.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    bytes
}

struct Testbed {
    m: Machine,
    probe: ProbeId,
    mux: Handle<Mux>,
}

fn testbed(cpu_switch: bool, sampler: Sampler) -> Testbed {
    let mut d = TestBoard::new();
    let mux = d.mapped("mux", Mux::default(), DEV, 4);
    mux.out().to(d.cpu.processor_clock());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    let probe = d.probe(sampler);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &image(cpu_switch)));
    let mux = mux.handle(&m);
    Testbed { m, probe, mux }
}

/// Cycle periods before and after the switch (100 MHz, 50 MHz), in ps.
const OLD: u64 = 10_000;
const NEW: u64 = 20_000;

/// Cycles the processor clock completed by `t`, with the switch to the slow clock at `t_sw` (a change starts
/// a new anchor at its instant: the partial cycle restarts at the new speed, timelines.md "Anchors and continuation").
fn completed(t: u64, t_sw: u64) -> u32 {
    let n = if t < t_sw {
        t / OLD
    } else {
        t_sw / OLD + (t - t_sw) / NEW
    };
    u32::try_from(n).unwrap()
}

/// `SysTick` counts down one per completed processor-clock cycle from the reload value; the first cycle loads
/// it (CVR reads 0 before that) [DDI0553 rB.z `SYST_CVR`].
fn cvr(completed: u32) -> u32 {
    completed.checked_sub(1).map_or(0, |n| RELOAD - n)
}

/// What the machine must show at `t`: `(CYCCNT, SYST_CVR)`.
fn expect(t: u64, t_sw: u64) -> (u32, u32) {
    let c = completed(t, t_sw);
    (c, cvr(c))
}

/// The CPU position (`Machine::cpu_cycles`, never behind now) of a core executing one-cycle instructions at `t`, where
/// an event is due (a sample): the core makes its accesses at `t` before the event (model.md "The order of actions in
/// one instant"), so it has started every cycle that starts at or before `t`, the one starting at `t` too.
fn position(t: u64, t_sw: u64) -> u64 {
    u64::from(completed(t, t_sw)) + 1
}

/// Runs a probe-driven switch at `t_sw`, sampling `CYCCNT` and `SysTick` at `offsets` (ps from `t_sw`) and,
/// when `split`, ending a `run_for` at each of them to read the CPU position.
fn probe_driven(t_sw: u64, offsets: &[i64], split: bool) {
    let mut plan: Vec<u64> = offsets
        .iter()
        .map(|o| t_sw.checked_add_signed(*o).unwrap())
        .collect();
    plan.push(t_sw);
    plan.sort_unstable();
    plan.dedup();
    let sampler = Sampler {
        plan: plan.clone(),
        switch_at: Some(t_sw),
        seen: Vec::new(),
    };
    let mut r = testbed(false, sampler);
    let end = *plan.last().unwrap();
    if split {
        let mut last = 0;
        for &at in &plan {
            r.m.run_for(SimDuration::from_ps(at - last)).unwrap();
            last = at;
            assert_eq!(r.m.now().as_ps(), at);
            assert_eq!(
                r.m.cpu_cycles().get(),
                position(at, t_sw),
                "CPU position at {at} ps (switch at {t_sw} ps)"
            );
        }
    } else {
        r.m.run_for(SimDuration::from_ps(end)).unwrap();
    }
    assert_eq!(r.m.model(r.mux).wrote_at_ps(), t_sw);
    let seen = &r.m.probe::<Sampler>(r.probe).unwrap().seen;
    assert_eq!(
        seen.len(),
        plan.len() + 1,
        "one sample per instant, two at the switch"
    );
    for &(at, cyccnt, systick) in seen {
        assert_eq!(
            (cyccnt, systick),
            expect(at, t_sw),
            "CYCCNT and SysTick at {at} ps (switch at {t_sw} ps, split {split})"
        );
    }
}

/// Offsets (ps) around a switch: before it, at it, one ps after, inside the first slow cycle, at its end and
/// beyond.
const AROUND: [i64; 14] = [
    -10_000, -1, 1, 5_000, 10_000, 19_999, 20_000, 20_001, 39_999, 40_000, 60_000, 100_000,
    100_001, 1_000_000,
];

#[test]
fn a_switch_on_a_cycle_boundary_is_exact_for_cyccnt_systick_and_the_cpu_position() {
    for split in [false, true] {
        probe_driven(100_000, &AROUND, split);
    }
}

#[test]
fn a_switch_inside_a_cycle_restarts_the_partial_cycle_at_the_new_speed() {
    for split in [false, true] {
        probe_driven(105_000, &AROUND, split);
    }
}

#[test]
fn a_switch_written_by_the_core_is_exact_too() {
    let grid: Vec<u64> = (1..=100).map(|k| k * 2_500).collect();
    let sampler = Sampler {
        plan: grid.clone(),
        switch_at: None,
        seen: Vec::new(),
    };
    let mut r = testbed(true, sampler);
    let mut cpu = Vec::new();
    let mut last = 0;
    for &at in &grid {
        r.m.run_for(SimDuration::from_ps(at - last)).unwrap();
        last = at;
        cpu.push((at, r.m.cpu_cycles().get()));
    }
    let t_w = r.m.model(r.mux).wrote_at_ps();
    assert!(
        t_w > 0 && t_w.is_multiple_of(OLD) && t_w < 200_000,
        "the store wrote the mux on a cycle boundary of the old clock, at {t_w} ps"
    );
    for &(at, cyccnt, systick) in &r.m.probe::<Sampler>(r.probe).unwrap().seen {
        assert_eq!(
            (cyccnt, systick),
            expect(at, t_w),
            "CYCCNT and SysTick at {at} ps (store at {t_w} ps)"
        );
    }
    // The store takes two cycles from its access on, at the new clock (the new anchor is at the access); the
    // NOPs after it take one new cycle each. A sample is due at every `at`, and the core makes its accesses at `at`
    // before it: every instruction that starts at or before `at` has run.
    let n = t_w / OLD;
    for (at, got) in cpu {
        let want = if at < t_w {
            at / OLD + 1
        } else {
            n + 2.max((at - t_w) / NEW + 1)
        };
        assert_eq!(got, want, "CPU position at {at} ps (store at {t_w} ps)");
    }
}
