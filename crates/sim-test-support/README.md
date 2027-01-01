# sim-test-support

The support of the tests of both workspaces: the watchdog of the unit tests, the counting allocator of the allocation
tests, `test_each!`, and `test_routes!`. Every unit-test target links it (`use sim_test_support as _;`), and with it
the watchdog and the global allocator.

The watchdog (testing.md, "Unit tests"; Linux only) holds every test to 300 ms of its thread's CPU and 30 s of wall
time: a constructor starts its thread before `main`, and a test past a limit aborts its binary with the test's name
on the standard error. Under `./x memcheck`, which sets `SIM_WATCHDOG_MEMCHECK`, and under `./x mutants`, which sets
`SIM_WATCHDOG_MUTANTS`, it holds no limit (testing.md, "Memcheck" and "Mutation testing"). Its design is the rustdoc of
its module, `watchdog`. On another host the binary says once that its tests run without their limits.

The counting allocator (coding-guidelines.md, "Runtime hygiene") is the process's global allocator: the system
allocator counted per thread, which [`allocations`] reads.

The allocator passes `alloc`, `dealloc`, `alloc_zeroed`, and `realloc` to the system allocator, and counts each
`alloc`, `alloc_zeroed`, and `realloc` in a counter of the calling thread. A zeroed allocation stays a `calloc`, whose
untouched pages cost nothing where the system allocator maps it or takes heap never used: a table allocated zeroed costs
in a test what it costs in the product; the `memory-stats` crate reads the resident memory that shows its pages.

```text
 any allocation ──► the allocator: counts it in the thread's counter ──► System

 allocations(f) ──► read the counter ──► f() ──► read the counter ──► the difference
```

`allocations` reads the calling thread's counter around `f`, so another thread's allocations don't count: libtest's
main thread, which allocates while a test runs on the thread it spawned, leaves a measure exact. The allocator and the
watchdog are the crate's `unsafe` code, named exceptions of coding-guidelines.md, "unsafe".

The crate also holds [`test_each!`], which the sweeps of the engine's and the architecture's tests share: a test per
value of a sweep's domain, or per combination of two domains, named by its values, so that the tests cover the domain by
construction and each runs one combination's share of the sweep's time.

And it holds [`test_routes!`], a test of a chip's description that each access around its windows' ends and around the
16 MB boundaries reaches the window a linear scan finds, or none ([`routes`]). It names `sim` through its caller, so
this crate takes no dependency on it.

And it holds [`wide_chip!`], the chip `Wide` of the tests of the chip's access: ten targets, each a RAM that records the
accesses it sees, whose windows reach every way the route leads an access ([`wide`]). It names `sim` through its
caller too.
