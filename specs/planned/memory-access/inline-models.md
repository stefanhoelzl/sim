# Feature 15: models inlined into the access

Status: its public API text agreed by the human (2026-12-05); the rest of the design note follows feature 13.
Milestone: [memory-access](README.md). It builds on feature 13's frameless helper; the measurement is the study on
c2b35af76 (V1 and F+V1, `frameless-on-bus`): with the frameless helper, the bench peripherals inlined save 19 to 26
host instructions per peripheral access, against 5 to 12 with either alone, and change no other window.

## Public API
`MemoryMapped`'s doc (`crates/sim/src/memory.rs`) gets this section after its example, word for word (the human,
2026-12-05):

```rust
/// # Speed
/// A model's `read` and `write` run inside every load and store that reaches its target. A model that firmware
/// accesses often, such as a status register a driver polls or a FIFO, marks both `#[inline(always)]`, so that the
/// compiler builds them into the access: the width test and the answer then cost nothing, and the access keeps no
/// stack frame. The attribute is the model's choice. A model without it is called as a function: about 15 host
/// instructions more per access to it, and the reads of the chip's other targets keep a frame of 3 pushes as well.
/// Rare work, such as a reconfiguration, goes into a function of its own marked `#[cold]`, so that the inlined part
/// stays small; each access form the target answers holds a copy of it.
```

## Crate interface
`Target`'s doc gets:

```rust
/// Where the model's `read` and `write` are `#[inline(always)]`, `read` and `write` here name functions marked
/// `#[inline(always)]` too, not closures: a closure can't carry the attribute, and the compiler doesn't build a large
/// model in through one.
```

In this repository each `#[inline(always)]` carries `#[expect(clippy::inline_always, reason = "…")]` with its measured
reason (coding guidelines); that rule is the project's, not the public text's.
