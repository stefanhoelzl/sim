# Spike: the end bit of an access, and its exit

Status: the spike of [feature 5's note](../agenda.md#the-spike), measured 2026-12-14 on the branch
`connections-feature-5`, from feature 4's commit fa7ccf090 and the note. Its first form, eager cold copies,
missed its target; the human chose lazy copies and a budget for the callback path
([Decisions](../agenda.md#decisions), 18 and 19), which pass. The chip with a slot is the patch
[agenda-end-bit/variant.diff](agenda-end-bit/variant.diff) on that tree.

## Question
What does it cost to leave a block at the end of the instruction whose access ended the run, by a bit of the access
helper's result, with no patch of code; and which encoding carries the end in `Change`?

## Short answer
- **The mechanism works, and its boundaries are exact.** The toy tests of
  `crates/sim-model-cortex-m/tests/unit/agenda.rs` pass: a store that moves a slot 1 ps after it, onto the next
  boundary, and past one and three boundaries ends the run at the boundary after it, in a block and in its stepping
  version; an `STM` whose first word moves a slot to its own instant, by a reaction, makes its second word's callback
  come after the wake-up; an `LDR pc`, a `POP {pc}`, and a `TBB` whose load moves the slot leave at the loaded pc; a
  single transfer that refuses, a split access whose second transfer refuses, and a split access followed by the
  alignment fault end the run at the exception's entry; runs split at every cycle and every 7 ps give the same
  observations.
- **The chips without a slot pass.** The 59 benchmarks' generated code is identical, every block of each, and their
  windows rise 0.5 % at most ([The chips without a slot](#the-chips-without-a-slot)).
- **The chip with a slot passes, with lazy copies.** CoreMark's and membench's plain windows rise 1.9 % at most; a
  callback of a target with a slot costs 13 to 18 host instructions more, within the budget of 20
  ([The chip with a slot](#the-chip-with-a-slot)).
- **Eager copies missed:** every instruction with an access compiled twice raised CoreMark's compile 57 % and its
  window 8.8 % ([The first form](#the-first-form)).
- **The encoding:** the third bit of `Packed`, 2 048 values, its niches 2 048 and 2 049; the size assertion holds
  ([The encoding](#the-encoding)).

## Setup
- **The code:** the end bit as the note's [spike](../agenda.md#the-spike) builds it, on the branch. The helpers'
  result `SLOW_ENDED` is the fault's bit with bit 33, so the slow path's one `bt rax, 32` takes both and its cold path
  tells them apart. There an access whose instruction has a copy saves its value, the open stage, and its site in the
  context's `Resume`, and leaves by `ExitReason::Resume`, through one tail per block; the engine finds the copy by the
  instruction's pc and key word and its block's cycles and max, compiles it at its first use
  (`Translate::translate_copy`, the block's writer in a form of its own), and enters it at the entry after the same
  access, with the budget the block left with. The copy ends by `ExitReason::Ended`.
- **The watched leaf** (`crates/sim/src/memory.rs`, `read_watched`, `write_watched`) of a target with a model tests
  `Agenda::moved`, one load, whether a slot was set before the run's end; only then a cold path compares the head
  with the access's instant and wakes the models due. After the callback it takes the flag into the end.
- **The chip with a slot:** the CPU-only machine gains a model of no target, and the bench machine a model on each of
  its five bench blocks; every slot starts at `Instant::MAX`, so it never falls due, and `Bus::ENDS_RUNS` is true
  ([the patch](agenda-end-bit/variant.diff)).
- **The numbers:** `./x bench` against `bench/numbers.toml`, the window's host instructions under callgrind, generated
  and Rust; single windows by [agenda-end-bit/measure.py](agenda-end-bit/measure.py); a callback's cost is the Rust's
  rise over the window's calls of the engine's access helpers, which are its register accesses.

## The chips without a slot
`./x bench` with no model and no connection into the core: `Bus::ENDS_RUNS` is false.

| Window | generated | Rust | window |
|---|---|---|---|
| CoreMark | +0.00 % | +2.8 % | +0.44 % |
| the largest rise | +0.00 % | | +0.50 % (`membench-system-packets`) |
| all 59 | +0.00 % | +0.5 % | +0.09 % |

The listing check ([agenda-end-bit/listing.py](agenda-end-bit/listing.py), each block's pc and bytes, its host
addresses masked) finds every block of the 59 equal.

## The chip with a slot
| Window | window | per callback |
|---|---|---|
| CoreMark | +1.67 % | |
| `membench-system` | +1.83 % (its windows +1.91 % at most) | |
| `membench-arrays` | +0.39 % (its windows +1.83 % at most) | |
| `membench-code` | +1.12 % | |
| `membench-registers` | +16.8 % | +16.3 |
| `membench-registers-writes` | +17.1 % | +13.0 |
| the other `membench-registers` windows | +12.0 to +18.0 % | +16.0 to +17.7 |
| Embench, `irqbench` | +0.1 % at most | |

The generated code's count is equal on every window: the paths to the engine are cold, and no copy is compiled where
no run ends. A callback of a target with no model, on any chip, compiles to the leaf it has today.

On `membench-registers-writes`, the write helper goes from 36 to 49 host instructions per write: the flag's load and
test before the callback, its fold into the end after it, and the frame and spills the cold path's arguments cost the
helper. Earlier forms cost more: the head compared with the instant at each access, 103 per write, since the instant
must then be computed and the callback no longer inlines; and a floor of `View::wake_at`'s debug check in the view,
127, which an out-of-line callback forces to be computed ([Decisions](../agenda.md#decisions), 20). Three choices kept
the plain windows within 2 %: the record of a chip with models and no connections is not emptied at each access (an
access that faulted tests it by `Code::faulted`, which may then see an earlier operation's record and change the code
needlessly, and `Bus::wake` empties it before its wake-ups); the copy is written by the block's writer, so
that `fetch`, `decode`, and `plan` keep one caller and stay inlined; and the helpers' instant closures take their
arguments by value.

## The first form
Eager cold copies, each instruction with an access written twice, its copy after the block's code, on the same chip:
CoreMark's compile 2.63 M to 4.15 M host instructions, +57 %, its window +8.8 %; `membench-system` +9.9 %,
`membench-code` +15.4 %; `membench-registers`' windows +15 to +27 %, 55 host instructions per register write.

## The encoding
The end is the third bit of `Packed`, generated anew with 2 048 values: `Change::ends_run` tests bit 11, `recorded`
bit 10, the target the low 9. The niches are 2 048 and 2 049, so `Result<Option<Change>, BusFault>` stays one `u16`
and the assertion holds; the 59 benchmarks' code is unchanged. The alternative, a value of its own, 1 024, carries no
target, so an access that both changes bytes and ends the run would need a recorded change for every such access and
`Code::touched` the record; the bit keeps the transfer's bytes as they are. An answer that ends the run and changed no
bytes is a recorded change of an empty record, which no translated range overlaps, so it takes no fresh key.
