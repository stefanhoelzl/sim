# Feature 3a: the report

What the author of [asynchronous-exceptions.md](asynchronous-exceptions.md) measured, what each group of its tests
showed, and where the code leaves the note.

## The numbers
**Host instructions per `SVC`,** entry and return: one more on each kernel and on the mix, the note's bound. It is the
`or` of the pending word in the `SVC`'s common case.

| ELF | `SVC`s of the window | Before | After | Exception block | Return block |
|---|---:|---:|---:|---:|---:|
| `irqbench-svc-call` | 129 600 | 219.0 | 220.0 | 118.0 | 102.0 |
| `irqbench-svc-number` | 189 600 | 219.0 | 220.0 | 118.0 | 102.0 |
| `irqbench-svc-unprivileged` | 143 500 | 226.6 | 227.6 | 123.0 | 104.6 |
| `irqbench` | 132 530 | 221.4 | 222.4 | 119.6 | 102.8 |

"After" is counted as [the exceptions milestone's report](../exceptions/synchronous-exceptions-report.md) did: the
callgrind file of `./x bench` for the window, summed over the exception block and the return blocks of the run's block
map, over the window's `SVC`s. "Before" is that count of [derived-exceptions-report.md](../exceptions/derived-exceptions-report.md),
and the generated code of each window, which `./x bench main` gives, confirms the difference: it rises by exactly the
window's `SVC`s, 129 600, 189 600, 143 500, and 132 530.

**The 65 windows,** `./x bench main`: the largest move is `irqbench-svc-number`'s, +0.29 %.

| Windows | Generated code | Rust | Window |
|---|---:|---:|---:|
| the four of `irqbench` | +0.19 to +0.28 % | +1.03 to +3.36 % | +0.20 to +0.29 % |
| the six of `sigbench` | 0 | +0.00 to +0.02 % | +0.00 to +0.02 % |
| the 55 others | 0 | +0.00 to +0.70 % | +0.00 to +0.01 % |

- The Rust of `irqbench` rises by 6 116 to 6 817 instructions per window, most of it once per run: the exception block
  is longer, and the translator writes it. In the smallest Rust, 183 815 instructions, that is 3.36 %.
- The ask costs under 0.1 %, the note's estimate: `sigbench-deadline` +0.02 %, `sigbench` +681 167 of 9.7 G.
- `bench/numbers.toml` is written anew: the gate asks for it from 0.1 % on, which `irqbench`'s windows pass.

**The exit of a changed state,** read in the emitter's code: the flags and ITSTATE into their words, the cycles given
back, the pc and the reason into the context, and the jump to the exit stub. No compare, no branch, and no call.

**The guest cycles** don't change: the benchmark tests pass with their stored cycles as they were.

## The tests
26 tests, written before the code; 16 failed until it existed. The ten others state what the code did already and what
the change could break. 23 are in `crates/sim-arch-armv8m/tests/exceptions/asynchronous.rs`, three in
`crates/sim-model-cortex-m/tests/unit/asynchronous.rs`. Each scenario also runs cut at every cycle and ends with the
same state, cycles, and memory.

| Group of the note | Tests | What it showed |
|---|---:|---|
| the pseudocode | 7 | the lowest value, then the lowest number; a subpriority orders and preempts nothing; each mask; an active handler of a higher, an equal, and a lower priority |
| at a run's start | 4 | taken before the next instruction; held by PRIMASK; preempting `SVCall`; held by an equal priority to its tail chain |
| a decision made again | 2 | after `CPSIE` and between a return and its tail chain, the exception of higher priority is taken, and the first waits |
| a raised cause | 3 | `SVCall` waits for an exception of higher priority and is tail-chained at its return; else it is entered first |
| a return block | 1 | the return tail-chains, and pushes no frame |
| a prefix address in Thread mode | 1 | the exception is taken first, and the fetch's fault comes after its return, for both values of bit 0 |
| a sleeping and a halted core | 2 | the word stays empty; the halted core takes the exception after its resume |
| the derived entry's vectors | 3 | the handler; INVSTATE at it; the fetch's fault and no return |
| after a refused access | 3 | before the fault's entry, and inside an entry that a fault left |

**Each rule but one has a test that fails without it.** Eleven breakages of the code, one at a time, each failed one
test or more: `due` without its test of IPSR, of the prefix, of `derived`, of a cause, and of a decision; a tail chain
decided again as an entry; `ret` written where nothing is due; `due` called for a sleeping and a halted core; the
`SVC`'s common case without the pending word; the derived entry's exit through the lookup, and without the test of the
prefix.

The one without a test: the word `exception` is written only where an exception is due. With an `enter` that writes none
where nothing is due, every test of the two crates' `exceptions` and `unit` binaries passes. The two differ only where
the word holds a decision and nothing is due, and no run reaches that state: no instruction runs between a decision and
the next ask, so the masks and the active bits stay, and pending bits are only added. Only the tests' seam could clear
one there. The milestone's mutation run will show the rule as a survivor to sort.

## Where the code leaves the note
- **A derived entry with bit 0 set and an exception pended at the run's end inside the entry** is a test on the toy
  chip, in the group after a refused access, not on the exceptions tests' machine: only a target that ends the run at
  the faulting store leaves a run inside an entry. The exceptions tests hold the three vectors without a seam.
- **`ret` is written only where an exception is due.** The exit of a changed state wrote it wherever one pended. A
  masked exception would otherwise make `ret` depend on where runs split, which the split runs compare.
- **`enter` says whether an exception is due** and leaves the word alone where none is, for each of its callers, not
  for `due` alone. The two others, the exception block's decision and the return's, behave as before: after a cause or
  a return's fault pends, an exception is always due, and a return without a fault finds the word empty.
- **`ExceptionTaken`'s emitter ends before its branch,** which the common path and the derived entry's path each write:
  the note's "the same emitter called twice", with no flag for the exit.

## Left over
None.
