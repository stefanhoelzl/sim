# sim-test-alloc

The counting allocator of the allocation tests (coding-guidelines.md, "Runtime hygiene"): a test binary that calls
[`allocations`] links this crate, and with it the global allocator `StatsAlloc` of `stats_alloc` over the system
allocator. A test binary that doesn't call it keeps the system allocator.

`StatsAlloc` passes `alloc`, `dealloc`, `alloc_zeroed`, and `realloc` to the system allocator and counts each. A
zeroed allocation stays a `calloc`, whose untouched pages cost nothing: a translator's translation cache, reserved
zeroed, costs in a test only the pages it uses, as in the product.

```text
 any allocation ──► StatsAlloc: counts it ──► System

 allocations(f) ──► Region::new ──► f() ──► Region::change ──► allocations + reallocations
```

`allocations` reads a `Region` of the allocator's counters around `f`. The counters are the process's, not the
thread's: a measure is exact only while no other thread of the process allocates. Every runner of the workspace is
nextest, which runs each test in its own process.
