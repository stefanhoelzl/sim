# Feature 4c: a faulted load patches no exit

Status: design note; design read's six findings in, decided by the human (2026-12-26). Milestone: [dma](README.md). It
builds on [feature 4b](masters.md), and the rest of feature 5 builds on it. Every `file:line` is at 16044720f, whose
crates are 3ed21a613's; a path without a crate is in `crates/sim-engine/src/`. **[M]** marks what [the evidence](spikes/faulted-load/results.txt) shows, **[U]** what
nobody verified.

## Goal
After a load that faults, or that delivers an output host code left pending, the engine can write a jump through a stale
address: a wild write into its arena, or a SIGSEGV. This feature ends that. Done when:
- the 68 cases of [the tests](#the-tests) pass: 66 faults, on each chip shape (no reaction and no wake-up, a model, a
  connection, both, and a master), and two accesses that complete;
- only an access that completed and changed code patches an exit, and no address of an exit outlives a flush;
- `./x bench 16044720f`: no benchmark's generated code changes, and no window rises by more than 0.1 %;
- `./x memcheck -p sim-engine` and `./x gate` pass.

No chip or benchmark of the repository reaches the bug: no callback, wake-up, or reaction of `BenchMachine` stores a
byte (`sim-model-bench`'s `board.rs:11`). The bench DMA of feature 5 stores into RAM that can hold code.

## The bug
A store writes the address of its instruction's exit into the context, before its call (`sim`'s
`exec/block.rs:1382-1387`). An instruction's load does so only where `Bus::READS_CHANGE` holds (`sim-arch-armv8m`'s
`translate/memory.rs:259`). The frame and vector accesses of an exception, loads included, always write 0 (`:186-194`).
Two paths patch after a faulted load that wrote nothing:

| Path | Where | The load |
|---|---|---|
| whole | `refused` (`native.rs:1313`) calls `reacted`, which patches (`:1072`) | one transfer, refused |
| split | `flags` (`code.rs:256`) sets `CHANGED` for a refused transfer; `ended` patches (`native.rs:637-638`) | an unaligned one, a transfer of it refused |

Both ask `Code::faulted` (`code.rs:155`), which tests the bus's record. They then patch the exit that an earlier store
left in the context. The write goes wild where all of this holds:
1. The chip has a model, a master, or a connection (`native.rs:1050`, `code.rs:159`), and `READS_CHANGE` is false.
2. The record overlaps translated code. An earlier operation left it there, and the code was translated again since: a
   store's callback in the same run, or a wake-up before the run. `Bus::wake` empties the record first
   (`sim`'s `memory.rs:2723`), so a record lasts until the next wake-up.
3. The context holds an exit from before a flush. The arena then holds other code at that address.
4. The load faults and leaves the record as it was: at a target that delivers nothing (`memory.rs:2034`), or at an
   address no window holds, on a chip without connections (`memory.rs:2069`).

**A load that completes** reaches the bug too **[M]**. `READS_CHANGE` counts the callbacks of reads, and an output that
host code sets through the public `Bus::state_mut` needs none: it stays pending, and the producer's next access through
the helper delivers it (`memory.rs:1554`, `:2445`), a load of plain bytes included. Where the reaction stores into
translated code, `flags` answers `CHANGED`, and `ended` patches whatever exit the context holds. The load is an
unaligned one, since an aligned load of plain bytes is served with no call. `CortexM` can't reach it: its one way in,
`drive`, delivers. A host of `TrackedBus` and `Translator` can, with safe code alone.

`patch_exit` reads 4 bytes before the stale exit as a displacement (`native.rs:1442`). They are the bytes of another
block, so it writes 5 bytes anywhere within 2 GiB.

**Why no test found it.** The tests of a faulted load whose reaction or wake-up changes code run on chips whose reads
change code (`tests/unit/signals.rs:220` and `:251`, `tests/unit/general.rs:898`), so their loads write an exit. No test
had a stale record over code, a stale exit, and a faulted load together. Memcheck reports only what a test does.

The bug came with the reactions (e76346cad); 567392928 widened it to chips with models, and 3ed21a613 to chips with
masters. Before e76346cad, a faulted transfer changed no code.

## Every use of the exit
Only `patch_exit` reads the word (`native.rs:1443`). Its writers are generated code, for the access about to be made:
a store; a load where `READS_CHANGE` holds; and each access of an exception's frame or vector, with 0. The context's
creation writes 0 too (`:264`). The engine flushes only between two entries of generated code
(`lib.rs:660`, `:816`). So no flush lies between an access's write of its exit and a patch in the same call; the
question at each caller is whether its access wrote one.

| Caller of `patch_exit` | Access | The exit it uses |
|---|---|---|
| `wiped` (`native.rs:1377`) | a whole store that changed code | its own, written in the same call |
| `read_changed` (`:1034`) | a whole load that changed code | its own where `READS_CHANGE` holds; else **stale**, by a pending output, which only a translator without its fast path brings here (by reading) |
| `ended` (`:638`), completed store | a split store that changed code | its own |
| `ended`, completed load | a split load that changed code | its own where `READS_CHANGE` holds; else **stale**, by a pending output **[M]** |
| `ended`, faulted store | any transfer refused, or the core's fault after them (`then`) | its own, and not needed |
| `ended`, faulted load | a transfer refused | **stale** where `READS_CHANGE` is false |
| `reacted` (`:1072`), store | the one transfer refused | its own, and not needed |
| `reacted`, load | the one transfer refused | **stale** where `READS_CHANGE` is false |

- **A split load whose second transfer faults** is stale in the same way as one whose first does **[M]**.
- **A split load that ends in the core's own fault** (`then`) made all its transfers, so nothing consulted the stale
  record, and it patches nothing **[M]**.
- **An access that ended the run** patches nothing already, but in `reacted`, whose patch ignores the end.

## The fix
**1. A faulted access patches no exit.** `reacted` loses its call, and `ended` patches only where the access completed:

```rust
(Ok(value), None) => {
    if flags == code::CHANGED {
        patch_exit(context);
    }
    u64::from(value)
}
```

What the patch in `reacted` was for: e76346cad brought it with the test of a faulted access's reactions, in the form
that `wiped` and `read_changed` have, for loads and stores alike. The commit gives no reason of its own. A patch
makes an instruction that goes on leave at its end. One that faults never reaches its end:
- its helper answers the fault bit, and the block's cold path leaves with `ExitReason::Fault` (`exec/block.rs:1561`);
- `Engine::ended` hands the fault to the architecture (`lib.rs:978`), which runs no translated code;
- the run goes on at the loop's key check (`lib.rs:845`), or ends, and the next run starts with one (`:840`);
- the change took a fresh key (`Code::changed`, `code.rs:221`), so that check flushes (`:660`) before any block runs,
  the handler's included.

So code that a reaction, a wake-up, or the first half of a split store changed never runs stale: the cases run the
changed routine after the fault **[M]**.

**2. A flush forgets the exit.** `Engine::flush` (`lib.rs:642`) sets the context's `exit` to 0, beside the table it
empties. The exit is an address in the arena, and the flush is the one place where such an address dies. A stale exit
then can't exist: the word is 0 or an exit of a block the arena holds.

Both are needed. Part 1 states the rule and stops needless patches; alone, it still crashes on the load that delivers a
pending output **[M]**. Part 2 removes the wild write at its one source, and alone passes all 68 cases **[M]**.

**What that load still does wrong.** It wrote no exit, so nothing makes its own instruction leave:
- **With 0** it empties the indirect table, and the running block goes on, through its chained exits too, until the
  code returns to Rust. A loop over code that the reaction changed ran the old code to the end of the run: its sum was
  83, against 387 in a run split at every cycle **[M]**.
- **With an exit of an earlier store** the jump goes to the end of that store's instruction, where it is right: the
  block leaves there if it gets there. The same loop with a store in it ran the old code for one round, 368 against 372
  **[M]**.

This breaks the promise that a store into translated code takes effect at the next instruction, at every slicing
(`memory.md:230`, `access-site.md:190`; a reaction's stores are such stores, `signals.md:86-92`). It is so today, and
this feature states it as [a limit](#texts-restated).

**Not closed at its cause.** The cause is the pending output. `Bus::state_mut` says that a value set through it "reaches
no consumer" (`memory.rs:2669`). A prototype that makes this true, by forgetting what is pending, gives the same result
at every slicing: 79 and 79, 76 and 76. But a test of the bus relies on the output staying pending, and one of its
debug checks on an input that never lags behind its output in silence **[M]**:
- `a_drive_delivers_at_the_bus_s_now` (`sim`'s `tests/unit/signals.rs:660-672`) sets an output through `state_mut` and
  asserts that the next `Bus::drive` delivers it: "reaches no consumer until a drive" is its text;
- `an_output_changed_without_a_set_panics` (`memory.rs:3349`) is the check of `output-changes-by-set`, which must go,
  since the input then differs from an output that nothing will deliver.

No product code relies on it: its one caller, `Core::hand_over` (`lib.rs:152`), sets no output, nor does any other test.
The backlog item `A-state-mut-outputs` ([soc-boot.md](../../backlog/soc-boot.md)) keeps the question.

**Rejected:**
- **The exit as a value from the access:** a sixth argument of every helper, against the decision in
  [access-site.md](../../architecture/access-site.md#decisions) that keeps five, and by reading, a
  load that passes none would need one more instruction **[U]**.
- **`patch_exit` clears the word it reads:** a store that changes no code leaves its exit there all the same.
- **The change in `reacted` alone:** 12 split cases still crash **[M]**.

**Deleted:** the call in `reacted`. `patch_exit` keeps its three other callers. `Faults::REACTED` stays: it still tests
the record, discards changed code, and takes the run's end (`native.rs:1074`).

**Mutation skips:** none changes its text. The reasons at `native.rs:1069` and `code.rs:156-158`, "a code change that
wasn't needed: only the flush count differs", are false today and true with the fix.

## The cost
None. Against 16044720f, every benchmark's generated code is the same, and no window rises; the largest change is
-0.17 % of Rust, in `membench-code-packets` **[M]**. No benchmark faults a load or a store:
with every data fault made to abort the process, each row completes with its numbers unchanged **[M]**.

## Texts restated
In [access-site.md](../../architecture/access-site.md):
- **`:180`**, "Where the access also ended the run, it patches nothing: the instruction leaves by the end, and the next
  run's key check flushes." becomes: "Where the access also ended the run, or faulted, it patches nothing: the
  instruction leaves by the end or by the fault, and the next key check flushes. A flush sets the context's word to 0,
  so the word never names an exit of a block that the arena dropped."
- **`patched-exit`, `:211-213`**, up to "names that end." becomes: "the context's word is 0 or the address of an exit of
  a block that the arena holds, since a flush sets it to 0; only an access that completed and changed code patches it.
  The 5 bytes at the end of the exit's instruction are then free to overwrite, and the 5 bytes before the exit are the
  `jmp` that names that end. A load writes its exit only where `Bus::READS_CHANGE` holds. One that changes code
  elsewhere, by an output host code left pending, finds 0 or an exit of a block the arena holds, never a dropped one."
  Its site list gains `Engine::flush`, and its tests "faulted.rs (an access that faults, whole and split, on each kind
  of chip; a load that delivers a pending output; a split store that changes no code)".
- **Limits** gain: "A load that changes code by an output host code left pending (`Bus::state_mut`), on a chip whose
  loads write no exit, doesn't leave at its instruction's end: the running code may go on unchanged until it returns to
  the engine, at the latest at the run's end."
- **Decisions** gain: "A faulted access patches no exit, and a flush forgets the context's. Why: a fault leaves for the
  engine, whose key check flushes, and a load may have written no exit, whether it faults or completes."

`exceptions.md` doesn't change: its patched exits (`:274`) are those of stores that completed. The sentences "at worst
a change of the code that wasn't needed" (`agenda.md:319`, `signals.md:311`, `code.rs:153`, `memory.rs:2035`) become
true as they stand.

In the rustdoc of `native.rs`:
- `split_read` (`:585`) and `split_write` (`:603`): "until a bus fault, which patches its instruction's exit where …"
  becomes "until a bus fault; where all completed and one changed translated code, its instruction's exit is patched".
- `ended` (`:627`): "Where a transfer changed translated code, its instruction's exit is patched, unless one ended the
  run" becomes "Where the access completed and a transfer changed translated code, its instruction's exit is patched,
  unless one ended the run".
- `reacted` (`:1062`): "a change of the code and its instruction's exit patched" becomes "a change of the code, with no
  exit patched, since the fault leaves for the engine, whose key check flushes".
- `Context::exit` (`:146`) gains "; a flush sets it to 0".
- `patch_exit` (`:1433-1441`): "of the access that changed translated code, where `exit` is the context's, that
  instruction's exit of a change of code" becomes "whose exit of a change of code, `exit`, the context names: the
  access's own, or, after a load that wrote none, an earlier access's". "Where the instruction has no exit, 0, no code
  follows it" becomes "Where the context names no exit, 0, no code follows the instruction, or the cache was flushed
  since an access wrote one". After "the change takes effect at the next instruction" comes "; after a load that wrote
  no exit, at the code's next return to the engine".
- `patch_exit`'s comment (`:1453-1456`) becomes: "`exit` is the address of an exit of a block that the arena holds:
  only the arena's code writes the word, with an exit of its own block; the arena only appends until `Engine::flush`,
  its one reset, which sets the word to 0; and no flush runs while the code does. The 5 bytes before it are its `jmp
  rel32` to the end of its instruction, which nothing writes again, and the 5 bytes there are free to overwrite once
  the code changed: the fresh key flushes them before the engine enters any block, and no jump of the running code
  lands inside them (`no-jump-into-a-patch`)."
- Its `SAFETY` (`:1457-1460`): "and reaches the end of the instruction only after the return" becomes "and reaches the
  5 bytes only after the return, at their start"; the rest holds.
- `enter`'s `SAFETY` (`:514-517`): "`jmp` to its instruction's exit over the 5 bytes at the end of that instruction"
  becomes "`jmp` to the exit the context names over the 5 bytes at the end of that exit's instruction".

In `lib.rs:640`, `Engine::flush` forgets "the indirect table, and the exit in the context". In `code.rs:267`, "from
which the access patches its instruction's exit" gains "where it completed".

## The tests
Unit tests of `sim-engine` with test chips, in a new `tests/unit/faulted.rs`; [the
patch](spikes/faulted-load/tests.patch) holds them all, and passes `./x check` with the fix. It replaces the
reviewer's eight cases against a2689f746 (`feature5/faulted-load-main.patch` in the session's scratchpad). The program
calls a routine, stores through a callback into it, calls it again, and makes one access that faults. The test asserts
`READS_CHANGE` false, the routine's new result, the exception, and that the routine runs its bytes after the fault, in
one run and in a run split at every cycle.

The 66 faults before the fix **[M]**:

| Cases, 13 per chip | Bare | Model | Connection | Both | Master |
|---|---|---|---|---|---|
| `a_load_nowhere`, `a_split_load_nowhere`, `a_split_load_whose_second_transfer_is_nowhere` | pass | crash | pass | pass | crash |
| `a_load_refused`, `a_split_load_refused`, `a_split_load_whose_second_transfer_is_refused` | pass | crash | crash | crash | crash |
| `a_split_load_into_the_device_region` | pass | pass | pass | pass | pass |
| the six stores | pass | pass | pass | pass | pass |

- The stores are the loads' twins: nowhere and refused, whole and split; and two split ones whose first transfer changes
  code, the second refused or in the Device region. They pass before the fix, since each store writes its own exit, and
  guard it: no patch, and no stale code.
- `a_load_nowhere_after_a_wake_up_that_changed_code`, on a chip whose model stores into the routine between two runs:
  crash. A record from before the run does reach the bug.
- `a_split_load_that_delivers_a_pending_output_changes_code_and_patches_no_dropped_exit`, part 2's test by behavior: a
  crash before the fix and with part 1 alone, a pass with part 2 alone and with both. `lib.rs`'s
  `a_flush_forgets_the_exit_that_a_store_left` reads the word itself.
- `a_split_store_that_changes_no_code_keeps_its_loop_in_the_block`, on `stats().entries`: 3, before and after the fix.
  Where `ended` patches after every completed access, it is 85, and this is the one unit test of 587 that fails.
- **While red,** a crash ends the test process, so each case ran in a process of its own. The author does the same once.
  No test needs a harness against it, since they only have to pass after the fix.
- **Memcheck:** it sees the write. Before the fix the 19 faults above fail under it, each with an invalid write in
  `patch_exit` **[M]**; a write that landed in mapped memory it couldn't report. With the fix, `./x memcheck -p
  sim-engine` passes, 1010 of 1010 **[M]**.
- **The patch that stays in `ended`** has its tests: without it four of the present ones fail, among them
  `a_split_load_whose_read_callback_changes_translated_bytes_discards_the_code` **[M]**.

The unaligned cases need their refusing target in Normal memory. In the Device region the core refuses an unaligned
load before any transfer, so such a case tests nothing.

## Public API
None changes. The crate interfaces stay too.

**Tests of other authors that change:** none; `tests/unit/main.rs` gains `mod faulted;`.

## Risks
- **`READS_CHANGE` doesn't see a pending output** (`memory.rs:2611`): such a load patches no dropped exit, but the old
  code may run on ([the fix](#the-fix)).
- **A needless flush stays:** a faulted access may still find an earlier record and discard code (`code.rs:153`), the
  limit [agenda.md](../../architecture/agenda.md#limits) states.
- **Feature 5's bench DMA** may turn `READS_CHANGE` on for the bench machine, or drop the loads' exit
  ([masters.md](masters.md#reads_change-turns-on-for-the-bench-machine)). The second choice relies on this feature: a
  faulted load no longer needs an exit.
- **On `main`** (a2689f746): both paths crash there too, the split one also with `reacted` changed **[M]**. The fix
  reaches `main` with the milestone.
- **[U]** Mutation of the new lines by cargo-gamma, which runs at the milestone's end.

## Steps
1. The tests, as the first commit, each new case run once in a process of its own.
2. The two parts of the fix, with the rustdoc.
3. `access-site.md`.
4. `./x bench 16044720f`, `./x memcheck -p sim-engine`, and `./x gate`.

## Decisions
The human's, 2026-12-26.
- The fix is a feature of its own in this milestone, built before the rest of feature 5; the engine part of feature 5a
  builds on it. Why: the bench DMA stores into RAM that can hold code, and would reach the bug.
- Both parts of the fix. Why: part 1 states the rule and stops needless patches; part 2 removes the wild write at its
  one source, and is the only part that closes the path of a load that completes.
- `Bus::state_mut` stays as it is, the inexact load a stated limit, and `A-state-mut-outputs` in the backlog. Why: the
  human chose to make `state_mut` do what its text says unless something relies on the pending output, and a test does.
