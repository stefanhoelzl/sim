//! PROF1-21-no-old-api (profiling.md "Decisions": "Statistics are the recorder",
//! "Profiling is chosen at build"): the counters, statistics and windows the recorder replaced are gone from the
//! public API: `Machine::{counters, jit_stats, cache_counters}`, `Profiler::{start, stop}`, `BlockStats` with
//! `EngineConfig::with_block_stats`, `Profile::add_engine_counter`. Expected compiler output lives in
//! `tests/compile/old_api/*.stderr`; regenerate after an intended change with `TRYBUILD=overwrite`.

#[test]
fn prof1_21_no_old_api() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile/old_api/fail_*.rs");
}
