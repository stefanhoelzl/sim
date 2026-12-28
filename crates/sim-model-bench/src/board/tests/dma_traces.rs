//! The C model's seeded traces of `BenchDma` and the peripherals that pace it, `tests/data/dma-traces.txt`, replayed:
//! `tools/bench/peripherals/dma_traces.c` makes them, and `./x test-tools tools/bench` checks that the file is its
//! output. The C model has another author, so every read, word, line, and count is checked against an independent
//! reading of the specification.

use sim::memory::{Bus, Transfer, Width};

use super::cases::{counts, lines};
use super::{at, bus, read, write};
use crate::BenchMachine;
use crate::cpu_only::SRAM;

/// A replay: its machine, and the cycle of its last access.
struct Replay {
    machine: Bus<BenchMachine>,
    now: u64,
}

impl Replay {
    fn new() -> Self {
        Self {
            machine: bus(),
            now: 0,
        }
    }

    /// The access of `line`, whose cycle is its second field: the value that it gave in the C model and the one that it
    /// gives here, where it gives one.
    fn access(&mut self, line: &[&str]) -> Option<(u32, u32)> {
        let hex = |k: usize| u32::from_str_radix(line[k], 16).expect("a word of the trace");
        self.now = line[1].parse().expect("a cycle of the trace");
        let c = self.now;
        match line[0] {
            "W" => {
                write(&mut self.machine, c, hex(2), hex(3)).expect("the window takes a word");
                None
            }
            "C" => {
                self.machine.wake(at(c));
                let word = Transfer::new(hex(2), Width::W32).expect("an aligned word");
                self.machine
                    .write(word, hex(3), || at(c))
                    .expect("the RAM answers");
                None
            }
            "R" => {
                let value = read(&mut self.machine, c, hex(2)).expect("the window answers");
                Some((hex(3), value))
            }
            "M" => {
                self.machine.wake(at(c));
                let value = self.machine.fetch(hex(2), Width::W32);
                Some((hex(3), value.expect("the RAM answers")))
            }
            "L" => Some((hex(2), lines(&mut self.machine, c))),
            other => panic!("not a line of a trace: {other}"),
        }
    }

    /// The line `text` of a trace, at `place`, its name and the line's number: a word of memory, an access, or the counts at the end.
    fn line(&mut self, text: &str, place: (&str, usize)) {
        let fields: Vec<&str> = text.split(' ').collect();
        match fields[0] {
            "S" => self.store(&fields),
            "E" => {
                let want: Vec<u64> = fields[1..]
                    .iter()
                    .map(|n| n.parse().expect("a count"))
                    .collect();
                assert_eq!(
                    counts(&self.machine, self.now).kinds()[..],
                    want[..],
                    "{place:?}"
                );
            }
            _ => {
                if let Some((want, value)) = self.access(&fields) {
                    assert_eq!(value, want, "{place:?}: {text}");
                }
            }
        }
    }

    /// The word of memory of `line` before the start.
    fn store(&mut self, line: &[&str]) {
        let hex = |k: usize| u32::from_str_radix(line[k], 16).expect("a word of the trace");
        let place = (hex(1) - SRAM) as usize;
        self.machine.view_mut(SRAM).expect("the SRAM has a view")[place..place + 4]
            .copy_from_slice(&hex(2).to_le_bytes());
    }
}

/// The traces of the scenario, eight seeds, each on a new bench machine: every value the C model's.
fn replays(scenario: &str) {
    let text = include_str!("../../../tests/data/dma-traces.txt");
    let (mut replay, mut name, mut traces) = (Replay::new(), "", 0);
    for (k, line) in text.lines().enumerate() {
        if let Some(trace) = line.strip_prefix("trace ") {
            name = trace;
            if trace.split(' ').next() == Some(scenario) {
                (replay, traces) = (Replay::new(), traces + 1);
            }
            continue;
        }
        if name.split(' ').next() == Some(scenario) {
            replay.line(line, (name, k + 1));
        }
    }
    assert_eq!(traces, 8, "the traces of {scenario}");
}

sim_test_support::test_each!(replays; [
    a_channel_by_software = "software",
    a_channel_that_receives = "receives",
    a_channel_that_receives_from_the_wire = "receives-wired",
    a_channel_that_sends = "sends",
    a_channel_on_wraps = "wraps",
    circles = "circles",
    circles_on_the_wire = "circles-wired",
    lists = "lists",
    lists_on_the_wire = "lists-wired",
    two_channels_on_one_request = "shared",
    two_channels_over_the_wire = "wire",
    errors = "errors",
    all_channels = "all",
    all_channels_on_the_wire = "all-wired",
    the_2d_unit = "unit",
    odd_blocks_and_registers = "odd",
]);

/// The file holds these 16 scenarios, and no other.
#[test]
fn every_trace_is_of_a_scenario_that_a_test_replays() {
    let text = include_str!("../../../tests/data/dma-traces.txt");
    let traces = text.lines().filter(|line| line.starts_with("trace "));
    assert_eq!(traces.count(), 16 * 8);
}
