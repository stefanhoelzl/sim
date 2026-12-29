# Feature 2a: one call from generated code into Rust

Status: built (2026-12-29), its architecture [decided](#decisions) by the human. The unit tests are in
`crates/sim/tests/unit/block.rs`, since a call names an architecture and the crate's own tests have none. No benchmark
takes a path that calls a state function, so the benchmarks don't show its cost. Milestone:
[floating point](README.md#the-call-into-rust).

Oracle tests: the exception tests, the ISA vectors, and the benchmarks' cycle counts of today, all unchanged.

## Goal
Generated code calls a Rust function by name, and `rare` goes. Done when:
- no `rare` is left as a call, a trait method, or a field of `Layout`;
- the two exception decisions are two functions, each called where the code needs it;
- every existing test passes with no expected value changed, the benchmarks stay within 2 %, and `./x gate` passes.

## Public API
None. Crate interfaces of `sim::exec`:

```rust
/// Calls `f` with the state and `arg`, the map's registers a call doesn't keep saved around it. The code stores into
/// the state what `f` reads of the map's registers before it, and loads what `f` writes of them after it.
pub fn call_state<I: Translate>(&mut self, f: extern "C" fn(&mut I::State, u32), arg: u32);
```

Feature 2b adds its sibling for values, over the same saving of registers, with its first user:

```rust
/// Calls `f` with the values of `args`; its result is in rax. It reaches no state.
pub fn call_value(&mut self, f: extern "C" fn(u32, u32, u32, u32) -> u64, args: [Arg; 4]);
```

## How
- **The code calls the function itself.** An `extern "C" fn(&mut Armv8mState, u32)` takes the state's address in rdi,
  which is what the code holds in `BlockOut::STATE`, and `arg` in esi. Defining one is safe Rust, and the compiler's FFI
  lints accept it, also with a trait object in the state (tried with the pinned 1.99.0). So the call needs no
  trampoline: `rare_path` and its `unsafe` block (`crates/sim-engine/src/native.rs:1456`) go, with `Layout::rare` and
  `Translate::rare`.
- **Why the reference is sound** is what `rare_path`'s `// SAFETY:` says today, and each half keeps a place:
  - The engine's: the pointer is the live state's, no reference to the state is alive while the code runs, and no access
    helper runs inside a state call. The `// SAFETY:` of the `unsafe` block in `enter`, which runs the code (`:486`),
    gains it.
  - The architecture's: `Translate`'s `# Safety` gains the rule that a function called with the state is one of its own
    `State` and reads and writes only the state, which `Translate::rare`'s text says today. The `// SAFETY:` of
    `unsafe impl Translate for Armv8m` (`crates/sim-arch-armv8m/src/translate/mod.rs:744`) says how the emitter keeps
    it: `decide` stores the map before the call and loads it after.
- **What keeps another state's function out** is the type: a call names its architecture, `call_state::<Armv8m>(f,
  arg)`, and a function of another state doesn't compile there, nor does a call that names none.
- **The two functions** in `crates/sim-arch-armv8m/src/exceptions.rs` replace `rare` (`:56`) and its choice by `kind`:
  `take_exception(state, 0)`, today's `take`, at `translate/exception.rs:186` and `:200`; and
  `exception_return(state, exc_return)`, today's `returned`, at `:473`. Every state function takes one `u32`, and one
  that has no use for it ignores it. The wrapper `Emitter::rare_path` (`:212`), which stores and loads the map and tests
  for lockup, becomes `Emitter::decide(f, arg)`.
- **A panic** in such a function aborts, as in `rare_path`, which is `extern "C"` too.
- **The code of a block** changes in the called address alone.

## Tests that decide "done"
- New unit tests of `BlockOut::call_state`, after `a_call_of_the_access_keeps_the_stack_aligned`
  (`crates/sim/src/exec/block.rs:2018`): the registers saved around the call, the stack's alignment for an odd and an
  even count of them, and the arguments.
- A compile-fail test in `crates/sim/tests/compile/fail/`: a function of another state passed to `call_state`.
- The existing exception tests, unchanged.
- One run of `./x memcheck` on the exception tests, which runs the generated call.

## Risks
- **The addresses in the code** are the functions' own, so two builds of sim write other bytes. That holds for
  `rare_path`'s address today.
- **Miri** can't run generated code, so no Miri run covers the call, as none covers `rare_path` today.

## Mechanisms added, each with what it replaces
- `BlockOut::call_state`: replaces `BlockOut::rare`, `Translate::rare`, `Layout::rare`, and the engine's `rare_path`.
- `Emitter::decide`: replaces `Emitter::rare_path`.

## What it deletes
`rare` with its `kind`, `TAKE` (`exceptions.rs:30`), and one `unsafe` block of the engine. The texts that describe the
old call change with it: the module docs of `exceptions.rs` and `translate/exception.rs`, `EXC_RETURN_PREFIX`'s doc,
`translate/mod.rs:806`, and `specs/architecture/interrupts.md:105` and `:284`.

## Decisions
- **No trampoline** (the human, 2026-12-29). The milestone's first design kept one in `sim-engine`. Without it there
  is one `unsafe` block less and one mechanism for state and value functions.
  The price: the argument for its soundness no longer stands in one place, at the call's own `unsafe` block, but in
  `Translate`'s contract and at the engine's `enter`.
- **The coding guidelines change** (the human, 2026-12-29): "calls into Rust" joins the rules that `Translate`'s
  `# Safety` states, "registers, stack, memory, exits", in the section "unsafe".
