# Feature 1b: a counting allocator that counts per thread

Status: done (8fda904eb, gate passed). Agreed by the human (2026-12-03): our own allocator, with a named exception
to the `unsafe` rule and none of its Miri or sanitizer run (no nightly toolchain); the design read's ten findings
folded in. Milestone: [fast-tests](README.md). Follows [feature 1](counting-allocator.md).

## Goal
Feature 1's `stats_alloc` counts per process. A test's measuring thread then sees the allocations of libtest's main
thread, which records the test's thread as running while the test already measures (libtest runs every test on a
thread it spawns; nextest passes `--exact --nocapture`): `sim-engine::unit
stops::compiling_a_block_with_local_labels_allocates_nothing` counted 4 allocations in about 1 of 13 runs at a load
average of 25 (feature 2's author). `allocation-counter` counted per thread but lacked `alloc_zeroed`;
`alloc_counter` 0.0.4 and `assert_no_alloc` 1.1.2 count per thread and lack it too.

Done when `sim-test-alloc` holds its own global allocator that counts per thread and forwards `alloc`, `dealloc`,
`alloc_zeroed`, and `realloc` to `System`; `stats_alloc` is gone; `allocations(f)` keeps its signature and counts the
allocations and reallocations `f` makes on the calling thread; and `./x gate` passes.

## The change
- crates/sim-test-alloc/src/lib.rs: `struct Counting;` with `unsafe impl GlobalAlloc`; `alloc`, `alloc_zeroed`, and
  `realloc` add 1 to a thread-local `Cell<usize>` with `wrapping_add` (an allocator must not unwind, and the tests
  build with overflow checks), `dealloc` counts nothing; each calls the same method of `System` with the same
  arguments, in an `unsafe {}` block of its own with its `// SAFETY:` (the caller's `GlobalAlloc` contract passes to
  `System` unchanged), as `unsafe_op_in_unsafe_fn` and `undocumented_unsafe_blocks` require. The impl's `// SAFETY:`
  also says why touching the cell inside the allocator is sound: a const-initialized `Cell<usize>` lives in native
  TLS, so its first access allocates nothing and can't re-enter the allocator, and it has no destructor, so `with`
  can't panic during a thread's teardown. `#[global_allocator] static ALLOCATOR: Counting`. `allocations(f)` reads the
  cell before and after `f`.
- `#![forbid(unsafe_code)]` becomes `#![deny(unsafe_code)]` with `#[expect(unsafe_code, reason = ...)]` at the impl,
  as sim-isa-armv8m does at translate/mod.rs:505-519.
- `resident()` (sim-engine tests/unit/main.rs:655-660) moves into `sim-test-alloc`; sim-engine's lazy-cache test calls
  it from there.
- coding-guidelines.md "unsafe": a second named exception, the test-only `sim-test-alloc`'s one `unsafe impl
  GlobalAlloc`, which only forwards to `System`; :130 ("names its sanitizer or Miri run") says that this exception has
  none, since both need a nightly toolchain the project doesn't use, and its tests cover each method (the human).
  "Runtime hygiene" (:146-148) says the counter is `sim-test-alloc`'s and counts per thread.
- The texts that name `stats_alloc` or per-process counting follow: the crate's Cargo.toml (its description :3, the
  dependency :10), README.md, the doc comment of `allocations` (lib.rs:25-28), and the root Cargo.toml's comment
  (:98-99). Root Cargo.toml and Cargo.lock lose `stats_alloc`. `FAILED_APPROACHES.md`: the per-process counter's
  flake, with its numbers, beside feature 1's entry.

## Public API
None: a test-only crate.

## Tests that decide "done"
- sim-test-alloc's tests: a zeroed allocation counts 1 and its pages stay untouched (`resident()` under 1 MiB more
  after a `vec![0_u8; 32 << 20]`); a reallocation counts exactly 1 (tests.rs:68, `== 1`); nothing counts 0; another
  thread's allocation counts 0: a thread started before `f` (`std::thread::scope`), and `f` waits on a start barrier,
  then on a done barrier the thread reaches only after its `black_box`ed allocation, so the allocation falls between
  the two reads; with a per-process counter the test fails.
- `cargo nextest run -p sim-engine -E 'test(=stops::compiling_a_block_with_local_labels_allocates_nothing)'
  --stress-count 300` passes at a load average above 20 (made by a parallel build); the load and the result go into
  the report. Feature 1's tests and both mutation checks fail as before.
- `./x gate`.
