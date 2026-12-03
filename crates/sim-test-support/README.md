# sim-test-support

The support of the workspace's tests: the counting allocator of the allocation tests, and `test_each!`.

The counting allocator (coding-guidelines.md, "Runtime hygiene"): a test binary that calls
[`allocations`] links this crate, and with it its global allocator, the system allocator counted per thread. A test
binary that doesn't call it keeps the system allocator.

The allocator passes `alloc`, `dealloc`, `alloc_zeroed`, and `realloc` to the system allocator, and counts each
`alloc`, `alloc_zeroed`, and `realloc` in a counter of the calling thread. A zeroed allocation stays a `calloc`, whose
untouched pages cost nothing: a translator's translation cache, reserved zeroed, costs in a test only the pages it
uses, as in the product; the `memory-stats` crate reads the resident memory that shows those pages.

```text
 any allocation ──► the allocator: counts it in the thread's counter ──► System

 allocations(f) ──► read the counter ──► f() ──► read the counter ──► the difference
```

`allocations` reads the calling thread's counter around `f`, so another thread's allocations don't count: libtest's
main thread, which allocates while a test runs on the thread it spawned, leaves a measure exact. The allocator is
the crate's one `unsafe` code, a named exception of coding-guidelines.md, "unsafe".

The crate also holds [`test_each!`], which the sweeps of the engine's and the ISA's tests share: a test per value of a
sweep's domain, or per combination of two domains, named by its values, so that the tests cover the domain by
construction and each runs one combination's share of the sweep's time.
