# The translator's overhead, profiled

Status: the report of [feature 5](../overhead-profile.md); it changes no behavior, and the human decides what changes
from it. Evidence, like the spikes' results: the script and its output, not a tool of `x`.

The translator runs the 20 benchmarks of the gate build at 3.84 host instructions per guest cycle in the bench window
that the speed check counts, and at 5.05 over the whole run. In the window, 98 % of the host instructions are the
generated code, and 61 % of the generated code is overhead around the guest's work: memory checks, flag stores, and
the budget. Over the whole run, compiling adds a fifth on top: about 20 000 host instructions per block.

## Files
| File | Holds |
|---|---|
| `README.md` | this report |
| [`overhead.py`](overhead.py) | the script: `collect` runs callgrind, `report` writes the tables, `hot` lists the hottest blocks |
| [`results.txt`](results.txt) | the output of `overhead.py report`, every table of this report and the per-benchmark rows |
| [`coremark-hot.txt`](coremark-hot.txt), [`nsichneu-hot.txt`](nsichneu-hot.txt) | the ten hottest blocks of each window: guest code, host code, each instruction's count and class |

## Commands
Every number below comes from these commands, run on the tree of this report's commit (rustc 1.99.0, valgrind 3.22.0,
GNU objdump 2.42, x86-64 Zen 4), in the repository's root:

```text
./x cargo build --release -p sim-model-cortex-m --example profile --features testing
E=$(uv run --no-project tools/bench/build.py)    # the gate build, key e33c2fad7
D=specs/planned/vectors-and-speed/overhead
uv run --no-project $D/overhead.py collect target/native/release/examples/profile $E target/profile
uv run --no-project $D/overhead.py report target/profile > $D/results.txt
uv run --no-project $D/overhead.py hot target/profile coremark $E/coremark.elf > $D/coremark-hot.txt
uv run --no-project $D/overhead.py hot target/profile nsichneu $E/nsichneu.elf > $D/nsichneu-hot.txt
```

`collect` runs, for each ELF, `valgrind --tool=callgrind --dump-instr=yes` on the example twice: the whole run, and the
window with `--toggle-collect=*profile::window*`. A second `collect` and `report` gave the same counts in the
generated code, and totals within 126 host instructions over all 20 benchmarks (in compiling and the start, the
allocator's). The window counts agree with `speed-baseline.toml`, which perf measures on the `bench` example, within
0.5 % (CoreMark 21 157 975 against 21 059 951; nsichneu 17 613 359 against 17 611 466).

The allocator's share of the compile and dispatch work in CoreMark's window (the only allocations in a window):

```text
callgrind_annotate --auto=no --threshold=100 target/profile/coremark.window.cg \
  | grep -E "malloc|free|realloc|memcpy|memmove|finish_grow|__rdl|__rust_|reserve|grow_one" \
  | awk '{gsub(",","",$1); s+=$1} END {print s}'
2533684
```

## Method
- **The run:** `examples/profile.rs` runs one benchmark on the CPU-only machine as `bench` does, resuming past
  `BKPT #1` and `#2`. The window, `BKPT #1` to `#2`, is the function `window`, never inlined. At the end the example
  writes the block map (`sim_engine::__private::blocks`) and the state's field offsets (`offset_of!`), and fails a run
  with a flush of the cache. No benchmark flushed.
- **The phases:**
  - start and ELF load: the whole run less the function `run` (the run loop) and less `write_map` (the profile's own
    output, left out);
  - compiling: the inclusive cost of `<Armv8m as Translate>::translate` and `BlockOut::finish`;
  - slow paths: the inclusive cost of `sim_engine::native::slow_load` and `slow_store`;
  - the stubs: the self cost at the arena's addresses before the first block;
  - the generated code: the self cost at the block map's addresses;
  - dispatch: the rest of `run`. That is `run_with`, `enter`, `exited`, chaining and filling, the cache lookups, and
    the protection changes of each patch and each placed block (inlined into `Translator::run` and
    `Translator::block`), and the layout's clone of each compile.
- **Inside the generated code:** each block's bytes, disassembled with objdump, each instruction weighted by its
  count. Each instruction gets one class by its operands and its neighbors, with the patterns of
  [The patterns](#the-patterns). Per block, the classified counts add up to the block's callgrind count, and the
  script checks this.

## The phases
### The whole run
| | CoreMark | nsichneu | all 20 |
|---|---|---|---|
| guest cycles | 4 395 924 | 4 633 310 | 93 096 113 |
| host instructions | 26 328 885 | 31 255 287 | 469 782 323 |
| per guest cycle | 5.99 | 6.75 | 5.05 |
| start and ELF load | 689 769 (2.6 %) | 641 596 (2.1 %) | 13 571 828 (2.9 %) |
| compiling | 8 861 446 (33.7 %) | 11 978 477 (38.3 %) | 96 140 052 (20.5 %) |
| dispatch | 790 900 (3.0 %) | 1 029 625 (3.3 %) | 8 104 034 (1.7 %) |
| stubs | 24 641 (0.1 %) | 28 454 (0.1 %) | 251 863 (0.1 %) |
| generated code | 15 962 129 (60.6 %) | 17 577 135 (56.2 %) | 351 714 546 (74.9 %) |
| slow paths | 0 | 0 | 0 |
| blocks compiled | 454 | 688 | 4 752 |
| compiling per block | 19 519 | 17 411 | 20 231 |

`cpu_only`, the ELF load and the machine, is 154 582 of CoreMark's start; the rest is the process's start and end.

### The bench window
| | CoreMark | nsichneu | all 20 |
|---|---|---|---|
| guest cycles | 4 352 816 | 4 622 446 | 83 627 614 |
| host instructions | 21 157 975 | 17 613 359 | 321 406 617 |
| per guest cycle | 4.86 | 3.81 | 3.84 |
| compiling | 4 951 448 (23.4 %) | 70 978 (0.4 %) | 5 958 641 (1.9 %) |
| dispatch | 389 949 (1.8 %) | 7 448 (0.0 %) | 528 332 (0.2 %) |
| stubs | 12 464 (0.1 %) | 287 (0.0 %) | 17 507 (0.0 %) |
| generated code | 15 804 114 (74.7 %) | 17 534 646 (99.6 %) | 314 902 137 (98.0 %) |
| slow paths | 0 | 0 | 0 |

- **Compiling** is the largest phase outside the generated code: 1.03 host instructions per guest cycle over the
  whole run, and 1.14 in CoreMark's window, whose one pass compiles most of its code inside the window. In CoreMark's
  window, the allocator, memcpy, and Vec growth take 2 533 684 of the 5 341 397 instructions of compiling and
  dispatch (47 %).
- **Dispatch** is at most 3.29 % of a whole run (nsichneu) and the stubs at most 0.12 % (cubic), by the
  per-benchmark phases of [results.txt](results.txt): chaining takes each exit to Rust once.
- **No benchmark calls a slow path:** they touch no MMIO, and a load from the flash takes the inline cold path.

## Inside the generated code
The bench window; percentages of the generated code. The whole run's shares differ by at most 0.6 points
([results.txt](results.txt)).

| class | CoreMark | nsichneu | all 20 |
|---|---|---|---|
| guest work | 5 590 824 (35.4 %) | 3 999 589 (22.8 %) | 123 123 538 (39.1 %) |
| region checks | 3 322 496 (21.0 %) | 4 919 152 (28.1 %) | 66 410 284 (21.1 %) |
| flag stores | 2 227 198 (14.1 %) | 3 077 510 (17.6 %) | 42 589 771 (13.5 %) |
| budget checks | 1 776 263 (11.2 %) | 2 308 142 (13.2 %) | 27 730 879 (8.8 %) |
| access moves | 1 132 642 (7.2 %) | 2 459 549 (14.0 %) | 18 798 445 (6.0 %) |
| R8-R12 loads | 355 123 (2.2 %) | 1 231 (0.0 %) | 8 240 172 (2.6 %) |
| exits | 564 455 (3.6 %) | 769 414 (4.4 %) | 8 634 027 (2.7 %) |
| alignment checks | 212 724 (1.3 %) | 28 (0.0 %) | 5 137 308 (1.6 %) |
| R8-R12 stores | 264 995 (1.7 %) | 1 (0.0 %) | 4 793 070 (1.5 %) |
| indirect table | 205 713 (1.3 %) | 12 (0.0 %) | 4 283 811 (1.4 %) |
| LDM staging | 141 354 (0.9 %) | 18 (0.0 %) | 3 577 930 (1.1 %) |
| flag loads | 9 487 (0.1 %) | 0 | 1 502 123 (0.5 %) |
| ITSTATE stores | 840 (0.0 %) | 0 | 80 779 (0.0 %) |
| slow-path glue | 0 | 0 | 0 |

What each class holds:
- **Region checks** (memory.rs:102-109): `lea ecx,[rax-base]; cmp ecx,last; ja` for each access, 15.8 % of the
  generated code over all 20, and the region's host address loaded from the context before each access,
  `mov r64,[r15+host]`, 4.7 %. A load from the flash first fails the RAM's check, then passes the flash's on the cold
  path and jumps back: 1 766 863 such jumps over all 20.
- **Flag stores**, by the look-ahead rule ([The patterns](#the-patterns)):

  | before | CoreMark | nsichneu | all 20 |
  |---|---|---|---|
  | an exit | 1 662 916 (10.5 %) | 3 077 504 (17.6 %) | 19 151 947 (6.1 %) |
  | an access | 218 364 (1.4 %) | 6 (0.0 %) | 8 703 756 (2.8 %) |
  | a clobbering scope | 293 954 (1.9 %) | 0 | 10 317 382 (3.3 %) |
  | other flag-changing code: a condition's join, a test of the flags' words, a setter that keeps C or V | 51 964 (0.3 %) | 0 | 4 416 686 (1.4 %) |

  An exit stores each flag that is only in EFLAGS: after a compare, all four, on each path of the conditional
  branch, as the hottest blocks show.
- **Budget checks:** `mov ecx,cycles; sub [r15+budget],rcx; js` at each exit, 3 instructions; with the chained
  `jmp`, a block's exit costs 4 host instructions.
- **Access moves:** the address into eax and a store's value into edx before an access, and a load's value out of
  eax after it. Of these, 6 952 728 (2.2 % over all 20; 7.0 % of nsichneu's) are a `mov eax,r32` that the next
  instruction, the address's `lea eax,[r32+offset]`, overwrites: dead.
- **R8 to R12:** the loads and stores of the unmapped registers' state words, 4.1 % over all 20; nsichneu uses almost none (1 232).
- **Exits:** the chained `jmp`, and the cold paths that leave for the engine.
- **The indirect table** (block.rs:409-421): the 7 instructions of a lookup.
- **Guest work:** everything else. That is the ALU, the compares, the conditional jumps, the address arithmetic,
  and the one host load or store of each access.

## The hottest blocks
The bench window only, the count the speed check compares; the full listings are [coremark-hot.txt](coremark-hot.txt)
and [nsichneu-hot.txt](nsichneu-hot.txt). The whole run adds little to the generated code: 1.0 % on CoreMark
(15 962 129 against 15 804 114) and 0.2 % on nsichneu (17 577 135 against 17 534 646), so its hottest blocks are the
same code; what the whole run adds is compiling, in the phases above.

| CoreMark pc | share of the generated code | guest instructions | host per entry | guest work | region checks | flag stores |
|---|---|---|---|---|---|---|
| 0x80006ac | 10.5 % | 6 | 28 | 28.6 % | 28.6 % | 14.3 % |
| 0x80010b6 | 8.2 % | 9 | 50 | 52.0 % | 16.0 % | 8.0 % |
| 0x8001052 | 6.6 % | 6 | 40 | 42.5 % | 20.0 % | 12.5 % |
| 0x800069e | 5.1 % | 4 | 27 | 22.2 % | 29.6 % | 14.8 % |
| 0x8000720 | 4.8 % | 4 | 26 | 23.1 % | 30.8 % | 15.4 % |
| 0x8000698 | 3.4 % | 3 | 18 | 22.2 % | 22.2 % | 22.2 % |
| 0x800146c | 2.7 % | 4 | 43 | 30.2 % | 37.2 % | 0 |
| 0x800071c | 2.6 % | 2 | 14 | 28.6 % | 28.6 % | 0 |
| 0x80014c8 | 2.4 % | 3 | 49 | 30.6 % | 24.5 % | 0 |
| 0x8001c48 | 2.2 % | 48 | 261 | 52.5 % | 24.5 % | 6.9 % |

nsichneu's profile is flat: its hottest block is 0.3 % of the generated code, and the next nine, 0.2 % each, are
the same shape. Each is two loads, a compare, and a conditional branch, in 26 host instructions per entry: 6 guest
work, 8 region checks, 4 access moves (2 dead), 4 flag stores before the exit, 3 budget, and 1 chained jump.

## The patterns
The script matches these patterns in this order; each instruction takes the first that matches.
- **indirect table:** the `cmp dword [r15+rcx+table],eax` and the 4 instructions before it and 2 after it.
- **budget checks:** `mov ecx,imm` followed by `sub qword [r15+d],rcx`, and the `js` after them; a `jmp` to an address
  right after that `js` is an exit to the next block.
- **region checks:** `lea ecx,[rax+d]; cmp ecx,imm; ja`; a `mov r64,qword [r15+d]` without an index; a `jmp` right
  after a load from `[rdx+rcx]` (the flash path's jump back).
- **alignment checks:** `test r32,1|3` and the `jne` after it (BX's `test al,1` stays guest work).
- **slow-path glue:** `call` and the `movabs rax` before it; `mov rdi,r15` and the two moves before it; `push`, `pop`,
  `lea rsp,[rsp+-8]`; `bt rax,32` and the jump after it; `mov ecx,edx` before the call.
- **LDM staging:** `lea rsp,[rsp+-64]` and every `mov` to or from `[rsp+d]`.
- **exits:** a `mov` to `[r15+d]`, `mov rcx,imm` and `jmp rcx`, `lea rax,[rip+d]`; and `mov eax,r32` right before a
  budget check.
- **the state's words**, by the offsets the example writes: a store to N, Z, C, or V is a flag store, any other
  access to them a flag load; R8 to R12 loads and stores; an ITSTATE store; any other word is "other state words"
  (none ran).
- **access moves:** `mov eax|edx,r32` or `xchg` with a region or alignment check within the next 3 instructions;
  `mov r32,eax` right after a load from `[rdx+rcx]`.
- **guest work:** the rest.

The look-ahead rule of the flag stores: in a run of flag and ITSTATE stores, the first instruction after the run
decides. A budget check, an exit, a store to EPSR.T or the exception word, or the block's end make it "before an
exit". Otherwise a region check, an alignment check, an access move, or LDM's stage among the next 4 instructions
make it "before an access". Otherwise the rest is "before other flag-changing code" where an unconditional `jmp`
follows the run or comes right before it (a condition's join, emitter.rs `join`), where the next instruction reads a
flag's word (a test of the flags' words), or where the run stores only C or V (a setter that keeps them,
flags.rs `before_flags`). Anything else is "around a clobbering scope" (flags.rs `clobber`): the run stores
the flags only in EFLAGS before code that changes EFLAGS but no Arm flag, such as a saturating add's `add` and `jno`.

## Limits
- The context's offsets, `[r15+d]`, are classified by shape, since `Context` is `pub(crate)` and the example
  can't write them: any `mov r64,[r15+d]` without an index counts as a region check's host address load. This
  changes no number while no slow path runs, and none runs in the 20 benchmarks.
- The classes come from the operands' shapes, so one emitter's instruction used for two purposes takes one class:
  a `mov eax,r32` before a lookup is an exit, one before an access an access move, and an address's `lea` is guest
  work, though it exists only for the region check.
- The guest instructions of a hot block are read from the ELF up to and including the first branch or pc write, or
  48 instructions; the block map holds only a block's first pc.
- Callgrind counts instructions, not cycles: the profile weighs a `setcc` to memory the same as an `add`.
- Every number is a count on one host; the speed check's perf counts agree with the window within 0.5 %.
- A state field's width changes no count: a flag store is one `setcc` and a register's word one `mov`, whatever the
  field's type (feature 6).
