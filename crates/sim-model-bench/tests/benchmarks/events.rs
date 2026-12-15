//! The events of each sigbench kernel's ELF, checked by the pattern's whole runs (pattern.rs, check 1): one call gives
//! feature 2b's events per call (bench/firmware/sigbench/README.md, "One call of each kernel";
//! specs/planned/connections/bench-models.md, "Tests that decide done"), and the gate's build makes `MEMBENCH_CALLS`
//! calls (tools/bench/build.py's `SIGBENCH`, `MEMBENCH_SCALE` 1). Every other benchmark's models count nothing: no
//! other ELF reaches sigbench's window. The mix, a sequence of the kernels, is the kernels' lines' business.

use sim_model_bench::SigEvents;

/// Each kernel's ELF: its calls in the gate's build and its events per call, every kind the models count, in the C
/// model's order (`SigEvents::kinds`): the timers' wraps, their matches, their captures, the codes, the switches.
const PER_CALL: [(&str, u64, [u64; 14]); 5] = [
    // 9 wraps of TIM0.
    (
        "sigbench-periodic",
        1,
        [9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ),
    // 21 matches, 15 of TIM0 and 6 of TIM3, each captured (CAPSEL 1); 1 wrap of TIM0.
    (
        "sigbench-deadline",
        5,
        [1, 0, 0, 0, 15, 0, 0, 6, 15, 0, 0, 6, 0, 0],
    ),
    // 117 codes; 48 wraps of TIM0, the trigger.
    (
        "sigbench-sampling",
        1,
        [48, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 117, 0],
    ),
    // 96 captures of TIM2; 3 wraps of TIM0 and 48 of TIM1, with its 48 matches.
    (
        "sigbench-chain",
        4,
        [3, 48, 0, 0, 0, 48, 0, 0, 0, 0, 96, 0, 0, 0],
    ),
    // 4 switches, 21 wraps of TIM0, 4 of TIM3.
    (
        "sigbench-clocks",
        1,
        [21, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4],
    ),
];

/// Checks the events of the benchmark `name`'s whole run: a kernel's calls times its events per call; none for a
/// benchmark outside sigbench; the mix unchecked here.
pub(crate) fn check(name: &str, events: SigEvents) {
    if name == "sigbench" {
        return;
    }
    let expected = PER_CALL
        .iter()
        .find(|&&(kernel, ..)| kernel == name)
        .map_or([0; 14], |&(_, calls, per_call)| per_call.map(|n| n * calls));
    assert_eq!(
        events.kinds(),
        expected,
        "{name}: the events, and its calls times its events per call"
    );
}
