# Feature 3a: an asynchronous exception is taken where the engine asks

Status: built (27e7cd4a6; [report](asynchronous-exceptions-report.md)); its design read's nine findings folded in
([Changes after the design read](#changes-after-the-design-read)). Milestone: [interrupts](README.md). The first of
feature 3's two parts ([Features](README.md#features)); the second is [own-registers.md](own-registers.md). It builds
on feature 1 (966efab53) and needs nothing of feature 2 or the board. Why two parts: this part has no register and no
case of the board, so it is built while the board records feature 2's cases, and the notes of features 4 and 5 rest
on built code.

Oracle tests: the architecture's pseudocode, which the model tests follow function by function, and the split runs,
whose verdict is the unsplit run's ([Tests that decide "done"](#tests-that-decide-done)). No case of the board.

## Goal
A pending exception that is due is taken at the places where the engine asks `Translate::execution`: a run's start
and each exit that changed the state ([Taking an asynchronous exception](concept.md#taking-an-asynchronous-exception)).
Today a return looks, and the exit of a changed state, by a call of its own; a run's start never does, so a bit that
pends between two runs waits for the next return or change of a mask. After this feature the exception model takes a
pending bit from any source: the ICSR of [own-registers.md](own-registers.md), feature 4's lines, feature 5's
SysTick. Until those, only a fault, an `SVC`, and the tests' seam set one. Done when:
- an exception pended through the seam between two runs is taken at the next run's start if it is due, its return
  address the pc, and stays pending while a mask or an active handler holds it;
- a decision whose entry hasn't begun is made again at the next ask; a raised cause, a derived exception, and a return
  block in Handler mode are left to their blocks;
- an `SVC` with another exception pending decides through the rare path, and the three SVC kernels and their mix gain
  at most one host instruction per `SVC`;
- the entry of a derived exception that left its block leaves for the engine, which asks before the handler's first
  instruction;
- the exit of a changed state holds no test of the pending word and no call of the rare path, and the kind `DUE` is
  gone;
- the 65 benchmarks stay within 2 %, every existing test passes unchanged, and `./x gate` passes.

## Public API
None. Two crate interfaces change, both in `crates/sim/src/exec/block.rs`:
- `Translate::execution` (`:227`) takes `&mut self`. Its text: "What the core does by its state, at a run's start and
  after each exit that changed the state. Before it answers, the architecture may write into its state what the core
  takes next."
- `Raise` (`:371`) gains `StateAt(HostReg)` beside `State(u32)` (`:380`): the exit of a changed state at the address
  in a register.

## How
- **The answer decides first, for a running core alone.** `Armv8m`'s `execution`
  (`crates/sim-arch-armv8m/src/translate/mod.rs:768`) matches the execution state as today, and for a running core
  first calls a function of the exception model, `due`, in `exceptions.rs`. `due` returns at once where the pending
  word is 0: the one-word test that the exit of a changed state makes in generated code today. A sleeping or stopped
  core answers as today, its word untouched: a decision there would give a halted core the exception block's key
  (`Translate::key`, `translate/mod.rs:889`). Waking is feature 5's.
- **What `due` leaves alone:** a fault in `derived`, whose block goes on at the same key (`Translate::fault`,
  `translate/mod.rs:789`); a cause in `exception`, whose block decides (`take`, `exceptions.rs:81`); and an empty
  word with IPSR not 0 and a pc with the `EXC_RETURN` prefix (`:37`), the key of a return block in Handler mode, which
  decides over what pends then (`returned`, `:310`).
- **What `due` decides.** Otherwise `PendingExceptionDetails` picks (`pending_exception_details`, `:114`, through
  `enter`, `:124`). With an empty word the decision is an entry's, `TAKING`, and `ret` becomes the pc: every ask finds
  the pc at an instruction boundary and the state whole, since the engine sets the pc after each exit
  (`Translate::set_pc`, `translate/mod.rs:820`). With a decision in the word, `due` decides again with the word's own
  `TAKING` or `TAKING_NO_FRAME` (`state.rs:349-350`), and `ret` and LR stay: a tail chain keeps the frame and the
  `EXC_RETURN` value that `returned` wrote (`exceptions.rs:323-327`). It writes the word only where it finds an
  exception due, so a decision is never emptied; it always finds one, since no instruction runs between a decision and
  the next ask.
- **A decision in the word means that its entry hasn't begun.** The exception block leaves between its decision and
  its handler only by a fault, which sets `derived`, or by the lockup, which clears the word (`exceptions.rs:241`);
  the entry and the return have one boundary, at their start (`translate/mod.rs:686`). So the three tests above tell
  every state an ask can find.
- **The engine passes the architecture mutably.** `Engine::settled` (`crates/sim-engine/src/lib.rs:915`) takes
  `&mut I`; its callers hold it (`run_with`, `:750`; `ended`, `:890-903`; `faulted`, `:910`). `stopped_at_reset`
  (`crates/sim-model-cortex-m/src/lib.rs:393`) takes `&mut Armv8m`; after a reset nothing pends. The engine learns
  nothing of interrupts.
- **One place asks.** `Emitter::stop` (`translate/emitter.rs:771`) loses the test of the pending word, the store of
  `ret`, and the call (`:779-782`), and leaves by `Raise::State` alone: the engine asks after that exit, with the pc
  at the next instruction. `rare` loses the kind `DUE` (`exceptions.rs:32`, `:62-63`). Five instructions leave that
  way: `MSR`, `CPS`, `SEV`, `WFE`, and `WFI` (`descriptions/system.rs:335`, `:560`, `:645`, `:689`, `:725`).
- **The SVC's common case** (`translate/exception.rs:131-140`) ors the pending word into its test of the active word
  and the masks (`:133-137`): one host instruction. With a bit pending it takes `other_causes` (`:158`), whose rare
  path pends SVCall and enters what is due, with the `SVC`'s return address.
- **After a derived exception.** An exception block that starts with a fault in `derived` (`:168`) gets a path of
  its own: the rare path (`DerivedLateArrival`, `exceptions.rs:254`), then `ExceptionTaken` written a second time
  (`exception_taken`, `translate/exception.rs:335`), which leaves by `Raise::StateAt` with the handler's address in
  place of the branch through the indirect table (`branch_back`, `:369`). The engine sets the pc and asks. A vector
  with bit 0 clear needs no case there: the block at the state's key raises. A vector with the prefix keeps the
  fetch's fault that `branch_back` writes (`:374`, `:381`): the state's key at such a pc in Handler mode is a return
  block's. `BlockOut::exit_raise` (`block.rs:1213`) writes the register into the context's pc and leaves with
  `ExitReason::State`, as `exit_ended` does for a pc in a register (`:1232`). A frame below the stack limit doesn't
  take that path: the block finds it without leaving (`translate/exception.rs:221-222`), so no run ends between the
  decision and the entry. The common path gains no instruction. Not the existing `Raise::Target` for that exit: its
  `ExitReason::Lookup` would then ask too, which changes what a lookup means for every branch that the indirect table
  can't take.

## Where a number is needed
| Number | Today | Target | Who measures |
|---|---|---|---|
| host instructions per `SVC`, entry and return, on the three SVC kernels and the mix | 219, 219, 226.6, and 221.4 ([report](../exceptions/derived-exceptions-report.md)) | at most 1 more each | the author, from `./x bench`, as that report did |
| the cost of an ask: the Rust instructions of the 65 windows, where each run's start and each exit of a changed state now tests the pending word | `bench/numbers.toml` | within 2 %, which the gate reports and doesn't fail: a rise over it is a design finding for the lead; an estimate, under 0.1 % | the author, `./x bench main` |
| the exit of a changed state, where nothing pends | a compare and a branch | neither | the author, from the block's code |

No spike: each mechanism is a change of code that exists. Where the SVC kernels gain more than one host instruction
per `SVC`, that is a design finding and goes to the lead.

## Tests that decide "done"
The author's, in files of their own. All but the sixth group run on the machine of the exceptions tests
(`crates/sim-arch-armv8m/tests/exceptions/main.rs:128`), through the state's seam, as
`tests/exceptions/derived.rs:142` sets `pending` and the SHPRs.
- **The pseudocode, by its names.** `ExceptionPriority` [DDI0553 rB.z §E2.1.120 p.1971-1972], `ExecutionPriority`
  [§E2.1.128 p.1978-1979], and `ComparePriorities` [§E2.1.53 p.1943], with the rule of the pending exception that is
  taken [§B3.13 p.93, p.95], which `PendingExceptionDetails` only declares, for PendSV, 14, and SysTick's exception,
  15, with SHPR3's bytes: the lowest priority value wins, then the lowest number; a group
  priority equal to the execution priority isn't due; BASEPRI, PRIMASK, and FAULTMASK each hold what they must; an
  active handler of a higher, an equal, and a lower priority. Each expected value is worked out by hand from the
  pseudocode and cited at its test.
- **At a run's start.** PendSV pended between two runs: taken before the next instruction, the frame's return
  address the pc, IPSR 14, the pending bit clear; not taken under PRIMASK; preempting an active SVCall of lower
  priority and not one of equal priority; at the return of the handler that held it, by a tail chain.
- **A decision made again**, the run cut so that it ends with a decision in the word: after `CPSIE` with an exception
  due, and between a return and its tail chain. The seam then pends an exception of higher priority, and the next run
  takes that one, with the same return address, or the same frame, and the first stays pending.
- **A raised cause stays.** The run cut after an `SVC`, the seam pends PendSV at a higher priority than SVCall: the
  exception block enters PendSV with the `SVC`'s return address, SVCall pends, and PendSV's return tail-chains into
  it. With PendSV at a lower priority, SVCall is entered.
- **A return block in Handler mode decides.** The run cut at the boundary before a return, an exception pended:
  the return tail-chains into it, and no frame is pushed at the `EXC_RETURN` value.
- **In Thread mode a prefix address is no return.** `BX` to an address with the prefix, bit 0 set and clear, the run
  cut after it, PendSV pended: PendSV is entered with that address as its return address, and the fetch's fault comes
  after its return. Without the test of IPSR the fetch's fault would come first.
- **A sleeping and a stopped core.** `WFI` with an exception due, run on: the core stays asleep, the exception stays
  pending, and the word stays empty. A core halted at a BKPT, an exception pended through the seam, a run: the same
  stop and pc; after the resume the exception is taken with the resume's address as its return address.
- **The derived entry's own path, each vector.** A derived exception whose target's vector has bit 0 set, with an
  exception of higher priority pended at the run's end inside the entry: taken before the handler's first
  instruction. A target's vector with bit 0 clear: INVSTATE at the handler's address, as on the common path. A
  target's vector with the prefix: the fetch's fault, and no return block runs.
- **After an access that faults, and inside an entry that a fault left.** A run ends there only where the bus ends it
  at the faulting access, so these two run on a toy chip whose target refuses a read and a write and ends the run,
  as `crates/sim-model-cortex-m/tests/unit/agenda.rs:514` does for a read, with BusFault enabled so that the fault
  doesn't escalate; they drive `Core` and `Translator` themselves, since `CortexM` gives no seam to change the state.
  A load that faults, the seam pends PendSV above BusFault: PendSV is entered with the fault's return address, and
  BusFault pends. An `SVC` on the process stack, which lies in the refusing target, with the main stack in RAM, so
  that the handlers' own frames stack; BusFault above SVCall, the seam pends PendSV above BusFault: BusFault is
  entered, and PendSV is taken before its handler's first instruction, its frame's return address the handler's.
- **Split runs.** Each scenario above, cut at every cycle besides the seam's, ends as the run cut at the seam's
  cycle alone, the whole state compared ([Oracle tests](README.md#oracle-tests)).
- **Nothing else moves.** The tests of a pending fault at a mask's change (`tests/exceptions/derived.rs:129-171`)
  pass unchanged: they are the oracle of the ask after the exit. `./x bench` shows the 65 windows and the table above.

## Changes of another author's tests
No test changes. The new files join their binaries by one `mod` line in each root, which another author wrote
(`crates/sim-arch-armv8m/tests/exceptions/main.rs`, `crates/sim-model-cortex-m/tests/unit/main.rs`).

## Risks
- **A decision made again must find an exception due.** If `due` emptied the word where it found none, a tail
  chain's state would run its return block a second time, with the returning exception deactivated: INVPC. So `due`
  writes the word only where it finds one. It always does: no instruction runs between a decision and the next ask, so
  the masks and the active bits stay and pending bits are only added
  ([concept](concept.md#taking-an-asynchronous-exception)). Only the tests' seam can clear a bit there, and the word
  then keeps its decision.
- **A test that pends through the seam something due at a run's start** would see it taken earlier than today.
  Only `tests/exceptions/derived.rs:154` and `:167` set `pending`, both under a mask, so their outcomes stay.
- **A sleeping core with an exception due stays asleep,** as today. Today `WFI`'s exit also writes a decision that
  nothing takes; after this feature the word stays empty. No test compares it (`tests/unit/power.rs`), and feature 5
  builds waking.
- **`execution` at every run's start.** `CortexM::run_until` starts a run per wake-up of a model
  (`crates/sim-model-cortex-m/src/lib.rs:288`), so `sigbench`'s windows show the cost of an ask first.
- **The second `ExceptionTaken`** is the same emitter called twice, in the exception block alone; it adds cold bytes
  to one block per version, and no second mechanism.

## Mechanisms added, each with what it replaces
- `due`, called by `Translate::execution`: replaces the test and the call of the exit of a changed state, and gives a
  run's start its ask.
- The pending word in the SVC's common case: none replaced.
- `Raise::StateAt` and the derived entry's own path: replace that entry's branch through the indirect table.

## What it deletes
The test, the store, and the call in `Emitter::stop` (`translate/emitter.rs:779-782`); the kind `DUE` and its arm
(`exceptions.rs:29-32`, `:62-63`); and the sentences that name them: `exceptions.rs:1-13` and `:57-58`,
`translate/emitter.rs:765-770`, and `translate/exception.rs:117-118`. The sentences that this feature makes stale
change with it: an exit of a changed state "without an exception" at "the next pc" (`block.rs:329-330`, `:378-379`;
`specs/architecture/translator.md:129`); the exception block as the word's one decider (`state.rs`, the field
`exception` and `:345`); the entry's branch "through the indirect table" and the one `ExceptionTaken`
(`translate/exception.rs`, the module's text and picture and `exception_taken`'s); and which instructions raise an
exit of a changed state (`translate/emitter.rs:345-349`).

## Changes after the design read
The design read's nine findings (2026-12-23), none large, folded in: `due` writes the word only where it finds an
exception due, in place of an assertion; tests of a prefix address in Thread mode, of a sleeping and a halted core, and
of each vector on the derived entry's path; the process stack for the entry that a fault leaves; the manual's rule
behind the pseudocode's cases; the stale sentences; who decides a rise over 2 %. The read found that the three tests
of `due` decide every state an ask can find, that a decision made again always finds an exception due, and that no
pending exception can make every `SVC` slow before feature 4.
