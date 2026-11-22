//! A front-end's reads at the end of a run go through a probe, as GDB's do (debug.md): the front-end logs a host
//! request to its probe after the run and runs the machine for no time, so the probe reads in its `on_event` and
//! keeps the words, which the front-end then takes from `Machine::probe`. The zero-length run delivers the request
//! at the run's end instant and moves no time; a probe read has the bus's effects, so a read action runs.

use sim_machine::{Composite, EngineConfig, Exit, ProbeId};
use sim_periph::SimDuration;
use sim_types::{Addr, DebugAccess, DebugEvent, MemFault, Probe, ProbeAction};

use crate::support::*;

/// `CR` (0x0) stores its word, `VIEW` (0x4) reads `CR` inverted through a `&self` read method, and `ACT` (0x8)
/// reads `pending` and clears it through a `&mut self` read method (an action).
macro_rules! gauge_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x1234_5678 { V @ 0:32 rw; }
            VIEW @ 0x4 reset 0x0 { V @ 0:32 ro; }
            ACT @ 0x8 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A model with a storage register, a read view, and a read action.
#[sim_regs_macro::model(regs = gauge_regs)]
pub mod gauge {
    use sim_periph::State;

    /// The gauge's description.
    pub struct Gauge {}

    struct Model {
        #[default(7)]
        pending: State<u32>,
    }

    impl Model {
        #[read(VIEW.V)]
        fn view(&self) -> u32 {
            !*self.cr.v
        }

        #[read(ACT.V)]
        fn take(&mut self) -> u32 {
            let pending = *self.pending;
            *self.pending = 0;
            pending
        }
    }
}

use gauge::Gauge;

/// The gauge as a part of the test description.
#[derive(Composite)]
struct Gauges {
    gauge: Gauge,
}

/// Where the gauge's registers are.
const GAUGE: u32 = 0x4000_2000;
const CR: u32 = GAUGE;
const VIEW: u32 = GAUGE + 0x4;
const ACT: u32 = GAUGE + 0x8;

/// The request that makes a [`Reader`] read its words.
const READ: &[u8] = b"read";

/// The words of one read: the time in ps, then each word or its fault.
type Words = (u64, Vec<Result<u32, MemFault>>);

/// A probe that reads its words at each [`READ`] request and keeps them.
#[derive(Debug)]
struct Reader {
    addrs: Vec<u32>,
    reads: Vec<Words>,
}

impl Probe for Reader {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::HostRequest(bytes) => {
                assert_eq!(bytes, READ, "the only request");
                let words = self.addrs.iter().map(|&a| t.read_word(a)).collect();
                self.reads.push((t.now().as_ps(), words));
                ProbeAction::Continue
            }
            _ => ProbeAction::Pass,
        }
    }
}

/// The test machine running the busy loop, the gauge at [`GAUGE`], and a [`Reader`] of `addrs`.
fn machine(addrs: &[u32]) -> (Testbed, ProbeId) {
    let mut id = None;
    let r = testbed_with(BUSY, EngineConfig::default(), |d, _| {
        let gauge = Gauge::default();
        d.bus.output(GAUGE..GAUGE + 0x400).to(&gauge);
        d.add("g", Gauges { gauge });
        id = Some(d.probe(Reader {
            addrs: addrs.to_vec(),
            reads: Vec::new(),
        }));
    });
    (r, id.unwrap())
}

/// The reads of the machine's [`Reader`].
fn reads(r: &Testbed, id: ProbeId) -> &[Words] {
    &r.m.probe::<Reader>(id).unwrap().reads
}

/// Logs a read request and runs the machine for no time.
fn read_now(r: &mut Testbed, id: ProbeId) {
    r.m.host_request(id, READ);
    assert_eq!(r.m.run_for(SimDuration::ZERO).unwrap(), Exit::TimeReached);
}

#[test]
fn a_zero_length_run_delivers_a_request_logged_after_a_run_at_its_end() {
    let (mut r, id) = machine(&[]);
    assert_eq!(r.m.run_for(us(3)).unwrap(), Exit::TimeReached);
    let (end, cycles) = (r.m.now(), r.m.cpu_cycles());
    r.m.host_request(id, READ);
    assert!(reads(&r, id).is_empty(), "logged, not delivered yet");
    assert_eq!(r.m.run_for(SimDuration::ZERO).unwrap(), Exit::TimeReached);
    assert_eq!(reads(&r, id), [(end.as_ps(), Vec::new())], "at the end");
    assert_eq!(
        (r.m.now(), r.m.cpu_cycles()),
        (end, cycles),
        "no time moved"
    );
    assert_eq!(r.m.input_log().position(), 1, "the request is logged");
}

#[test]
fn a_probe_reads_a_register_a_view_and_memory_at_the_end_of_a_run() {
    let (mut r, id) = machine(&[CR, VIEW, SRAM + LOOPS, 0x6000_0000]);
    assert_eq!(r.m.run_for(us(3)).unwrap(), Exit::TimeReached);
    let loops = r.word(LOOPS);
    assert!(loops > 0, "the loop ran");
    read_now(&mut r, id);
    let unmapped = Err(MemFault {
        addr: Addr::new(0x6000_0000),
    });
    assert_eq!(
        reads(&r, id)[0].1,
        [Ok(0x1234_5678), Ok(!0x1234_5678), Ok(loops), unmapped],
        "the storage word, the view, the loop count, a fault"
    );
}

#[test]
fn a_probe_read_of_a_read_action_runs_the_action() {
    let (mut r, id) = machine(&[ACT]);
    assert_eq!(r.m.run_for(us(1)).unwrap(), Exit::TimeReached);
    read_now(&mut r, id);
    read_now(&mut r, id);
    let words: Vec<_> = reads(&r, id).iter().map(|(_, w)| w.clone()).collect();
    assert_eq!(
        words,
        [[Ok(7)], [Ok(0)]],
        "the first read ran the action, which cleared the word"
    );
}

#[test]
fn a_second_read_at_the_same_instant_gives_the_same_words() {
    let (mut r, id) = machine(&[CR, VIEW, SRAM + LOOPS]);
    assert_eq!(r.m.run_for(us(2)).unwrap(), Exit::TimeReached);
    read_now(&mut r, id);
    read_now(&mut r, id);
    let [first, second] = reads(&r, id) else {
        panic!("two reads");
    };
    assert_eq!(first, second, "the same instant and the same words");
    assert_eq!(r.m.now().as_ps(), first.0, "time stood");
}
