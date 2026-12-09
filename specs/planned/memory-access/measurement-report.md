# Report: the measurement of the path

Status: feature 7 of [memory-access](README.md), design note [measurement.md](measurement.md); every number from
deterministic counts except [Wall time](#wall-time), from the quiet rerun. It holds where the host instructions
of every access go on the 55 benchmarks, which accesses each fast-path idea serves, what bounds any fast path, and the
ideas ranked; the human decides the fast path from it (features 8 and on). The report recommends no design.

## Summary
- **An access costs 264 to 317 host instructions** on the path (281 on CoreMark), against 5.0 to 7.4 on today's
  inline path at 865aa8648. The largest parts are the alignment (88 to 97 per access, 111 on `membench-arrays-dot`: `Armv8m::align`, `Pieces`, and
  the loops over the pieces), the target's function (42 to 61, 71 on `dot`; a RAM read 59, of which `memcpy` is about 16), the
  call (48 to 51, 7.7 of them generated), the lookup (39 on the CPU-only machine, 48 on the bench machine), and the
  register saves (24: 6 pushes and 6 pops on each side). Every benchmark's split leaves 1.7 to 2.7 % of its access
  cost unattributed (line 0 of inlined code), under the note's 5 %, so no probe was needed.
- **The bound:** with every access free, the window is the cost outside the accesses. It is below the baseline on
  all 55 benchmarks: on the 38 that today's translator ran, by 2.8 % (`membench-arrays-biquad`) to 58.0 %
  (`embench-statemate`), and by 25.4 % in the sum of their windows. The bound puts no benchmark out of reach.
- **Every instruction per served access counts:** about 5 % of the estimate on a benchmark with 5 accesses per 100
  generated instructions, the concept's figure; CoreMark's grant at today's cost plus one load rises 7.0 %. The
  ideas' extra instructions are estimates (a grant's slot 1, a page table's entry 2); with both at 0, so that a served
  access costs today's inline path (`rank.py --today-cost`; an event's record keeps its 4), 21 (grants) and 23 (the
  others) of the 38 stay inside 2 %, against 5 and 1 with them.
- **Unaligned accesses** dominate where they occur: `membench-arrays-dot`'s 34 128 (16 % of its accesses) put it
  about 70 % over its baseline under every idea, since each leaves them on the path; `membench-arrays-hash`'s 6 682 put
  it 25 to 35 % over.
- **Sites keep their target:** 17 sites of the 55 benchmarks (the mixes' counted apart) reach two targets (copies from flash and RAM through
  one load), with 2 500 switches in all; no site reaches both RAM and a bench peripheral.
- **The ranking** by the windows' sum against the baselines' over all 55 benchmarks: events, register descriptions,
  pages (1 KB and 4 KB equal), grants per site. Over the 38 with today's baseline, grants per site come first
  (window +11.9 %, estimate +4.5 %, 5 inside 2 %), since they cost the least per served access; the others give
  +19.1 % and +12.4 %, 1 inside 2 %. The bench peripherals' polled registers (`STATUS`, `UP`, `VALUE`, `RX`) stay on
  the path under every idea.

## How the numbers were taken
From the repository root, at this feature's tip; `S` is `target/scratch/f7`, `M` is
`specs/planned/memory-access/measurement`, `E` the directory of the gate's ELFs (`build.elf_dir()`), and `R` the
line-table build's examples. Each callgrind run is counts.py's command (counts.py:301-302); load changes no number.
Of this run's `S`, the final wall-time table is kept as
[spikes/data/f7/quiet-final.txt](spikes/data/f7/quiet-final.txt); its split, counts, source tree, and the reference
runs' logs weren't kept, and the numbers here stand.

```sh
# the split: the product's runners with line tables, in a target directory of their own
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_TARGET_DIR=$PWD/target/f7-lines \
    ./x cargo build --release -p sim-model-cortex-m --example profile --features testing
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_TARGET_DIR=$PWD/target/f7-lines \
    ./x cargo build --release -p sim-model-bench --example bench-machine-profile
# per benchmark B, in $S/split/B, with the runner of its machine (bench-machine-profile for membench-registers):
valgrind -q --tool=callgrind --smc-check=all --dump-instr=yes --collect-jumps=yes \
    '--toggle-collect=*profile::window*' --callgrind-out-file=callgrind.out $R/profile $E/B.elf map
uv run --no-project python -I $M/split.py $S/split/B $R/profile
# today's translator: ./x bench in a tree of 865aa8648 (git archive), then its inline path
./x bench                                    # in $S/src-865: every number equal to 865aa8648's file
uv run --no-project python -I $M/split.py $S/src-865/target/bench/counts/B --today
# the counts: the study branch's runners (CARGO_TARGET_DIR=$PWD/target/f7-study), run twice, without callgrind
$PWD/target/f7-study/release/examples/profile $E/B.elf map    # in $S/counts/B and in $S/counts2/B
uv run --no-project python -I $M/sites.py $S/counts $S/sites.json --twice $S/counts2 --split $S/split
# the baselines' files and the ranking
git show 865aa8648:bench/numbers.toml > $S/numbers-865.toml   # likewise 741e5e2e3 and 3ac6d5b3b
uv run --no-project python -I $M/rank.py bench/numbers.toml $S/numbers-865.toml $S/numbers-741.toml \
    $S/numbers-6b.toml $S/split $S/src-865/target/bench/counts $S/sites.json $S/rank.json
uv run --no-project python -I $M/rank.py bench/numbers.toml $S/numbers-865.toml $S/numbers-741.toml \
    $S/numbers-6b.toml $S/split $S/src-865/target/bench/counts $S/sites.json $S/rank-today.json --today-cost
```

The scripts read every benchmark name through `common.renamed`, so 865aa8648's runs and files, under the old Embench
names, meet the tip's `embench-` names; the run directories carry the tip's names.

- **The study branch** is `memory-access-f7-study`, tip 70fa52b63, local, unmerged, and unpushed
  ([Decisions](measurement.md#decisions), 4). Its one commit sits on 40bcc3f36, this feature's first commit before
  the squash, whose twin on the milestone branch is 71a1183e5 (the same tree); it holds the probe
  (`crates/sim/src/memory/probe.rs`), its hooks in `Soc::read` and `::write`, the site passed to the helper, and the
  runners' `counts.tsv` at the window's end.
- **The baselines** ([milestone](README.md#goal)): 865aa8648's file for the 20 benchmarks and the two data mixes with
  their kernels; 741e5e2e3's for `membench-code`; 3ac6d5b3b's (6b's, equal to this tip's) for `membench-registers`.
  The 38 ELFs that 865aa8648's file holds are the tip's, by their hashes, so the files compare directly (the note's
  fallback, `rank.py` reading both); `./x bench` in a tree of 865aa8648 reproduced every number of its file.
- **The 2 % target** is judged as [Decisions](measurement.md#decisions), 6 has it: the larger of the estimate's and
  the window instructions' rise over the baseline, as `tools/gate/speed.py:40-50` does.

## The split
Each access is one execution of `call rax`; every `call rax` of the generated code calls `helper`. On the generated
side, `split.py` walks back from each `call rax` over the call's moves, the saves, a store's `mov ecx, edx` and
operand moves (or an LDM's word address), the stage's `lea rsp`, and the flag stores, then forward over the
restores, `bt`, `jc`, and a load's `movsx` or the stage's store; it matches the code test (`cmp BYTE [r15 + changed],
0` and `jne`) and the stage's other instructions anywhere. On the Rust side, it counts each instruction under
`helper`'s call tree once, maps it through `addr2line -i` to the innermost frame inside a part's range, gives every
function that Described's function pointer calls, and what they call, to the target's function, and gives the
helper's pushes at entry and pops before `ret` to the saves. `memcpy`, which the translator calls too, counts with the
share of its calls from the tree.

The table at the study branch's cut (its product lines are this tip's, which equal 21a8d89a9's in these files):

| Part | Generated code | Rust |
|---|---|---|
| the register saves | pushes and pops of `layout.saved`, `lea rsp` by 8 (exec/block.rs:748-769) | `helper`'s prologue and epilogue |
| the call | a store's operand moves (translate/memory.rs:103-112), `mov ecx, edx` (block.rs:738), `mov esi`, `mov edx`, `mov rdi`, `mov rax`, `call rax`, `bt`, `jc` (block.rs:757-763, :771), a load's `movsx` (memory.rs:74-77) | native.rs:377-393, :307-319, :359-368, :348-349 |
| the flag stores | the stores to `n`, `z`, `c`, `v`, `itstate` before the call (memory.rs:63-68) | none |
| the instant | none | native.rs:323-333 |
| the alignment | none | translate/mod.rs:561-563, memory_map.rs:26-33, sim's memory.rs:611-660 and :891-937 |
| the lookup | none | memory.rs:956-964 and :531-542 |
| the target's function | none | what Described's pointer calls (memory.rs:532, :541) run |
| the code test | `cmp`, `jne` after a store instruction (block.rs:779-784) | native.rs:351-355, memory.rs:926 and :940-954 |
| the stage | `lea rsp` by 64, the words' addresses, their stores and loads (memory.rs:120-139) | none |

Within one frame the narrowest range wins (memory.rs:926 inside :891-937). Line 0 of inlined code in a frame with no
caller inside a range stays unattributed: 2 per access in `helper` itself, and parts of `Soc::write` and `align`.

### The checks
- **The same code:** each benchmark's line-table window equals `bench/numbers.toml`'s `generated` plus `rust`
  exactly, on all 55 (`rank.py` lists any difference; it lists none).
- **The split adds up:** per benchmark the Rust parts and the unattributed sum to the helper's inclusive cost within
  20 instructions (`memcpy`'s share, rounded), and the calls of the targets' functions equal the target part within
  0.01 %; the unattributed share is 1.67 % (`embench-edn`) to 2.67 % (`membench-registers-writes`).
- **The counts are the product's:** the study branch's calls equal the executions of `call rax` in the product's
  run on all 55; its class `bench` passes with the stored cycles (`./x cargo nextest run -p sim-model-cortex-m -p
  sim-model-bench --no-fail-fast -P bench --cargo-profile release`, with `SIM_BENCH=$E` and the study's target
  directory: 58 of 58); two runs give byte-identical `counts.tsv` on all 56 (with `code-self-modifying`).
- **The bench registers:** each `membench-registers` ELF's accesses to the bench window equal 6a's accesses per call
  ([its sizes](bench-peripherals-competitors-report.md#the-sizes-and-the-mix)) times the gate build's calls, exactly:
  `poll-short` 982 600, `poll-long` 1 008 794, `timebase` 987 000, `status` 960 000, `items` 1 026 000, `writes`
  1 001 000, `config` 1 048 800, the mix 999 968; the main makes none in the window.
- **Today's accesses:** at 865aa8648 each benchmark's first region checks equal the tip's accesses, on all 38.

### Per access
Host instructions per access, generated and Rust together, in the window of the gate's build; "Unattributed" is the
access cost the parts don't hold.

| Benchmark | Accesses | Per access | Saves | Call | Flags | Instant | Alignment | Lookup | Target | Code test | Stage | Unattributed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 807 554 | 280.6 | 24.0 | 49.2 | 0.0 | 8.0 | 92.4 | 39.2 | 59.1 | 2.9 | 0.2 | 5.6 |
| `embench-aha-mont64` | 90 559 | 288.0 | 24.0 | 50.1 | 0.0 | 8.0 | 94.3 | 39.5 | 57.4 | 6.5 | 0.9 | 7.1 |
| `embench-crc32` | 870 754 | 276.8 | 24.0 | 49.0 | 0.0 | 8.0 | 90.4 | 39.2 | 57.8 | 2.6 | 0.0 | 5.8 |
| `embench-cubic` | 424 424 | 286.2 | 24.0 | 49.8 | 0.1 | 8.0 | 93.4 | 39.5 | 57.5 | 5.3 | 1.8 | 6.8 |
| `embench-edn` | 1 123 627 | 282.2 | 24.0 | 48.9 | 0.0 | 8.0 | 94.5 | 39.1 | 60.9 | 1.9 | 0.0 | 4.7 |
| `embench-huffbench` | 672 377 | 283.7 | 24.0 | 49.7 | 0.0 | 8.0 | 93.2 | 39.4 | 58.3 | 5.0 | 0.0 | 6.1 |
| `embench-matmult-int` | 1 418 147 | 282.9 | 24.0 | 49.5 | 0.0 | 8.0 | 92.7 | 39.4 | 58.1 | 4.9 | 0.0 | 6.3 |
| `embench-minver` | 477 880 | 285.9 | 24.0 | 49.9 | 0.0 | 8.0 | 93.8 | 39.5 | 57.8 | 5.8 | 0.5 | 6.6 |
| `embench-nbody` | 232 379 | 285.5 | 24.0 | 49.7 | 0.0 | 8.0 | 93.1 | 39.4 | 57.7 | 4.9 | 2.0 | 6.7 |
| `embench-nettle-aes` | 950 453 | 273.1 | 24.0 | 48.4 | 0.0 | 8.0 | 89.0 | 39.1 | 58.2 | 1.0 | 0.1 | 5.3 |
| `embench-nettle-sha256` | 668 815 | 282.5 | 24.0 | 49.5 | 0.0 | 8.0 | 92.6 | 39.4 | 58.1 | 4.6 | 0.2 | 6.2 |
| `embench-nsichneu` | 1 229 786 | 271.1 | 24.0 | 48.0 | 0.0 | 8.0 | 88.0 | 39.0 | 59.0 | 0.0 | 0.0 | 5.0 |
| `embench-picojpeg` | 1 027 452 | 289.2 | 24.0 | 50.1 | 0.0 | 8.0 | 96.4 | 39.5 | 59.2 | 5.8 | 0.2 | 6.0 |
| `embench-qrduino` | 696 984 | 275.8 | 24.0 | 48.5 | 0.0 | 8.0 | 90.3 | 39.1 | 59.1 | 1.7 | 0.1 | 4.9 |
| `embench-sglib-combined` | 937 739 | 281.3 | 24.0 | 49.3 | 0.0 | 8.0 | 92.0 | 39.3 | 58.2 | 3.9 | 0.5 | 6.1 |
| `embench-slre` | 738 449 | 283.1 | 24.0 | 49.5 | 0.1 | 8.0 | 92.6 | 39.4 | 57.9 | 4.4 | 0.9 | 6.3 |
| `embench-st` | 256 164 | 286.3 | 24.0 | 49.8 | 0.0 | 8.0 | 93.4 | 39.5 | 57.6 | 5.2 | 2.0 | 6.8 |
| `embench-statemate` | 954 517 | 291.9 | 24.0 | 50.7 | 0.0 | 8.0 | 96.5 | 39.6 | 57.9 | 8.3 | 0.1 | 6.8 |
| `embench-ud` | 768 584 | 281.9 | 24.0 | 49.4 | 0.1 | 8.0 | 92.1 | 39.3 | 58.0 | 4.3 | 0.3 | 6.4 |
| `embench-wikisort` | 489 064 | 287.7 | 24.0 | 50.0 | 0.0 | 8.0 | 94.1 | 39.5 | 57.7 | 6.1 | 1.5 | 6.8 |
| `membench-system-queue` | 781 561 | 283.0 | 24.0 | 49.5 | 0.1 | 8.0 | 92.6 | 39.4 | 57.9 | 4.9 | 0.2 | 6.5 |
| `membench-system-stream` | 676 838 | 284.7 | 24.0 | 49.5 | 0.0 | 8.0 | 93.8 | 39.5 | 58.7 | 4.9 | 0.4 | 6.0 |
| `membench-system-lists` | 925 617 | 281.5 | 24.0 | 49.2 | 0.0 | 8.0 | 92.2 | 39.3 | 58.5 | 3.5 | 0.9 | 6.0 |
| `membench-system-alloc` | 607 881 | 284.9 | 24.0 | 49.5 | 0.0 | 8.0 | 94.2 | 39.4 | 58.8 | 4.6 | 0.3 | 6.0 |
| `membench-system-packets` | 782 188 | 284.0 | 24.0 | 49.4 | 0.0 | 8.0 | 93.7 | 39.4 | 59.0 | 4.4 | 0.3 | 5.7 |
| `membench-system-calls` | 1 299 961 | 284.6 | 24.0 | 49.7 | 0.0 | 8.0 | 93.1 | 39.4 | 57.6 | 5.0 | 1.1 | 6.7 |
| `membench-system-copies` | 789 922 | 283.7 | 24.0 | 49.6 | 0.0 | 8.0 | 93.0 | 39.4 | 58.1 | 4.9 | 0.5 | 6.3 |
| `membench-system-interpreter` | 530 361 | 278.0 | 24.0 | 48.9 | 0.2 | 8.0 | 90.9 | 39.2 | 58.4 | 2.7 | 0.3 | 5.5 |
| `membench-arrays-dot` | 215 249 | 317.1 | 24.0 | 48.5 | 0.0 | 8.0 | 110.8 | 46.0 | 70.8 | 1.1 | 0.1 | 7.9 |
| `membench-arrays-biquad` | 67 231 | 280.9 | 24.0 | 49.2 | 0.0 | 8.0 | 92.2 | 39.3 | 58.6 | 3.6 | 0.1 | 6.0 |
| `membench-arrays-fft` | 1 014 343 | 280.9 | 24.0 | 49.3 | 0.0 | 8.0 | 91.9 | 39.3 | 58.0 | 4.0 | 0.3 | 6.2 |
| `membench-arrays-strided` | 178 377 | 285.6 | 24.0 | 49.8 | 0.0 | 8.0 | 93.9 | 39.4 | 57.9 | 5.8 | 0.0 | 6.7 |
| `membench-arrays-cipher` | 895 359 | 278.9 | 24.0 | 48.7 | 0.0 | 8.0 | 91.3 | 39.5 | 59.2 | 2.2 | 0.6 | 5.5 |
| `membench-arrays-hash` | 585 092 | 286.9 | 24.0 | 49.6 | 0.0 | 8.0 | 94.4 | 40.2 | 59.1 | 4.7 | 0.1 | 6.7 |
| `membench-arrays-bignum` | 903 526 | 282.0 | 24.0 | 49.4 | 0.0 | 8.0 | 92.2 | 39.4 | 57.9 | 4.5 | 0.1 | 6.4 |
| `membench-arrays-pixels` | 478 309 | 289.2 | 24.0 | 50.0 | 0.0 | 8.0 | 96.2 | 39.5 | 58.7 | 6.3 | 0.1 | 6.3 |
| `membench-system` | 3 129 581 | 283.8 | 24.0 | 49.5 | 0.0 | 8.0 | 93.2 | 39.4 | 58.2 | 4.6 | 0.6 | 6.2 |
| `membench-arrays` | 5 137 963 | 289.3 | 24.0 | 49.3 | 0.0 | 8.0 | 96.2 | 40.6 | 60.6 | 3.9 | 0.2 | 6.5 |
| `membench-code-queue` | 781 561 | 290.9 | 24.0 | 49.5 | 0.1 | 8.0 | 92.6 | 39.4 | 57.9 | 12.5 | 0.2 | 6.9 |
| `membench-code-stream` | 676 838 | 292.9 | 24.0 | 49.5 | 0.0 | 8.0 | 93.8 | 39.5 | 58.8 | 12.5 | 0.4 | 6.3 |
| `membench-code-lists` | 925 617 | 287.6 | 24.0 | 49.2 | 0.0 | 8.0 | 92.2 | 39.3 | 58.5 | 9.2 | 0.9 | 6.3 |
| `membench-code-alloc` | 607 881 | 292.7 | 24.0 | 49.5 | 0.0 | 8.0 | 94.2 | 39.4 | 58.9 | 12.0 | 0.3 | 6.4 |
| `membench-code-packets` | 782 188 | 291.3 | 24.0 | 49.4 | 0.0 | 8.0 | 93.7 | 39.4 | 59.1 | 11.2 | 0.3 | 6.1 |
| `membench-code-calls` | 1 299 961 | 293.6 | 24.0 | 49.7 | 0.0 | 8.0 | 93.1 | 39.4 | 57.7 | 13.4 | 1.1 | 7.1 |
| `membench-code-copies` | 789 922 | 292.0 | 24.0 | 49.6 | 0.0 | 8.0 | 93.0 | 39.4 | 58.1 | 12.7 | 0.5 | 6.7 |
| `membench-code-interpreter` | 530 361 | 282.8 | 24.0 | 48.9 | 0.2 | 8.0 | 90.9 | 39.2 | 58.7 | 6.9 | 0.3 | 5.7 |
| `membench-code` | 3 129 581 | 291.9 | 24.0 | 49.5 | 0.0 | 8.0 | 93.2 | 39.4 | 58.3 | 12.2 | 0.6 | 6.6 |
| `membench-registers-poll-short` | 1 060 801 | 268.0 | 24.0 | 48.4 | 0.0 | 8.0 | 89.2 | 48.1 | 43.5 | 1.3 | 0.0 | 5.4 |
| `membench-registers-timebase` | 1 680 001 | 272.5 | 24.0 | 48.7 | 0.0 | 8.0 | 90.1 | 48.2 | 45.3 | 2.2 | 0.2 | 5.7 |
| `membench-registers-status` | 2 000 001 | 281.0 | 24.0 | 49.1 | 0.1 | 8.0 | 91.3 | 48.3 | 50.5 | 3.4 | 0.4 | 6.1 |
| `membench-registers-items` | 5 710 001 | 286.1 | 24.0 | 49.2 | 0.0 | 8.0 | 92.7 | 48.3 | 54.8 | 3.6 | 0.0 | 5.7 |
| `membench-registers-writes` | 1 370 201 | 288.5 | 24.0 | 51.0 | 0.0 | 8.0 | 97.1 | 48.7 | 42.4 | 9.6 | 0.0 | 7.7 |
| `membench-registers-config` | 3 003 901 | 283.6 | 24.0 | 49.5 | 0.0 | 8.0 | 92.6 | 48.4 | 49.7 | 4.5 | 0.5 | 6.3 |
| `membench-registers-poll-long` | 1 010 129 | 264.1 | 24.0 | 48.0 | 0.0 | 8.0 | 88.0 | 48.0 | 43.0 | 0.0 | 0.0 | 5.0 |
| `membench-registers` | 1 489 296 | 274.8 | 24.0 | 48.8 | 0.0 | 8.0 | 90.5 | 48.2 | 47.0 | 2.4 | 0.1 | 5.7 |

- **The parts are nearly the same on every benchmark:** the path's cost is the access's, not the
  benchmark's, but for the code test, which grows with the writes (up to 13 per access on `membench-code`), and the
  unaligned accesses. The register saves are always 24 (12 generated, 12 in the helper), the instant 8, the flag stores
  under 0.1 (the flags are in their words at nearly every access).
- **The target's function per piece** (`rank.py`, `target_per_piece`): a RAM read 59 to 62, a RAM write 56 to 57, a
  flash read 58 to 59, on every benchmark; a bench register read 43 and a write 38 (`membench-registers-poll-short`).
  Inside a RAM read, `Ram::read` copies its bytes with `memcpy` (about 16 instructions per access on CoreMark).
- **The common Rust parts** (all but the target's function, with the unattributed): 193 to 215 per access, 224 on `membench-arrays` and 227 on
  `membench-arrays-dot`, whose unaligned accesses run the loops over the pieces two or three times.
- **The two outliers:** `membench-arrays-dot` (317 per access, 16 % of its accesses unaligned) and the bench machine's
  lookup (48 against 39: three windows, not two). The note's probe condition (over 20 % apart at a like mix) holds for
  neither, since their mixes differ, so no probe ran.

## The counts
From the study branch's probe, in the gate build's window. "Sites" are the guest pcs of access instructions that ran;
"With 2 targets" those whose accesses reached two targets; "Switches" the accesses to another target than the site's
last, its first access left out. "Flash", "RAM", and "Bench" count accesses by the target of their first piece.

| Benchmark | Sites | With 2 targets | Switches | Unaligned | Refused | Flash | RAM | Bench | Writes to a target with code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 284 | 0 | 0 | 0 | 0 | 23 070 | 784 484 | 0 | 0 |
| `embench-aha-mont64` | 52 | 0 | 0 | 0 | 0 | 1 | 90 558 | 0 | 0 |
| `embench-crc32` | 11 | 0 | 0 | 0 | 0 | 522 411 | 348 343 | 0 | 0 |
| `embench-cubic` | 395 | 0 | 0 | 0 | 0 | 47 160 | 377 264 | 0 | 0 |
| `embench-edn` | 126 | 0 | 0 | 0 | 0 | 70 297 | 1 053 330 | 0 | 0 |
| `embench-huffbench` | 113 | 0 | 0 | 0 | 0 | 5 566 | 666 811 | 0 | 0 |
| `embench-matmult-int` | 20 | 0 | 0 | 0 | 0 | 230 | 1 417 917 | 0 | 0 |
| `embench-minver` | 112 | 0 | 0 | 0 | 0 | 25 531 | 452 349 | 0 | 0 |
| `embench-nbody` | 87 | 0 | 0 | 0 | 0 | 17 612 | 214 767 | 0 | 0 |
| `embench-nettle-aes` | 218 | 0 | 0 | 0 | 0 | 586 562 | 363 891 | 0 | 0 |
| `embench-nettle-sha256` | 230 | 1 | 950 | 0 | 0 | 94 525 | 574 290 | 0 | 0 |
| `embench-nsichneu` | 1006 | 0 | 0 | 0 | 0 | 2 | 1 229 784 | 0 | 0 |
| `embench-picojpeg` | 342 | 0 | 0 | 0 | 0 | 108 289 | 919 163 | 0 | 0 |
| `embench-qrduino` | 740 | 1 | 9 | 0 | 0 | 62 083 | 634 901 | 0 | 0 |
| `embench-sglib-combined` | 252 | 0 | 0 | 0 | 0 | 48 519 | 889 220 | 0 | 0 |
| `embench-slre` | 134 | 1 | 219 | 0 | 0 | 112 421 | 626 028 | 0 | 0 |
| `embench-st` | 88 | 0 | 0 | 0 | 0 | 8 840 | 247 324 | 0 | 0 |
| `embench-statemate` | 237 | 0 | 0 | 0 | 0 | 15 712 | 938 805 | 0 | 0 |
| `embench-ud` | 73 | 0 | 0 | 0 | 0 | 8 869 | 759 715 | 0 | 0 |
| `embench-wikisort` | 211 | 0 | 0 | 0 | 0 | 9 163 | 479 901 | 0 | 0 |
| `membench-system-queue` | 80 | 0 | 0 | 0 | 0 | 3 060 | 778 501 | 0 | 0 |
| `membench-system-stream` | 170 | 0 | 0 | 1 176 | 0 | 78 057 | 598 781 | 0 | 0 |
| `membench-system-lists` | 135 | 0 | 0 | 0 | 0 | 59 228 | 866 389 | 0 | 0 |
| `membench-system-alloc` | 144 | 0 | 0 | 0 | 0 | 35 685 | 572 196 | 0 | 0 |
| `membench-system-packets` | 363 | 0 | 0 | 1 632 | 0 | 58 293 | 723 895 | 0 | 0 |
| `membench-system-calls` | 172 | 0 | 0 | 0 | 0 | 152 910 | 1 147 051 | 0 | 0 |
| `membench-system-copies` | 78 | 4 | 628 | 0 | 0 | 19 513 | 770 409 | 0 | 0 |
| `membench-system-interpreter` | 201 | 0 | 0 | 0 | 0 | 204 800 | 325 561 | 0 | 0 |
| `membench-arrays-dot` | 140 | 0 | 0 | 34 128 | 0 | 81 848 | 133 401 | 0 | 0 |
| `membench-arrays-biquad` | 82 | 0 | 0 | 0 | 0 | 1 995 | 65 236 | 0 | 0 |
| `membench-arrays-fft` | 135 | 0 | 0 | 0 | 0 | 147 315 | 867 028 | 0 | 0 |
| `membench-arrays-strided` | 63 | 0 | 0 | 0 | 0 | 880 | 177 497 | 0 | 0 |
| `membench-arrays-cipher` | 319 | 0 | 0 | 3 355 | 0 | 116 937 | 778 422 | 0 | 0 |
| `membench-arrays-hash` | 88 | 3 | 205 | 6 682 | 0 | 124 163 | 460 929 | 0 | 0 |
| `membench-arrays-bignum` | 41 | 0 | 0 | 0 | 0 | 525 | 903 001 | 0 | 0 |
| `membench-arrays-pixels` | 85 | 0 | 0 | 0 | 0 | 59 592 | 418 717 | 0 | 0 |
| `membench-system` | 1312 | 4 | 364 | 1 776 | 0 | 294 371 | 2 835 210 | 0 | 0 |
| `membench-arrays` | 910 | 3 | 125 | 148 520 | 0 | 662 193 | 4 475 770 | 0 | 0 |
| `membench-code-queue` | 80 | 0 | 0 | 0 | 0 | 0 | 781 561 | 0 | 295 861 |
| `membench-code-stream` | 170 | 0 | 0 | 1 176 | 0 | 0 | 676 838 | 0 | 258 623 |
| `membench-code-lists` | 135 | 0 | 0 | 0 | 0 | 0 | 925 617 | 0 | 263 705 |
| `membench-code-alloc` | 144 | 0 | 0 | 0 | 0 | 0 | 607 881 | 0 | 223 731 |
| `membench-code-packets` | 363 | 0 | 0 | 1 632 | 0 | 0 | 782 188 | 0 | 268 057 |
| `membench-code-calls` | 172 | 0 | 0 | 0 | 0 | 0 | 1 299 961 | 0 | 548 911 |
| `membench-code-copies` | 78 | 0 | 0 | 0 | 0 | 0 | 789 922 | 0 | 309 918 |
| `membench-code-interpreter` | 201 | 0 | 0 | 0 | 0 | 0 | 530 361 | 0 | 111 521 |
| `membench-code` | 1312 | 0 | 0 | 1 776 | 0 | 0 | 3 129 581 | 0 | 1 179 461 |
| `membench-registers-poll-short` | 23 | 0 | 0 | 0 | 0 | 39 100 | 39 101 | 982 600 | 0 |
| `membench-registers-timebase` | 44 | 0 | 0 | 0 | 0 | 150 000 | 543 001 | 987 000 | 0 |
| `membench-registers-status` | 58 | 0 | 0 | 0 | 0 | 268 000 | 772 001 | 960 000 | 0 |
| `membench-registers-items` | 48 | 0 | 0 | 0 | 0 | 524 000 | 4 160 001 | 1 026 000 | 0 |
| `membench-registers-writes` | 14 | 0 | 0 | 0 | 0 | 13 000 | 356 201 | 1 001 000 | 0 |
| `membench-registers-config` | 30 | 0 | 0 | 0 | 0 | 1 014 600 | 940 501 | 1 048 800 | 0 |
| `membench-registers-poll-long` | 23 | 0 | 0 | 0 | 0 | 667 | 668 | 1 008 794 | 0 |
| `membench-registers` | 211 | 0 | 0 | 0 | 0 | 127 144 | 362 184 | 999 968 | 0 |

- **No refused access** in any window, and unaligned ones only in `membench-system-stream` and `-packets` (and their
  `membench-code` twins), `membench-arrays-dot`, `-cipher`, `-hash`, and the mixes: 2 or 3 pieces each.
- **Flash** is 0 to 62 % of the accesses (`embench-crc32` 60 %, `embench-nettle-aes` 62 %); `membench-code` reads no flash in its
  window, since its constants are in RAM with its code.

### Per target and register
The bench window's accesses per register (reads R, writes W), with each register's class for register descriptions
(`sites.py`, `REGISTERS`, from [bench-board.md](bench-board.md) section 2 and "The behavior the models share"): a read
is storage when it returns the stored value, or a constant, with no effect; a write is storage when it only stores,
"ignored" when it has no effect; every other is an effect (a side effect, or a value of time).

| Register | Read | Write | `poll-short` | `timebase` | `status` | `items` | `writes` | `config` | `poll-long` | the mix |
|---|---|---|---|---|---|---|---|---|---|---|
| `BenchFlag.START` | storage | effect | 27 200 W | | 34 000 W | | | | 464 W | 24 923 W |
| `BenchFlag.DELAY` | storage | storage | 1 700 W | | 2 000 W | | | | 29 W | 1 538 W |
| `BenchFlag.STATUS` | effect | effect | 870 400 R | | 800 000 R, 124 000 W | | | | 1 006 880 R | 752 176 R, 19 530 W |
| `BenchFlag.DATA` | storage | storage | 54 400 W | | | | | | 928 W | 39 136 W |
| `BenchCounter.RELOAD` | storage | effect | | 3 000 W | | | | | | 168 W |
| `BenchCounter.VALUE` | effect | ignored | | 102 000 R | | | | | | 5 712 R |
| `BenchCounter.STATUS` | effect | ignored | | 51 000 R | | | | | | 2 856 R |
| `BenchCounter.UP` | effect | ignored | | 831 000 R | | | | | | 46 536 R |
| `BenchFifo.CTRL` | storage | effect | 1 700 W | | | 2 000 W | | | 29 W | 1 294 W |
| `BenchFifo.RX` | effect | ignored | | | | 256 000 R | | | | 9 088 R |
| `BenchFifo.STATUS` | storage | ignored | 27 200 R | | | 512 000 R | | | 464 R | 37 744 R |
| `BenchFifo.TX` | storage | ignored | | | | 256 000 W | | | | 9 088 W |
| `BenchPort.OUT` | storage | effect | | | | | 2 600 R | | | 51 R |
| `BenchPort.SETCLR` | storage | effect | | | | | 998 400 W | | | 19 584 W |
| `BenchPort.CFG0` to `CFG5` | storage | storage | | | | | | 159 600 R, 296 400 W | | 4 648 R, 8 632 W |
| `BenchPort2.CFG0` to `CFG5` | storage | storage | | | | | | 228 000 R, 364 800 W | | 6 640 R, 10 624 W |

- `BenchFifo.STATUS` reads as storage: it changes only at a `CTRL` write, the model's own call. `BenchPort.OUT`'s
  write is an effect, since the pins are the model's outputs. Both are choices for the estimate, not settled
  questions ([The ideas](#the-ideas)).
- RAM and flash have no register counts: their accesses are in the table above, per target.

### Writes into translated code
No benchmark writes into translated code in its window: no write reaches a halfword with a mark, and none a page of
1 KB or 4 KB that holds one. Only `membench-code` and its kernels write to a target with code (RAM, its code flag
set): 1 179 461 writes in the mix, every write of it, each of which a per-site grant sends to the path; their data
lies a page boundary above their code (5a's [layout](code-in-ram-firmware-report.md#the-layout)). 5a's
`code-self-modifying`, counted with the runner's flush check reduced to a warning
(its `counts.tsv`, not kept): 329 accesses at 130 sites, 159 writes to RAM, 147 of
them with the code flag set, 82 over a mark, 76 that changed code (its 76 flushes), and 133 to a page of 1 KB or 4 KB
that holds a mark.

## Today's translator and the bound
Per benchmark, its baseline's window and estimate, the tip's window, and the cost outside the accesses (the window
less the access cost, and its generated part), with the bound's rise over the baseline: the window and the estimate
if every access were free. The tip's forwardings are 0 on every benchmark, as are the baselines'.

| Benchmark | Baseline | Its window | Its estimate | Tip's window | Outside the accesses | Its generated | Bound, window | Bound, estimate |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 865aa8648 | 17 676 375 | 3 806 130 | 239 318 415 | 12 696 512 | 9 873 259 | -28.2 % | -32.8 % |
| `embench-aha-mont64` | 865aa8648 | 13 649 935 | 3 523 269 | 39 055 802 | 12 973 122 | 12 928 795 | -5.0 % | -5.0 % |
| `embench-crc32` | 865aa8648 | 17 266 252 | 4 466 021 | 251 502 899 | 10 474 749 | 10 451 360 | -39.3 % | -39.4 % |
| `embench-cubic` | 865aa8648 | 18 396 506 | 4 754 983 | 135 776 890 | 14 307 008 | 14 270 960 | -22.2 % | -22.3 % |
| `embench-edn` | 865aa8648 | 18 221 910 | 4 709 394 | 329 161 671 | 12 076 622 | 12 039 717 | -33.7 % | -33.8 % |
| `embench-huffbench` | 865aa8648 | 12 590 715 | 3 251 100 | 199 542 910 | 8 762 511 | 8 726 619 | -30.4 % | -30.5 % |
| `embench-matmult-int` | 865aa8648 | 19 541 791 | 5 050 953 | 413 081 636 | 11 872 876 | 11 835 036 | -39.2 % | -39.3 % |
| `embench-minver` | 865aa8648 | 16 311 587 | 4 214 122 | 149 628 467 | 12 994 147 | 12 956 609 | -20.3 % | -20.4 % |
| `embench-nbody` | 865aa8648 | 11 687 930 | 3 022 353 | 75 801 402 | 9 463 193 | 9 444 288 | -19.0 % | -19.1 % |
| `embench-nettle-aes` | 865aa8648 | 15 802 427 | 4 081 299 | 267 993 981 | 8 468 592 | 8 426 946 | -46.4 % | -46.5 % |
| `embench-nettle-sha256` | 865aa8648 | 11 486 338 | 2 964 846 | 196 161 849 | 7 247 169 | 7 210 619 | -36.9 % | -37.0 % |
| `embench-nsichneu` | 865aa8648 | 16 039 102 | 4 142 298 | 343 271 121 | 9 881 898 | 9 838 270 | -38.4 % | -38.5 % |
| `embench-picojpeg` | 865aa8648 | 16 980 393 | 4 386 607 | 307 396 560 | 10 248 552 | 10 207 797 | -39.6 % | -39.7 % |
| `embench-qrduino` | 865aa8648 | 13 870 797 | 3 581 602 | 202 155 284 | 9 944 845 | 9 905 277 | -28.3 % | -28.4 % |
| `embench-sglib-combined` | 865aa8648 | 14 617 587 | 3 778 683 | 272 266 649 | 8 496 780 | 8 469 663 | -41.9 % | -41.9 % |
| `embench-slre` | 865aa8648 | 14 401 319 | 3 723 573 | 217 607 370 | 8 574 104 | 8 549 863 | -40.5 % | -40.5 % |
| `embench-st` | 865aa8648 | 15 494 368 | 3 998 873 | 86 390 060 | 13 042 402 | 12 989 605 | -15.8 % | -15.9 % |
| `embench-statemate` | 865aa8648 | 9 925 149 | 2 560 225 | 282 792 709 | 4 164 125 | 4 126 472 | -58.0 % | -58.3 % |
| `embench-ud` | 865aa8648 | 15 349 643 | 3 966 678 | 227 185 861 | 10 544 077 | 10 510 176 | -31.3 % | -31.4 % |
| `embench-wikisort` | 865aa8648 | 10 928 750 | 2 822 473 | 147 453 112 | 6 748 637 | 6 719 285 | -38.2 % | -38.3 % |
| `membench-system-queue` | 865aa8648 | 14 337 590 | 3 543 059 | 230 869 532 | 9 703 292 | 9 086 759 | -32.3 % | -33.6 % |
| `membench-system-stream` | 865aa8648 | 15 204 541 | 3 541 313 | 203 345 354 | 10 624 271 | 9 186 285 | -30.1 % | -32.8 % |
| `membench-system-lists` | 865aa8648 | 16 288 493 | 3 937 591 | 269 998 365 | 9 397 649 | 8 398 357 | -42.3 % | -44.8 % |
| `membench-system-alloc` | 865aa8648 | 15 871 723 | 3 786 271 | 185 117 277 | 11 931 813 | 10 750 132 | -24.8 % | -26.5 % |
| `membench-system-packets` | 865aa8648 | 17 138 412 | 3 653 104 | 234 125 242 | 11 997 594 | 9 155 399 | -30.0 % | -35.1 % |
| `membench-system-calls` | 865aa8648 | 20 005 047 | 4 876 240 | 379 091 323 | 9 121 630 | 8 049 674 | -54.4 % | -57.2 % |
| `membench-system-copies` | 865aa8648 | 14 230 632 | 3 467 501 | 232 978 352 | 8 874 564 | 8 089 737 | -37.6 % | -39.6 % |
| `membench-system-interpreter` | 865aa8648 | 17 348 860 | 4 024 015 | 160 675 063 | 13 251 995 | 11 523 531 | -23.6 % | -25.8 % |
| `membench-arrays-dot` | 865aa8648 | 17 735 850 | 4 187 362 | 84 400 265 | 16 149 906 | 14 688 527 | -8.9 % | -9.1 % |
| `membench-arrays-biquad` | 865aa8648 | 14 019 391 | 3 467 771 | 32 456 068 | 13 572 031 | 13 010 501 | -3.2 % | -2.8 % |
| `membench-arrays-fft` | 865aa8648 | 18 483 373 | 4 537 282 | 296 922 051 | 11 958 405 | 11 051 171 | -35.3 % | -36.9 % |
| `membench-arrays-strided` | 865aa8648 | 14 874 608 | 3 619 407 | 64 781 320 | 13 842 709 | 12 984 714 | -6.9 % | -7.1 % |
| `membench-arrays-cipher` | 865aa8648 | 18 450 166 | 4 002 244 | 261 948 194 | 12 235 966 | 9 462 289 | -33.7 % | -38.8 % |
| `membench-arrays-hash` | 865aa8648 | 12 130 916 | 2 909 752 | 176 009 244 | 8 168 258 | 7 356 981 | -32.7 % | -34.5 % |
| `membench-arrays-bignum` | 865aa8648 | 17 268 808 | 4 345 722 | 266 847 598 | 12 090 469 | 11 645 744 | -30.0 % | -30.6 % |
| `membench-arrays-pixels` | 865aa8648 | 14 169 045 | 3 419 445 | 149 295 965 | 10 984 395 | 10 076 282 | -22.5 % | -23.7 % |
| `membench-system` | 865aa8648 | 66 317 150 | 14 312 950 | 931 459 511 | 43 143 792 | 32 811 122 | -34.9 % | -40.6 % |
| `membench-arrays` | 865aa8648 | 270 649 436 | 67 757 528 | 1 724 075 646 | 237 866 472 | 229 510 221 | -12.1 % | -12.3 % |
| `membench-code-queue` | 741e5e2e3 | 237 086 478 | 6 550 784 | 237 086 094 | 9 703 713 | 9 086 759 | -95.9 % | -64.1 % |
| `membench-code-stream` | 741e5e2e3 | 208 856 175 | 6 036 292 | 208 855 499 | 10 625 276 | 9 186 285 | -94.9 % | -60.6 % |
| `membench-code-lists` | 741e5e2e3 | 275 596 609 | 7 187 925 | 275 596 077 | 9 398 330 | 8 398 357 | -96.6 % | -69.7 % |
| `membench-code-alloc` | 741e5e2e3 | 189 852 717 | 6 042 401 | 189 852 169 | 11 932 669 | 10 750 132 | -93.7 % | -53.9 % |
| `membench-code-packets` | 741e5e2e3 | 239 815 919 | 6 560 475 | 239 814 767 | 11 999 520 | 9 155 399 | -95.0 % | -63.9 % |
| `membench-code-calls` | 741e5e2e3 | 390 772 603 | 9 257 801 | 390 772 039 | 9 122 303 | 8 049 674 | -97.7 % | -77.5 % |
| `membench-code-copies` | 741e5e2e3 | 239 507 173 | 6 360 548 | 239 506 669 | 8 875 088 | 8 089 737 | -96.3 % | -67.1 % |
| `membench-code-interpreter` | 741e5e2e3 | 163 223 803 | 5 772 912 | 163 223 043 | 13 253 234 | 11 523 531 | -91.9 % | -48.3 % |
| `membench-code` | 741e5e2e3 | 956 533 386 | 25 476 222 | 956 529 706 | 43 150 874 | 32 811 122 | -95.5 % | -66.6 % |
| `membench-registers-poll-short` | 3ac6d5b3b | 302 564 431 | 10 041 071 | 302 564 431 | 18 320 713 | 18 159 490 | -93.9 % | -53.2 % |
| `membench-registers-timebase` | 3ac6d5b3b | 494 570 395 | 18 108 809 | 494 570 395 | 36 827 086 | 36 552 159 | -92.6 % | -47.7 % |
| `membench-registers-status` | 3ac6d5b3b | 594 979 190 | 18 965 107 | 594 979 190 | 32 884 875 | 32 442 330 | -94.5 % | -55.7 % |
| `membench-registers-items` | 3ac6d5b3b | 1 689 789 687 | 44 260 553 | 1 689 789 687 | 56 071 374 | 55 794 144 | -96.7 % | -67.4 % |
| `membench-registers-writes` | 3ac6d5b3b | 405 893 987 | 10 511 794 | 405 893 987 | 10 589 672 | 10 485 854 | -97.4 % | -74.2 % |
| `membench-registers-config` | 3ac6d5b3b | 881 553 503 | 23 735 989 | 881 553 503 | 29 745 185 | 29 372 223 | -96.6 % | -67.9 % |
| `membench-registers-poll-long` | 3ac6d5b3b | 286 065 527 | 9 934 897 | 286 065 527 | 19 319 890 | 19 158 478 | -93.2 % | -50.1 % |
| `membench-registers` | 3ac6d5b3b | 434 055 652 | 13 694 278 | 434 055 652 | 24 846 118 | 23 265 684 | -94.3 % | -56.0 % |

- **Today's translator** ran the 38 in 9.9 M to 270.6 M instructions; the tip runs them 2.3 (`membench-arrays-biquad`) to 28.5 (`embench-statemate`) times longer
  (CoreMark 13.5 times). Outside the accesses the tip is close to today: CoreMark's generated code outside the
  accesses is 9.9 M against 10.2 M at 865aa8648 (its 14.7 M less 5.62 per access), and its Rust outside the helper
  2.8 M against 3.0 M.
- **The bound** is below every baseline. Its smallest margins are `membench-arrays-biquad` (2.8 %),
  `embench-aha-mont64` (5.0 %), and `membench-arrays-strided` (6.9 %): benchmarks with few accesses per instruction, where
  a fast path has the least room per access. `membench-code` and `membench-registers` are far below their
  baselines, which are slow-path implementations.

## The ideas
Each idea's window is the tip's, less each served access's path at its measured cost, plus the served accesses at the
idea's cost per access (`rank.py`). An access's path is its generated call site (19.0 to 20.4 instructions), the
common Rust parts of its benchmark, and its target's function per piece of its target and direction; so every access
an idea leaves on the path keeps its measured cost. The generated code test and the stage stay in every idea.

| Idea | Serves | Cost per served access | Source of the cost |
|---|---|---|---|
| bound | every access, free | 0 | the split |
| grants per site | an aligned access to RAM or flash at a site whose last target it hits, unless a write to a target with code | today's inline path + 1 (the slot's load) | 865aa8648's block maps (`split.py --today`), the load an estimate |
| a page table, 4 KB or 1 KB | every aligned access to RAM or flash, unless a write to a page that holds a mark | the grant's + 2 (the entry's load and test) | an estimate; a spike of the page table's feature measures it |
| register descriptions | the page table's, and the bench registers' storage reads and storage or ignored writes | the page table's | an estimate |
| an event per access | the page table's, and every bench register write, its effect deferred as an event | the page table's, + 4 per event (its record) | an estimate |

Today's inline path costs 5.0 (`embench-nsichneu`) to 7.4 (`embench-st`) instructions per access: the flag stores, a store's operand
moves, the alignment test where the instruction asks for one, `lea`, `cmp`, `ja`, the region's base load, and the
access (translate/memory.rs:95-200 at 865aa8648). A benchmark today's translator didn't run takes its twin's
(`membench-code-X` that of `membench-system-X`), or the mean over the 38, 5.78 (`membench-registers`).

### Per benchmark
The rise over the baseline, in %, the larger of the estimate's and the window's ([Decisions](measurement.md#decisions),
6), as `rank.py` prints it, rounded to two decimals. A benchmark is inside the target when its unrounded rise is 2 %
or less: `embench-st`'s grant, +2.0002 %, shows +2.00 and is outside.

| Benchmark | Today, per access | Grants | Pages, 4 KB | Pages, 1 KB | Register descriptions | Events | Bound |
|---|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 5.62 | +6.96 | +17.93 | +17.93 | +17.93 | +17.93 | -28.17 |
| `embench-aha-mont64` | 6.50 | +1.24 | +2.48 | +2.48 | +2.48 | +2.48 | -4.96 |
| `embench-crc32` | 5.40 | -5.02 | +5.05 | +5.05 | +5.05 | +5.05 | -39.33 |
| `embench-cubic` | 7.35 | +2.49 | +6.53 | +6.53 | +6.53 | +6.53 | -22.23 |
| `embench-edn` | 5.19 | +6.61 | +18.81 | +18.81 | +18.81 | +18.81 | -33.72 |
| `embench-huffbench` | 5.61 | +9.41 | +19.92 | +19.92 | +19.92 | +19.92 | -30.40 |
| `embench-matmult-int` | 5.40 | +12.74 | +27.28 | +27.28 | +27.28 | +27.28 | -39.24 |
| `embench-minver` | 6.17 | +4.40 | +10.11 | +10.11 | +10.11 | +10.11 | -20.34 |
| `embench-nbody` | 7.28 | +2.16 | +5.94 | +5.94 | +5.94 | +5.94 | -19.03 |
| `embench-nettle-aes` | 5.17 | -7.57 | +4.12 | +4.12 | +4.12 | +4.12 | -46.41 |
| `embench-nettle-sha256` | 5.62 | +9.11 | +18.01 | +18.01 | +18.01 | +18.01 | -36.91 |
| `embench-nsichneu` | 5.01 | +9.36 | +23.11 | +23.11 | +23.11 | +23.11 | -38.39 |
| `embench-picojpeg` | 5.88 | +8.94 | +20.54 | +20.54 | +20.54 | +20.54 | -39.64 |
| `embench-qrduino` | 5.22 | +5.91 | +14.57 | +14.57 | +14.57 | +14.57 | -28.30 |
| `embench-sglib-combined` | 5.80 | +8.48 | +20.89 | +20.89 | +20.89 | +20.89 | -41.87 |
| `embench-slre` | 6.42 | +4.48 | +14.09 | +14.09 | +14.09 | +14.09 | -40.46 |
| `embench-st` | 7.43 | +2.00 | +5.18 | +5.18 | +5.18 | +5.18 | -15.82 |
| `embench-statemate` | 5.89 | +21.63 | +40.37 | +40.37 | +40.37 | +40.37 | -58.04 |
| `embench-ud` | 5.85 | +7.47 | +17.39 | +17.39 | +17.39 | +17.39 | -31.31 |
| `embench-wikisort` | 6.99 | +7.54 | +16.01 | +16.01 | +16.01 | +16.01 | -38.25 |
| `membench-system-queue` | 5.66 | +9.75 | +21.16 | +21.16 | +21.16 | +21.16 | -32.32 |
| `membench-system-stream` | 5.75 | +7.99 | +16.56 | +16.56 | +16.56 | +16.56 | -30.12 |
| `membench-system-lists` | 6.16 | +6.60 | +18.77 | +18.77 | +18.77 | +18.77 | -42.30 |
| `membench-system-alloc` | 5.81 | +5.66 | +13.96 | +13.96 | +13.96 | +13.96 | -24.82 |
| `membench-system-packets` | 5.70 | +8.61 | +18.47 | +18.47 | +18.47 | +18.47 | -30.00 |
| `membench-system-calls` | 6.76 | +6.09 | +19.89 | +19.89 | +19.89 | +19.89 | -54.40 |
| `membench-system-copies` | 6.13 | +9.01 | +20.36 | +20.36 | +20.36 | +20.36 | -37.64 |
| `membench-system-interpreter` | 5.69 | -0.65 | +6.16 | +6.16 | +6.16 | +6.16 | -23.61 |
| `membench-arrays-dot` | 5.23 | +70.59 | +72.50 | +72.50 | +72.50 | +72.50 | -8.94 |
| `membench-arrays-biquad` | 5.41 | +0.71 | +1.71 | +1.71 | +1.71 | +1.71 | -2.83 |
| `membench-arrays-fft` | 5.54 | +5.79 | +17.36 | +17.36 | +17.36 | +17.36 | -35.30 |
| `membench-arrays-strided` | 5.51 | +2.38 | +4.93 | +4.93 | +4.93 | +4.93 | -6.94 |
| `membench-arrays-cipher` | 5.60 | +9.97 | +19.06 | +19.06 | +19.06 | +19.06 | -33.68 |
| `membench-arrays-hash` | 5.63 | +25.57 | +34.67 | +34.67 | +34.67 | +34.67 | -32.67 |
| `membench-arrays-bignum` | 5.53 | +8.74 | +19.51 | +19.51 | +19.51 | +19.51 | -29.99 |
| `membench-arrays-pixels` | 5.95 | +4.79 | +12.02 | +12.02 | +12.02 | +12.02 | -22.48 |
| `membench-system` | 6.16 | +6.46 | +17.74 | +17.74 | +17.74 | +17.74 | -34.94 |
| `membench-arrays` | 5.54 | +21.20 | +24.85 | +24.85 | +24.85 | +24.85 | -12.11 |
| `membench-code-queue` | 5.66 | -25.26 | -34.47 | -34.47 | -34.47 | -34.47 | -64.07 |
| `membench-code-stream` | 5.75 | -23.38 | -31.94 | -31.94 | -31.94 | -31.94 | -60.58 |
| `membench-code-lists` | 6.16 | -29.75 | -34.94 | -34.94 | -34.94 | -34.94 | -69.74 |
| `membench-code-alloc` | 5.81 | -21.36 | -28.59 | -28.59 | -28.59 | -28.59 | -53.92 |
| `membench-code-packets` | 5.70 | -26.49 | -34.03 | -34.03 | -34.03 | -34.03 | -63.86 |
| `membench-code-calls` | 6.76 | -25.49 | -36.85 | -36.85 | -36.85 | -36.85 | -77.48 |
| `membench-code-copies` | 6.13 | -24.80 | -34.39 | -34.39 | -34.39 | -34.39 | -67.06 |
| `membench-code-interpreter` | 5.69 | -24.28 | -26.00 | -26.00 | -26.00 | -26.00 | -48.30 |
| `membench-code` | 6.16 | -25.07 | -33.85 | -33.85 | -33.85 | -33.85 | -66.64 |
| `membench-registers-poll-short` | 5.78 | -2.51 | -2.10 | -2.10 | -4.34 | -3.51 | -53.16 |
| `membench-registers-timebase` | 5.78 | -12.47 | -10.49 | -10.49 | -10.49 | -10.52 | -47.72 |
| `membench-registers-status` | 5.78 | -18.23 | -15.39 | -15.39 | -15.42 | -16.88 | -55.69 |
| `membench-registers-items` | 5.78 | -35.14 | -29.65 | -29.65 | -34.52 | -30.68 | -67.35 |
| `membench-registers-writes` | 5.78 | -12.46 | -10.64 | -10.64 | -10.71 | -29.57 | -74.16 |
| `membench-registers-config` | 5.78 | -27.72 | -23.45 | -23.45 | -36.03 | -28.50 | -67.95 |
| `membench-registers-poll-long` | 5.78 | -0.04 | -0.04 | -0.04 | -0.07 | -0.06 | -50.05 |
| `membench-registers` | 5.78 | -11.69 | -9.84 | -9.84 | -12.22 | -11.53 | -56.00 |

### The ranking
By the windows' sum over all 55 benchmarks against the baselines' (8 885 480 150 instructions; estimate 448 691 897),
with the same sums over the 38 that today's translator ran (894 762 915; estimate 220 194 039), and the benchmarks
inside 2 %, as `rank.py` prints them. "At today's cost" is `rank.py --today-cost`: the grant's slot and the page
table's entry set to 0, so that a served access costs today's inline path and the column shows what those two
estimates decide; an event's record keeps its 4 instructions (the queue pointer's load, the stores of the offset and
the value, the bump), since today's translator has no events.

| Rank | Idea | Window, all 55 | Estimate, all 55 | Inside 2 %, of 55 | Window, the 38 | Estimate, the 38 | Inside 2 %, of 38 | At today's cost: the 38's window, estimate, inside |
|---:|---|---:|---:|---:|---:|---:|---:|---|
| | bound | -88.5 % | -44.7 % | 55 | -25.4 % | -26.3 % | 38 | |
| 1 | an event per access | -64.3 % | -6.6 % | 18 | +19.1 % | +12.4 % | 1 | +7.8 %, +0.6 %, 23 |
| 2 | register descriptions | -63.5 % | -6.9 % | 18 | +19.1 % | +12.4 % | 1 | +7.8 %, +0.6 %, 23 |
| 3 | a page table, 1 KB or 4 KB | -57.6 % | -5.6 % | 18 | +19.1 % | +12.4 % | 1 | +7.8 %, +0.6 %, 23 |
| 4 | grants per site | -47.7 % | -9.1 % | 22 | +11.9 % | +4.5 % | 5 | +8.2 %, +0.6 %, 21 |

- **The order over all 55** follows the accesses each idea serves on `membench-registers` and `membench-code`, whose
  baselines are slow paths: register descriptions and events serve the bench registers, the page table serves
  `membench-code`'s writes, which a per-site grant sends to the path (RAM holds code). On the 38 the order follows
  the cost per served access, since every idea serves nearly every access there.
- **The worst benchmark** of every idea is `membench-arrays-dot` (+70.6 % to +72.5 %), its unaligned accesses on the
  path; then `membench-arrays-hash` (+25.6 % to +34.7 %) and `embench-statemate` (+21.6 % to +40.4 %, 9.6 accesses
  per 100 generated instructions at 865aa8648).
- **Inside 2 % with the estimates**, grants: `embench-aha-mont64`, `embench-crc32`, `embench-nettle-aes`,
  `membench-system-interpreter`, and `membench-arrays-biquad`; the others: `membench-arrays-biquad`. Every
  `membench-code` and `membench-registers` benchmark is inside under every idea.
- **The page sizes** serve the same accesses: no benchmark writes to a page that holds a mark, at 1 KB or 4 KB.

### What each idea serves, and what stays open
| Benchmark | Grants | Page table | Register descriptions | Events |
|---|---:|---:|---:|---:|
| `coremark` | 807 270 | 807 554 | 807 554 | 807 554 |
| `membench-code` | 1 949 897 | 3 127 805 | 3 127 805 | 3 127 805 |
| `membench-registers-poll-short` | 78 185 | 78 201 | 161 501 | 163 201 |
| `membench-registers-timebase` | 692 965 | 693 001 | 693 001 | 696 001 |
| `membench-registers-status` | 1 039 952 | 1 040 001 | 1 042 001 | 1 200 001 |
| `membench-registers-items` | 4 683 958 | 4 684 001 | 5 452 001 | 4 942 001 |
| `membench-registers-writes` | 369 191 | 369 201 | 371 801 | 1 367 601 |
| `membench-registers-config` | 1 955 080 | 1 955 101 | 3 003 901 | 2 616 301 |
| `membench-registers-poll-long` | 1 319 | 1 335 | 2 756 | 2 785 |
| `membench-registers` | 489 159 | 489 328 | 607 429 | 623 845 |

The full list per benchmark is `sites.json`'s `served`.
- **Grants checked per site:** a site's first access and its switches take the path, so a grant serves all but 284
  of CoreMark's 807 554. Open (concept): how long a grant holds (flash until it is programmed, a status flag until
  its next change), and where its range lives at run time, a slot or patched code.
- **A page table:** serves every aligned access to RAM and flash, so it gains over grants only where sites switch or
  a target holds code (`membench-code`: 3 127 805 against 1 949 897). Open: the entry's cost, its granule where
  several peripherals share a page, and whether it serves unaligned accesses inside a page, which today's translator
  did inline: that alone moves `membench-arrays-dot` from +72.5 % toward its other kernels.
- **Register descriptions:** serve the storage registers on top of the page table: `config`'s every access, `items`'
  `STATUS` reads and `TX` writes. The polled registers stay on the path: `BenchFlag.STATUS` (870 400 reads in
  `poll-short`, 1 006 880 in `poll-long`), `BenchCounter.UP`, `VALUE`, and `STATUS`, `BenchFifo.RX`. Open (concept):
  what "storage" promises, words that mix storage and effect fields, and the granule of shared pages.
- **An event per access:** serves the writes with an effect (`BenchPort.SETCLR`'s 998 400, `BenchFlag.START`) as
  deferred events, but no read: a read needs its value at once, so it serves fewer than register descriptions on
  `items` and `config`, more on `writes` and `status`. Open: when a deferred event must be delivered (at the next read
  of the peripheral's state, or at its time), and its record's cost.
- **SAFIREFUZZ** (`usenix-sec23-seidel-safirefuzz`, sources/manifest.toml:659) runs the firmware natively on an
  AArch32 host and mirrors the device's memory layout in the process, so a load or store is the host's own, with no
  check, lookup, or page table (§4.1, pp. 2905-2906); only PC-relative loads and branches are rewritten (§4.3,
  p. 2906; §5.1, p. 2908). Peripherals exist only through hooks of HAL functions, HALucinator's high-level emulation
  (§4.4, pp. 2906-2907); the paper says nothing of firmware that touches a register outside a hooked function, of
  code written into RAM, or of unaligned accesses. Interrupts are a tick counter, with no time model (§4.5, p. 2907).
  It reports up to 690 times HALucinator's throughput (abstract, p. 2903). As an idea: an access with no check at all
  needs the guest's addresses mapped in the host process, which an x86-64 host running several machines can't do
  for all of them; its parts that fit are the page table's (memory mapped, peripherals elsewhere) without the check,
  and it keeps no exact instant of an access.

## Probes
None ran. The note's two conditions: no benchmark's unattributed share exceeds 5 % (the largest is 2.67 %), and the
costs per access differ by over 20 % only between benchmarks of unlike mixes (`membench-arrays-dot`'s unaligned
accesses, 317 against 264 to 294 for the rest).

## Wall time
From `./x bench-reference --all` on a quiet machine, every simulator and benchmark, with the bounds of
[Decisions](measurement.md#decisions), 1: the other CPUs at most 25 % of the whole machine busy (400 % of one CPU on
this 16-thread machine) and the pinned cores' SMT siblings at most 10 % of one CPU, in the runs the ratios use. The
commands:

```sh
./x bench-reference --all                         # 990 runs; core.py's change in this feature makes every entry stale
./x bench-reference --all --benchmark B,...       # the benchmarks a pass left to run again
git show 865aa8648:bench/reference/reference.json > target/scratch/f7/reference-865.json
uv run --no-project python -I specs/planned/memory-access/measurement/quiet.py bench/reference/reference.json \
    --before target/scratch/f7/reference-865.json
./x bench-reference                               # prints "0 of 275 entries run"
```

**The verdict:** `quiet.py` passes all 55 benchmarks, none to run again. In the 275 runs the ratios use, as
`quiet.py` prints them, the other CPUs were 22.2 % of one CPU busy at the median, 40.5 % at the 90th percentile, and
89.4 % at most (QEMU's run 1 of `embench-minver`); the siblings 0.9 % at the median, 2.7 % at the 90th percentile,
and 7.6 % at most (Unicorn's run 1 of `embench-minver`). No benchmark has a "?": sim's two sets of runs are within
`AA_LIMIT` on each. `./x bench-reference` on the live machine afterwards runs no entry.

### The ratios, the real-time factor, and peak memory
A ratio is the competitor's best time over sim's best of the runs 1, 3, and 5, so below 1 the competitor is faster;
"before" gives 865aa8648's ratios, today's translator against the same competitors. "sim, s" is sim's best window,
"x real time" its guest cycles at 160 MHz (`reference.py`'s `CLOCK_HZ`) over that window, and "peak MB" sim's largest
VmHWM over its runs, read at the window's end ([Decisions](measurement.md#decisions), 2).

| Benchmark | sim, s | x real time | peak MB | qemu | qemu-icount | renode | unicorn | before: qemu, qemu-icount, renode, unicorn |
|---|---|---|---|---|---|---|---|---|
| `coremark` | 6.581 | 1.24 | 3.8 | 0.08 | 0.14 | 0.23 | 0.30 | 2.00, 3.64, 5.69, 7.17 |
| `embench-aha-mont64` | 1.984 | 7.48 | 3.3 | 0.24 | 0.53 | 1.30 | 0.59 | 0.88, 1.72, 4.39, 2.16 |
| `embench-crc32` | 15.196 | 1.16 | 3.4 | 0.11 | 0.16 | 0.31 | 0.35 | 3.22, 4.85, 9.16, 10.73 |
| `embench-cubic` | 7.644 | 2.35 | 4.1 | 0.27 | 0.35 | 0.59 | 0.67 | 2.50, 3.40, 5.65, 6.27 |
| `embench-edn` | 19.520 | 0.91 | 3.4 | 0.04 | 0.06 | 0.11 | 0.17 | 1.48, 2.13, 4.08, 5.99 |
| `embench-huffbench` | 10.881 | 1.47 | 3.4 | 0.13 | 0.22 | 0.24 | 0.42 | 2.96, 4.82, 5.68, 10.01 |
| `embench-matmult-int` | 23.013 | 0.94 | 3.3 | 0.03 | 0.06 | 0.12 | 0.38 | 1.31, 2.20, 4.36, 14.53 |
| `embench-minver` | 8.019 | 2.15 | 3.5 | 0.25 | 0.32 | 0.58 | 0.70 | 3.89, 4.56, 8.65, 11.02 |
| `embench-nbody` | 4.251 | 2.78 | 3.5 | 0.24 | 0.35 | 0.72 | 0.67 | 2.45, 3.45, 7.42, 6.84 |
| `embench-nettle-aes` | 15.919 | 0.95 | 3.4 | 0.07 | 0.08 | 0.16 | 0.19 | 2.62, 3.07, 5.29, 6.84 |
| `embench-nettle-sha256` | 10.958 | 1.26 | 3.6 | 0.06 | 0.08 | 0.16 | 0.41 | 1.50, 2.08, 4.13, 10.59 |
| `embench-nsichneu` | 20.447 | 0.85 | 4.0 | 0.19 | 0.22 | 0.55 | 0.15 | 4.10, 4.92, 11.97, 3.47 |
| `embench-picojpeg` | 17.187 | 1.05 | 3.7 | 0.07 | 0.08 | 0.18 | 0.53 | 2.19, 2.55, 5.71, 17.03 |
| `embench-qrduino` | 12.092 | 1.26 | 4.0 | 0.14 | 0.18 | 0.32 | 0.31 | 3.88, 5.21, 8.46, 8.07 |
| `embench-sglib-combined` | 15.853 | 0.94 | 3.6 | 0.09 | 0.14 | 0.20 | 0.39 | 2.63, 4.50, 6.02, 11.16 |
| `embench-slre` | 12.519 | 1.09 | 3.5 | 0.10 | 0.18 | 0.33 | 0.45 | 2.14, 3.98, 7.30, 9.79 |
| `embench-st` | 4.722 | 3.25 | 3.5 | 0.23 | 0.32 | 0.77 | 0.64 | 2.00, 2.75, 6.71, 5.22 |
| `embench-statemate` | 14.937 | 0.80 | 3.4 | 0.06 | 0.10 | 0.14 | 0.71 | 2.78, 4.61, 6.95, 33.88 |
| `embench-ud` | 13.289 | 1.29 | 3.4 | 0.08 | 0.13 | 0.22 | 0.40 | 1.93, 3.46, 6.01, 9.98 |
| `embench-wikisort` | 8.305 | 1.19 | 3.7 | 0.11 | 0.14 | 0.28 | 0.59 | 2.11, 3.02, 5.79, 11.69 |
| `membench-arrays` | 23.449 | 2.97 | 5.0 | 0.27 | 0.36 | 0.63 | 0.51 | 2.77, 3.61, 6.36, 5.10 |
| `membench-arrays-bignum` | 14.978 | 1.02 | 3.4 | 0.04 | 0.06 | 0.13 | 0.36 | 1.05, 1.53, 3.59, 9.67 |
| `membench-arrays-biquad` | 1.507 | 9.93 | 3.4 | 1.31 | 1.65 | 2.53 | 1.16 | 3.94, 4.94, 7.55, 3.48 |
| `membench-arrays-cipher` | 15.348 | 0.99 | 3.7 | 0.10 | 0.10 | 0.17 | 0.30 | 3.10, 3.34, 5.69, 9.66 |
| `membench-arrays-dot` | 4.557 | 3.50 | 3.7 | 0.58 | 0.68 | 1.01 | 0.60 | 4.79, 6.12, 8.51, 5.07 |
| `membench-arrays-fft` | 16.853 | 0.91 | 3.4 | 0.07 | 0.08 | 0.14 | 0.38 | 2.38, 2.60, 4.44, 12.72 |
| `membench-arrays-hash` | 10.215 | 1.45 | 3.5 | 0.05 | 0.07 | 0.15 | 0.37 | 1.43, 1.99, 4.68, 11.21 |
| `membench-arrays-pixels` | 7.985 | 1.81 | 3.5 | 0.06 | 0.12 | 0.24 | 0.52 | 1.23, 2.27, 4.28, 10.35 |
| `membench-arrays-strided` | 3.290 | 4.75 | 3.5 | 0.54 | 0.71 | 1.15 | 0.83 | 3.48, 4.57, 7.31, 5.28 |
| `membench-code` | 12.983 | 1.06 | 5.0 | 0.08 | 0.12 | 0.18 | 0.48 | -, -, -, - |
| `membench-code-alloc` | 10.086 | 1.50 | 3.5 | 0.08 | 0.12 | 0.23 | 0.48 | -, -, -, - |
| `membench-code-calls` | 21.238 | 0.71 | 3.4 | 0.08 | 0.09 | 0.13 | 0.55 | -, -, -, - |
| `membench-code-copies` | 13.376 | 1.12 | 3.4 | 0.04 | 0.08 | 0.14 | 0.44 | -, -, -, - |
| `membench-code-interpreter` | 9.060 | 1.67 | 3.5 | 0.15 | 0.23 | 0.33 | 0.39 | -, -, -, - |
| `membench-code-lists` | 15.357 | 0.98 | 3.4 | 0.06 | 0.12 | 0.18 | 0.37 | -, -, -, - |
| `membench-code-packets` | 12.840 | 1.16 | 3.8 | 0.07 | 0.13 | 0.21 | 0.44 | -, -, -, - |
| `membench-code-queue` | 12.817 | 1.16 | 3.4 | 0.05 | 0.11 | 0.18 | 0.46 | -, -, -, - |
| `membench-code-stream` | 11.125 | 1.34 | 3.4 | 0.08 | 0.14 | 0.21 | 0.47 | -, -, -, - |
| `membench-registers` | 0.387 | 1.63 | 3.7 | 3.07 | 3.10 | 9.21 | 0.81 | -, -, -, - |
| `membench-registers-config` | 0.872 | 0.94 | 3.3 | 1.67 | 1.68 | 4.37 | 0.49 | -, -, -, - |
| `membench-registers-items` | 1.576 | 1.05 | 3.3 | 0.79 | 0.80 | 2.45 | 0.53 | -, -, -, - |
| `membench-registers-poll-long` | 0.248 | 2.04 | 3.3 | 4.00 | 4.04 | 14.18 | 0.98 | -, -, -, - |
| `membench-registers-poll-short` | 0.266 | 1.85 | 3.3 | 3.79 | 3.80 | 13.21 | 0.95 | -, -, -, - |
| `membench-registers-status` | 0.536 | 1.50 | 3.3 | 2.34 | 2.35 | 6.78 | 0.85 | -, -, -, - |
| `membench-registers-timebase` | 0.443 | 2.36 | 3.3 | 2.44 | 2.47 | 8.28 | 0.79 | -, -, -, - |
| `membench-registers-writes` | 0.363 | 1.05 | 3.3 | 2.93 | 2.98 | 9.45 | 0.73 | -, -, -, - |
| `membench-system` | 13.129 | 1.05 | 4.9 | 0.07 | 0.11 | 0.18 | 0.43 | 2.14, 3.29, 5.28, 12.61 |
| `membench-system-alloc` | 10.207 | 1.48 | 3.4 | 0.08 | 0.12 | 0.23 | 0.43 | 1.55, 2.43, 4.83, 8.73 |
| `membench-system-calls` | 21.464 | 0.70 | 3.4 | 0.10 | 0.11 | 0.13 | 0.50 | 3.55, 4.10, 4.94, 19.11 |
| `membench-system-copies` | 13.524 | 1.10 | 3.5 | 0.04 | 0.08 | 0.14 | 0.40 | 1.28, 2.42, 4.62, 12.39 |
| `membench-system-interpreter` | 9.086 | 1.67 | 3.5 | 0.21 | 0.29 | 0.48 | 0.59 | 3.17, 4.42, 7.39, 8.96 |
| `membench-system-lists` | 15.735 | 0.95 | 3.4 | 0.06 | 0.11 | 0.18 | 0.34 | 2.16, 4.76, 6.05, 10.89 |
| `membench-system-packets` | 13.151 | 1.13 | 3.8 | 0.07 | 0.13 | 0.20 | 0.39 | 2.26, 3.54, 6.99, 11.38 |
| `membench-system-queue` | 13.003 | 1.15 | 3.4 | 0.06 | 0.11 | 0.17 | 0.40 | 1.60, 3.11, 4.95, 11.72 |
| `membench-system-stream` | 11.435 | 1.31 | 3.5 | 0.09 | 0.14 | 0.21 | 0.43 | 2.11, 3.42, 5.08, 10.45 |

- **Against today's translator,** QEMU's ratio falls by 3.0 (`membench-arrays-biquad`) to 46 times (`embench-statemate`) on
  the 38 benchmarks 865aa8648 ran (CoreMark: 2.00 then, 0.08 now), in the order of the 2.3 to 28.5 times the window
  instructions ([Today's translator and the bound](#todays-translator-and-the-bound)).
- **The real-time factor** is 0.70 (`membench-system-calls`) to 9.93 (`membench-arrays-biquad`); 13 benchmarks run
  slower than real time, CoreMark 1.24 times faster.
- **On the bench machine** (`membench-registers` and its kernels), sim beats Renode on every benchmark (2.45 to
  14.18) and QEMU on all but `items` (1.67 to 4.04; 0.79 on `items`); Unicorn stays ahead (0.49 to 0.98).
- **Peak memory** is 3.3 to 5.0 MB: 3.3 to 4.1 MB on one kernel or `membench-registers`, 4.9 to 5.0 MB on the mixes
  `membench-system`, `membench-arrays`, and `membench-code`.

### The passes
The file holds runs of four passes, all on mains power, with the same machine key, and nothing else of the
repository's running:
1. **Pass 1** (05:10 to 06:51), all 55 benchmarks, after the machine sat quiet for 30 minutes. It failed the draft's
   bound of 25 % of one CPU on the other CPUs, which sat below this machine's idle floor (71 % of one CPU on CPUs 0 to
   11 with nothing running). Its entries of `membench-code`, `embench-qrduino`, `embench-ud`, and `embench-wikisort` stay in the file.
2. **Pass 2** (08:34 to about 10:15), the other 51, failed the same bound. 47 of its benchmarks stay in the file.
3. **Pass 3** (10:22 to 11:45), the same 51, ended at one Renode run of `membench-code-calls` that never sent its
   final stop ("stops 12, not 120"), so `reference.py` wrote nothing (backlog `A-renode-lost-stop`). Its 729 logged
   runs, against pass 2's, measure the passes' reproducibility: over 40 benchmarks and 160 ratios, a ratio changed by
   1.7 % at the mean, 1.1 % at the median, 3.9 % at the 90th percentile, and 9.6 % at worst (`membench-arrays-fft` on
   Renode); all 11 changes over 5 % are Renode's. Sim's best times changed by 0.9 % at the mean, `embench-minver`'s by
   -8.5 %, whose pass-2 runs had 130 to 170 % of one CPU busy elsewhere.
4. **The reruns:** `embench-matmult-int`, `membench-code-calls`, `membench-system-stream`, and `embench-minver` with `--all
   --benchmark` (pass 4, ending 11:56), then `embench-matmult-int` and `embench-minver` once more (pass 5, ending 12:01). Their
   ratios across the passes stayed within 1.5 % (`embench-matmult-int`) and 3 % (`embench-minver`, from pass 3 on).

Under the human's bounds of 2026-12-03 every benchmark of the file passes. The passes' logs
(`reference-all.log` for pass 1, `reference-rerun.log` for pass 2, `reference-pass3.log` to `reference-pass5.log`) and
pass 2's file `reference-pass2.json` weren't kept; the final table is
[spikes/data/f7/quiet-final.txt](spikes/data/f7/quiet-final.txt). Only pass 1 started after the logged 30-minute
quiet wait (`quiet.log`); passes 2 to 5 started on the human's word that the machine was idle, and the human accepted
the file on that basis (2026-12-03), since every run the ratios use passes `quiet.py`'s bounds.

## Departures from the note
- **The site reaches the helper in `r8`**, a fifth argument, not through a context word: the call site sets
  `mov r8d, pc` after the saves (r8 is saved or a scratch the call clobbers), so neither the context nor `Layout`
  changed, nor the tests that build a `Layout`. The probe is in `sim::memory::probe`, a child of the memory module,
  so it reads `Pieces` and the marks without new accessors.
- **The flush check warns** on the study branch instead of being removed, so `code-self-modifying` runs to its end
  and every other benchmark shows it never flushes.
- **Today's inline path** counts a store's operand moves, which the note's list leaves out: the tip's split counts
  them in the call, so both sides hold them. A flash access is priced as if its first region check hit; at 865aa8648
  it ran the RAM check first, then the cold path's flash check.
- **`split.py --today`** reads 865aa8648's runs; the note gave today's inline path no script of its own.
- No test of another author was edited. One tool test was added (`test_wall_time.py`).

## Commits not kept
The commits this note names that neither main nor memory-access holds (865aa8648, 741e5e2e3, 3ac6d5b3b, 70fa52b63,
40bcc3f36, 71a1183e5 and 21a8d89a9) were prototypes, spikes, baselines, or states before a rebase; they weren't kept,
and the numbers here stand.
