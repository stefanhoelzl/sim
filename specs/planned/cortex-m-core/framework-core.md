# Feature 1: the framework core and the interpreter

Status: built (R66, with the answers to both reads). Milestone: [cortex-m-core](README.md).

## Goal
The root Cargo workspace with `sim` and `sim-engine-interpreter`. Done when the conformance suite passes on the
interpreter: hand-written IR units on a test ISA give the state, memory, and cycles of a reference step function,
for any slicing.

## The workspace
`Cargo.toml` at the root, members `crates/*`, the lint tables of `hardware/fw/Cargo.toml:40-84`, its
`[profile.props]` (the gate runs `--cargo-profile props`), and a `[workspace.metadata.gate]` with a mutant group for
`sim`; the interpreter is in none (testing.md "Mutation testing"). Each crate has `#![forbid(unsafe_code)]`. `./x
gate` finds the workspace (`tools/gate/workspace.py:77`); `hardware/fw` stays a workspace of its own.

## `sim` (crate interfaces, no public API)
**Time.** `Instant` and `SimDuration` count world ticks of 1 ps in `u64` (R21). `CycleAt` is a point on a core's
cycle line, `CycleCount` an amount, `Cycles1` a nonzero amount; point minus point is an amount, point plus amount a
point. `Freq` is 1 Hz to 10^12 Hz, checked by its constructor. `Clock` converts a `CycleAt` to its edge,
`floor(n * 10^12 / f)` (`None` past the `u64` range), and an `Instant` to the first cycle at or after it, exact in
`u128`. The time operators saturate.

**Address space.** An `AddressSpaceBuilder` takes non-overlapping regions, each read-only or read-write, and their
initial bytes (an overlap is a `Result` error); `build` gives the `AddressSpace`, which has no way to write a
read-only region. `read` and `write` by width (8, 16, 32) and alignment (`Any`, `Natural`), little-endian, return `Fault { kind,
addr }` with `kind` `Unmapped` (outside every region, or across two), `ReadOnly`, `Unaligned`, or `NotExecutable`; a
region past 4 GiB is a builder error. It implements `Code`: `fetch(addr, width)` reads only read-only regions and
answers `NotExecutable` for a read-write one.

**The IR** (R66). Values are `u32` temporaries, scoped to their instruction; slots are the words of a
`CoreState`, named by the ISA's `Slot` type. The pc is no slot: the IR can't name it, a read of the pc is a `Const`
the ISA emits, and only `Goto` and `Sync` set it. Ops: `Const`, `Get`, `Set`; `Add`, `Sub`, `And`,
`Or`, `Xor`, `Shl`, `Lshr`, `Ashr` (amount mod 32), `Eq`, `LtU`, `LtS`, `Select`, `Mul`, `MulHiU`, `MulHiS`,
`DivU`, `DivS` (by zero: 0; `i32::MIN / -1`: `i32::MIN`); `Load` by width and sign, `Store` by width, each with an optional alignment check; `Charge`. A
condition is "nonzero". An ISA lowers its own edge cases with these ops.

A `Unit<S>` is the instructions reached from one translation key by fall-through and direct branches, at most 64;
the key holds for the whole unit. Each instruction has its address, length, and static cost (`Cycles1`). Transfers:
`Branch(cond, target)`, where the target is an instruction of the unit or `Next` (its next pc, address plus length:
the following instruction when that is the one at the next pc, else an exit there); `Goto(pc)` out of the unit;
`Sync(pc)` out of the unit and back to the core. `Unit::build` takes the first instruction, so no unit is empty;
instructions are declared, then their bodies defined; labels and temporaries are tied to their unit and instruction
by lifetimes, so a built unit is well-formed by construction; the builder rejects a 65th instruction.

**The traits and the core.**
```rust
pub trait Slot: Copy { const COUNT: usize; fn index(self) -> usize; }   // the names of an ISA's state words
pub struct CoreState<S: Slot> { /* S::COUNT u32 words, boxed; the pc */ } // Index<S>, words(), words_mut(), pc()
pub trait Code { fn fetch(&self, addr: u32, width: Width) -> Result<u32, Fault>; }
pub trait Isa {
    type Slot: Slot;
    type TranslationKey: Copy + Eq + Hash;                       // the pc and what changes decoding
    fn translation_key(state: &CoreState<Self::Slot>) -> Self::TranslationKey;
    fn translate(&self, code: &impl Code, key: Self::TranslationKey) -> Result<Unit<Self::Slot>, Fault>;
}
pub struct Core<I: Isa> { pub isa: I, pub state: CoreState<I::Slot>, pub address_space: AddressSpace, pub budget: CycleBudget }
pub trait Executor<I: Isa> { fn run(&mut self, core: &mut Core<I>) -> RunEnd; }
```
Every ISA's state is a `CoreState` of its own `Slot` names; executors see its words, the JIT their offsets. The ISA
value carries the cost of its classes, set by the core that builds it. An executor owns its cache, a
`TranslationCache<K, T>` from `sim`, never invalidated (code runs only from read-only regions). `RunEnd` is
`BudgetSpent`, `Sync`, or `Fault { pc, fault }`. After `BudgetSpent` and `Sync`, the pc is the next instruction's;
after a fault, the faulting instruction's. An instruction's static cost and its `Charge`s are committed at its end, so
a faulting instruction is charged nothing; its earlier slot writes stay.

**The budget** (now.md "Types"; built: `CycleBudget::new(deadline)`, `now`, `charge`, `has_time`, `set_deadline`; not built:
`lower_deadline`, `stall_until`). An instruction starts only while `now()` is before the deadline and always
finishes, so a run ends at the first instruction boundary at or after the deadline; the cycle of a boundary counts
every earlier static cost and `Charge`.

**Conformance.** `sim::conformance`, behind a cargo feature that executor crates enable as a dev-dependency: a test
ISA, its reference step function (one instruction at a time, straight from the IR's definitions), and cases for
every op on constant and run-time operands with its edge cases, each transfer, `Next` on the last instruction, a
`Charge` across the deadline, `Sync` with budget left, the stop point at the first boundary at or after the
deadline, one pc under two translation keys, a fault mid-unit, and a translation fault. Each case states its
expected outcome from this note's definitions, and a unit test of `sim` checks the reference against them. The property generators live
in each executor's `tests/props/`: random looping programs, run in one run, split at every cycle, and split at random
deadlines, all equal to the reference.

## Tests that decide "done"
- Time: both conversions against a big-integer reference (`num-bigint`, dev only), at the ends of the ranges and at
  frequencies that don't divide 10^12; compile-fail tests that a point plus a point and an `Instant` plus a
  `CycleCount` don't compile.
- Address space: overlapping regions rejected; each fault kind; region edges and an access across two; widths;
  endianness; `fetch` from a read-write region faults.
- The unit builder: the 65th instruction rejected; `Next` resolved on the last instruction.
- The conformance suite on the interpreter; the interpreter's steady state allocates nothing (a counting allocator
  in its tests): it is a hot path (coding guidelines, "Runtime hygiene").

## Risks
- A fault leaves its instruction's earlier slot writes; feature 2 orders writes after the last access, and the
  core stops on a fault until the exception model makes faults precise (O7).
- The interpreter walks IR ops; feature 4 measures it. A faster form (the IR translated once into closures) changes
  only the interpreter.

## Mechanisms
New in the rebuilt tree, replacing nothing there. The author may copy from `13e771fc7:legacy/crates/sim-ir`,
`13e771fc7:legacy/crates/sim-engine`, and `legacy/crates/sim-types` where a part fits this note; the diff read reads a copy
as new code.
