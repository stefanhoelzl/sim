//! The runner of `./x bench` and of the translator's profile (specs/planned/vectors-and-speed/bench-tools.md,
//! overhead-profile.md), generic over the test machine: `<runner> <ELF> <MAP>` runs one benchmark on its machine as the
//! reference runner does, resuming past `BKPT #1` and `#2`, without the stop protocol; the output buffer and `r0` go to
//! `out.bin` and `r0.bin` of the working directory, and its last line of output is `stops <one character each>`, `120`
//! for a good run. The run from `BKPT #1` to `#2` is the function `window`, never inlined, which callgrind's
//! `--toggle-collect` counts alone; the whole run is `run`, the writing of the map `write_map`. At the end it writes the
//! block map as it was at `BKPT #2`, the window's blocks, to MAP: one line each,
//!
//! ```text
//! cycles <whole run> <window>
//! arena <first byte> <next free byte>
//! field <name> <offset>          every word of Armv8mState, by offset_of!; R0 to R12 as r0 to r12
//! block <start> <end> <pc> <hex bytes>
//! ```
//!
//! addresses in hex. Exit 0 after `BKPT #0` with no flush of the cache between `BKPT #1` and `#2` (a flush reuses arena
//! addresses, merging two blocks' counts), else 1; a flush outside the window, a lowered write limit's, leaves the
//! window's map whole (specs/planned/memory-access/site-layout.md, Decision 7). Each machine's runner includes this file as its module `profile` and calls its `main`:
//! `profile` with the CPU-only machine, `sim-model-bench`'s `bench-machine-profile` with the bench machine.

use core::ops::Range;
use std::fmt::Write as _;
use std::mem::offset_of;
use std::process::ExitCode;

use sim::time::Instant;
use sim_engine::__private::{BlockInfo, blocks, code_range, stats};
use sim_isa_armv8m::Armv8mState;
use sim_model_bench::cpu_only::{TestMachine, machine};
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::CortexM;

use crate::halt::{halted_at, resume_past};
use crate::results::write_results;

/// The bound of each run: far beyond any benchmark.
const BOUND: Instant = Instant::from_ps(u64::MAX / 2);

/// The words of the state the generated code reads and writes, by name, but R0 to R12.
const FIELDS: [(&str, usize); 26] = [
    ("sp", offset_of!(Armv8mState, sp)),
    ("other_sp", offset_of!(Armv8mState, other_sp)),
    ("lr", offset_of!(Armv8mState, lr)),
    ("n", offset_of!(Armv8mState, n)),
    ("z", offset_of!(Armv8mState, z)),
    ("c", offset_of!(Armv8mState, c)),
    ("v", offset_of!(Armv8mState, v)),
    ("q", offset_of!(Armv8mState, q)),
    ("ge", offset_of!(Armv8mState, ge)),
    ("itstate", offset_of!(Armv8mState, itstate)),
    ("t", offset_of!(Armv8mState, t)),
    ("ipsr", offset_of!(Armv8mState, ipsr)),
    ("primask", offset_of!(Armv8mState, primask)),
    ("basepri", offset_of!(Armv8mState, basepri)),
    ("faultmask", offset_of!(Armv8mState, faultmask)),
    ("control", offset_of!(Armv8mState, control)),
    // `StackLimits`, `repr(C)`: MSPLIM, PSPLIM, and the larger of them, a word each.
    ("msplim", offset_of!(Armv8mState, limits)),
    ("psplim", offset_of!(Armv8mState, limits) + 4),
    ("splim_larger", offset_of!(Armv8mState, limits) + 8),
    ("exclusive", offset_of!(Armv8mState, exclusive)),
    ("event", offset_of!(Armv8mState, event)),
    ("execution_state", offset_of!(Armv8mState, execution_state)),
    ("exception", offset_of!(Armv8mState, exception)),
    ("halting_debug", offset_of!(Armv8mState, halting_debug)),
    ("pc", offset_of!(Armv8mState, pc)),
    ("r", offset_of!(Armv8mState, r)),
];

/// The bench window: from `BKPT #1` to the next stop.
#[inline(never)]
fn window<M: TestMachine>(core: &mut CortexM<M>) {
    core.run_until(BOUND);
}

/// A run to its end: its cycles and the window's, its stops, one character each, the flushes between `BKPT #1` and
/// `#2`, and the block map at `BKPT #2`, the arena's range and its blocks, before the code after the window lowers a
/// write limit (specs/planned/memory-access/site-layout.md, Decision 7).
struct Ran {
    cycles: u64,
    window: u64,
    stops: String,
    flushes: u64,
    map: (Range<usize>, Vec<BlockInfo>),
}

/// The arena's range and the blocks of `core`'s translator: the block map.
fn block_map<M: TestMachine>(core: &CortexM<M>) -> (Range<usize>, Vec<BlockInfo>) {
    let translator = translator(core);
    (code_range(translator), blocks(translator))
}

/// Runs `core` to a stop other than `BKPT #1` and `#2`, through `window` after `BKPT #1`: its cycles and the
/// window's, its stops, one character each: `0`, `1`, `2` for `BKPT #0` to `#2`, else `f`; the window's flushes, and
/// the block map at `BKPT #2`, or at the end without one.
#[inline(never)]
fn run<M: TestMachine>(core: &mut CortexM<M>) -> Result<Ran, String> {
    let (mut start, mut end) = (0, 0);
    let (mut before, mut flushes) = (0, 0);
    let mut map = None;
    let mut stops = String::new();
    core.run_until(BOUND);
    loop {
        let at = halted_at(core);
        stops.push(match at {
            Some(0) => '0',
            Some(1) => '1',
            Some(2) => '2',
            _ => 'f',
        });
        let now = stats(translator(core)).flushes;
        match at {
            Some(1) => (start, before) = (core.cycles().get(), now),
            Some(2) => {
                (end, flushes) = (core.cycles().get(), now - before);
                map = Some(block_map(core));
            }
            _ => {
                return Ok(Ran {
                    cycles: core.cycles().get(),
                    window: end.saturating_sub(start),
                    stops,
                    flushes,
                    map: map.unwrap_or_else(|| block_map(core)),
                });
            }
        }
        resume_past(core)?;
        if at == Some(1) {
            window(core);
        } else {
            core.run_until(BOUND);
        }
    }
}

/// The block map of `ran`, a run of its cycles with a window of its window's cycles, written to `path`.
#[inline(never)]
fn write_map(ran: &Ran, path: &str) -> Result<(), String> {
    let (arena, blocks) = &ran.map;
    let mut map = format!(
        "cycles {} {}\narena {:x} {:x}\n",
        ran.cycles, ran.window, arena.start, arena.end
    );
    for (name, offset) in FIELDS {
        if name == "r" {
            for k in 0..13 {
                let _ = writeln!(map, "field r{k} {}", offset + 4 * k);
            }
        } else {
            let _ = writeln!(map, "field {name} {offset}");
        }
    }
    for block in blocks {
        let _ = write!(
            map,
            "block {:x} {:x} {:x} ",
            block.range.start, block.range.end, block.pc
        );
        for byte in &block.code {
            let _ = write!(map, "{byte:02x}");
        }
        map.push('\n');
    }
    std::fs::write(path, map).map_err(|e| format!("{path}: {e}"))
}

/// The run of the ELF file `elf` on the machine `M` with its block map written to `map`: Ok(true) after `BKPT #0`.
fn profile<M: TestMachine>(elf: &str, map: &str) -> Result<bool, String> {
    let bytes = std::fs::read(elf).map_err(|e| format!("{elf}: {e}"))?;
    let (mut core, image) = machine::<M>(&bytes).map_err(|e| format!("{elf}: {e}"))?;
    let ran = run(&mut core)?;
    if ran.flushes != 0 {
        return Err(format!(
            "{} flushes of the cache in the window: the block map isn't whole",
            ran.flushes
        ));
    }
    write_map(&ran, map)?;
    write_results::<M>(&core, &image)?;
    println!(
        "cycles {} window {}\nstops {}",
        ran.cycles, ran.window, ran.stops
    );
    Ok(ran.stops.ends_with('0'))
}

/// The runner `name` on the machine `M`: its command line, its run, and its exit code.
pub(crate) fn main<M: TestMachine>(name: &str) -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [_, elf, map] => profile::<M>(elf, map),
        _ => Err(format!("usage: {name} <ELF> <MAP>")),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{name}: {e}");
            ExitCode::FAILURE
        }
    }
}
