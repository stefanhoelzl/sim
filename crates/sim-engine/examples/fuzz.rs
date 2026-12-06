//! The fuzzer of the translator's cut properties, `./x fuzz SECONDS` (specs/architecture/testing.md "Concepts"):
//! random encodings, levels, and seeds of the cut tests' generator until SECONDS pass. A failure prints the line that
//! adds it to the fixed cases of tests/cuts/main.rs and exits with 1.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "the generator's helpers: each raw value is first reduced into its type's range, so its conversion can't fail"
)]

#[path = "../tests/cuts/cases.rs"]
mod cases;

use std::process::ExitCode;
use std::time::{Duration, UNIX_EPOCH};

use cases::{COUNTS, Case, Cuts};
use sim_vectors::rng::Rng;

#[expect(
    clippy::disallowed_types,
    reason = "a test tool outside the machine: it runs for SECONDS of wall time from a start seed of the clock"
)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let now = std::time::Instant::now();
    let Some((seconds, until)) =
        seconds(&args).and_then(|s| Some((s, now.checked_add(Duration::from_secs(s))?)))
    else {
        eprintln!(
            "fuzz: usage: ./x fuzz SECONDS (a whole number above 0 that the clock can count to)"
        );
        return ExitCode::FAILURE;
    };
    let start = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    let mut rng = Rng::new(start);
    let forms = cases::forms();
    let (mut count, mut retired) = (0_u64, 0_u64);
    while std::time::Instant::now() < until {
        let form = rng.pick(&forms);
        let row = COUNTS.map(|n| usize::try_from(rng.below(u32::try_from(n).unwrap())).unwrap());
        let seed = rng.next_u64();
        let planned = cases::systematic(&form, &row, seed);
        let (case, cuts) = (&planned.case, planned.cuts);
        if let Err(failure) = cases::check(case, cuts) {
            let name = format!("{} {} {row:?} {seed:#x}", form.name, form.encoding);
            eprintln!("fuzz: {name}: {failure}");
            println!("{}", line(&name, case, cuts));
            return ExitCode::FAILURE;
        }
        count += 1;
        retired += u64::from(planned.retired);
    }
    eprintln!(
        "fuzz: {count} cases in {seconds} s, {retired} of them retiring their word, no failure (start seed {start:#x})"
    );
    ExitCode::SUCCESS
}

/// The seconds of the one argument, a whole number above 0.
fn seconds(args: &[String]) -> Option<u64> {
    match args {
        [one] => one.parse().ok().filter(|&s| s > 0),
        _ => None,
    }
}

/// The entry of `FIXED` in tests/cuts/main.rs that runs `case` at `cuts` under the name `name`.
fn line(name: &str, case: &Case, cuts: Cuts) -> String {
    let hex = |values: &mut dyn Iterator<Item = String>| values.collect::<Vec<_>>().join(", ");
    let code = hex(&mut case.code.iter().map(|h| format!("{h:#06x}")));
    let registers = hex(&mut case.registers.iter().map(|r| format!("{r:#x}")));
    let s = case.system;
    format!(
        "Fixed {{ name: {name:?}, case: Case {{ code: Cow::Borrowed(&[{code}]), registers: [{registers}], flags: {:?}, \
         cap: {}, dsp: {}, system: System {{ q: {}, ge: {}, exclusive: {}, event: {}, control: {}, ipsr: {}, \
         primask: {}, basepri: {}, faultmask: {} }} }}, cuts: Cuts {{ first: {}, every: {}, last: {}, end: {}, flags: {:?} }} }},",
        case.flags,
        case.cap,
        case.dsp,
        s.q,
        s.ge,
        s.exclusive,
        s.event,
        s.control,
        s.ipsr,
        s.primask,
        s.basepri,
        s.faultmask,
        cuts.first,
        cuts.every,
        cuts.last,
        cuts.end,
        cuts.flags,
    )
}
