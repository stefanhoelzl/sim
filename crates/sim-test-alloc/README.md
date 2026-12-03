# sim-test-alloc

The counting allocator of the allocation tests (coding-guidelines.md, "Runtime hygiene"): a test binary that calls
[`allocations`] links this crate, and with it its global allocator, the system allocator counted per thread. A test
binary that doesn't call it keeps the system allocator.

The allocator passes `alloc`, `dealloc`, `alloc_zeroed`, and `realloc` to the system allocator, and counts each
`alloc`, `alloc_zeroed`, and `realloc` in a counter of the calling thread. A zeroed allocation stays a `calloc`, whose
untouched pages cost nothing: a translator's translation cache, reserved zeroed, costs in a test only the pages it
uses, as in the product. [`resident`] reads the process's resident memory, which shows those pages.

```text
 any allocation ──► the allocator: counts it in the thread's counter ──► System

 allocations(f) ──► read the counter ──► f() ──► read the counter ──► the difference
```

`allocations` reads the calling thread's counter around `f`, so another thread's allocations don't count: libtest's
main thread, which allocates while a test runs on the thread it spawned, leaves a measure exact. The allocator is
the crate's one `unsafe` code, a named exception of coding-guidelines.md, "unsafe".
