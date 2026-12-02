# Milestone: our own ISA vectors and the translator's overhead

Status: done; features 1 to 6, 8, 9, and 11 to 17 done, feature 7 dropped, feature 10 ended after its spike; the
human decides what changes from feature 5's report; merged into `main` (2026-12-02). Builds on
[handler-tier](../handler-tier/README.md). The human decides each design note's public API and architecture choices;
there are no standing permissions.

## Goal
The rebuild generates its own ISA vectors, the legacy `l1` tool goes, and the hints get vectors. The translator's
overhead beyond the spike is profiled, and the human decides what changes. The test layers get names.

Done when:
- the test layers are named unit tests, ISA tests, model tests, firmware tests, and system tests in every live file
  (the testing guidelines, the process, the tests, the tools, the open plans); finished notes and decision logs keep
  the old layer names as history;
- `./x vectors` runs the rebuild's own generator, natively, with Unicorn and QEMU as its two oracles, and the legacy
  `l1` tool and its `./x tools` build from commit d646a121f are gone (AGENTS.md rule 11 loses its exception); its
  `it` class places every instruction class in every IT position;
- the integer vector files are generated anew by the new generator, which takes its cases from the translator's
  decode tables and compares the special registers and both stack pointers too, and pass on the translator; the FP,
  stack-limit, and NOCP files and the disagreement records stay;
- `./x bench` gives the same numbers under any machine load and shows a loss such as the flags' failed store
  forwardings, or the human decides from feature 15's spike that it can't;
- every instruction the translator describes has ISA vectors, the hints, barriers, memory hints, BKPT, and CPS
  included; `WITHOUT_VECTORS` keeps only an instruction whose effect neither oracle can observe, each with its reason,
  agreed by the human, and its unit tests;
- the translator's host instructions per guest cycle are profiled, split into process start and ELF load, compiles,
  flag stores, clobbering scopes, and register reloads; the profile, with each cause and its numbers, goes to the
  human, who decides what changes, each change a feature of its own;
- `Armv8mState`'s fields have the narrowest type that accepts every value the generated code writes, where `./x bench`'s
  cycles show it pays beyond the noise;
- `./x mutants` derives its job count from the machine;
- `./x gate` passes on the tip.

## Features
| # | Feature | Backlog item | Status |
|---|---|---|---|
| 1 | [The test layers' names](layer-names.md) | (the human, 2026-11-30) | done |
| 2 | [The mutation run's job count from the machine](mutants-jobs.md) | `A-mutants-jobs` | done |
| 3 | [The rebuild's vector generator](vector-generator.md), every class in every IT position | `A-vector-generator`, `A-vectors-it-positions` | done |
| 4 | [Vectors for every described instruction](last-vectors.md) | `A-vectors-hints` | done |
| 5 | [The translator's overhead, profiled](overhead-profile.md) (no change) | `A-translator-overhead` | done |
| 6 | [Spike: the flag words read as bytes](state-fields.md), measured in cycles (the packed flags dropped by their bound) | `A-state-field-types` | done (spike) |
| 7 | Dropped: flags stored once before a conditional branch saves no executed instruction (each run takes one path, which stores once today too) | (the human, 2026-11-30) | dropped |
| 8 | [Spike: the register options measured, in host instructions and cycles (`./x perf stat -e cycles:u`) on all 20 benchmarks, CoreMark and aha-mont64 in detail: today; R8 to R12 as memory operands in the emitters; one base pointer for state and context with `r15` mapping one more guest register](register-spike.md) | (the human, 2026-11-30) | done |
| 9 | [Early exits by patching](early-exits.md): an exit stub per instruction boundary, a fit check of the budget at block entry, and a run stopping exactly at the boundary where its deadline falls | `A-exact-event-stops` | done |
| 10 | [Spike: blocks across direct branches](longer-blocks.md) (B and BL inlined, the likely direction of a conditional branch with a side exit), measured in instructions and cycles; the loop rule its main question | (the human, 2026-11-30) | done (measured, not built) |
| 11 | [No dead `mov` before an access: the base register's copy that the address's `lea` overwrites (feature 5's report: 2.2 %, 7 % on nsichneu)](dead-mov.md) | (the human, 2026-11-30) | done |
| 12 | [Compiling with reused buffers: the assembler's and the block's buffers kept between blocks and sized up front (feature 5's report: 47 % of compiling and dispatch in CoreMark's window is allocation, copying, and growth)](compile-buffers.md) | (the human, 2026-11-30) | done |
| 13 | [The arena mapped twice, no `mprotect`](two-maps.md), before feature 9 | (the human, 2026-11-30) | done |
| 14 | [The flag words read and written as bytes](byte-flags.md), from feature 6's spike | `A-state-field-types` | done |
| 15 | [One deterministic `./x bench`](bench-tools.md), which the gate runs against its committed numbers, and `./x bench-reference`, wall time of us and the competitors on a quiet machine; no perf but in `./x perf`; a faster forwarding count first (spike) | (the human, 2026-12-01) | done |
| 16 | [An executed vector for every pair](pair-vectors.md): a pass in the generator, new vector files, `gen`'s classes in parallel | (the human, 2026-12-01) | done |
| 17 | [Systematic ISA vectors](systematic-vectors.md): no random sequence, every pair of registers, every combination of edge values, a dense text format | (the human, 2026-12-01) | done |

Features 1 and 2 are small and independent; 4 needs 3; 6 follows 5, whose profile shows whether field widths matter; the
human decides any change the profile suggests.

## Measured
Feature 1, from 2026-11-30 11:28 to 11:48 UTC (tools/session-timing.py; features 2 and 5 ran in the same window, so
the agents' time includes theirs): lead 0.3 h wall clock; one author and its design and diff reads. `./x gate` 55 s.
55 files, +183 / -171 lines, wording only: five test layers, the ISA test target `tests/isa/`.
Feature 2, in the same window and after it to 2026-11-30 12:10 UTC: one author and its two reads. `./x gate` 44 s. The
job count `max(1, min(cores / 2, (available memory - the host's share) / 3 GiB))`, each job's test threads capped,
a 150 s build timeout; the host's share in tools/gate/host.py.
Feature 5, beside features 1 and 2 to 2026-11-30 13:40 UTC: one author, its two reads, one fix round. `./x gate` 43 s,
the speed unchanged. The report is [overhead/README.md](overhead/README.md): 3.84 host instructions per guest cycle
in the bench window over all 20 benchmarks, 61 % of the generated code overhead (region checks 21.1 %, flag stores
13.5 %, budget checks 8.8 %), compiling 20.5 % of a whole run at about 20 000 host instructions a block.
Feature 11: `overhead.py collect` and `report` at its tip, against feature 5's results.txt (no code changed between),
in the bench window over all 20 benchmarks. The generated code is 298 604 786 host instructions, down from
311 243 428 (-12 638 642, -4.1 %). The access moves are 13 188 489, down from 18 798 445 (-5 609 956), and on
nsichneu 1 394 733, down from 2 459 549. The dead pattern goes from 6 952 728 to 0. A `mov eax, base` before an
access rises by 1 342 772, because an offset-0 access now copies its base and has no `lea` after it, and that `lea`
was guest work. Guest work drops by 7 028 686: those 1 342 772 `lea`s and 5 685 914 others. No other class
changes, so the 5 685 914 are the removed copies that the report's patterns counted as guest work: the
`mov ecx, base` before the writeback after a load, the copy of a mapped base with an index in R8 to R12, and STRD's
second address. That split is by elimination; no pattern counts the three separately. The dead share was 2.2 %, and
the whole drop is 4.1 %. The speed baseline's host instructions per benchmark, before and after:

| benchmark | before | after | change |
|---|---|---|---|
| coremark | 21 059 951 | 20 293 389 | -3.6 % |
| aha-mont64 | 13 663 249 | 13 606 653 | -0.4 % |
| crc32 | 18 319 943 | 17 797 266 | -2.9 % |
| cubic | 18 712 055 | 18 680 108 | -0.2 % |
| edn | 20 315 253 | 18 663 194 | -8.1 % |
| huffbench | 13 814 548 | 13 107 776 | -5.1 % |
| matmult-int | 21 665 846 | 20 083 084 | -7.3 % |
| minver | 17 074 094 | 16 686 639 | -2.3 % |
| nbody | 11 905 655 | 11 873 805 | -0.3 % |
| nettle-aes | 16 555 844 | 15 914 919 | -3.9 % |
| nettle-sha256 | 12 329 578 | 11 728 335 | -4.9 % |
| nsichneu | 17 611 466 | 16 382 213 | -7.0 % |
| picojpeg | 18 113 735 | 17 245 822 | -4.8 % |
| qrduino | 14 702 411 | 14 089 828 | -4.2 % |
| sglib-combined | 15 705 287 | 14 972 435 | -4.7 % |
| slre | 15 121 225 | 14 720 575 | -2.6 % |
| st | 15 672 075 | 15 662 266 | -0.1 % |
| statemate | 11 201 881 | 10 303 006 | -8.0 % |
| ud | 16 356 367 | 15 673 425 | -4.2 % |
| wikisort | 11 395 452 | 11 123 659 | -2.4 % |
| all 20 | 321 295 915 | 308 608 397 | -3.9 % |

Feature 3: one author, its design read, a diff read with eleven findings and one fix round. `./x gate` 170 s. The
generator replaces the legacy `l1` tool: 14 247 vectors, one file per instruction, every pair of field
classes, against 7 900 in 27; `./x vectors check` passes on both oracles. The translator fixes two cases DDI0553
names (CSDB, SSBB, and PSSBB in an IT block; STRD P=0 W=0 Rn=15). BKPT, WFI, and WFE have no vectors until feature 4.

Feature 12: one author, its design read, a diff read with nine findings and one fix round, and two human decisions
after phase 2 (the zeroed cache table, `arrayvec`). `./x gate` 114 s on its branch. Compiling allocates nothing once
the translator is warm, nor does the rest of a run; overhead.py under callgrind, all 20 benchmarks: compiling about
10 190 host instructions a block, down from 20 231 (an estimate: `translate` is now inlined into `Translator::block`,
so the profile counts compiling and dispatch together, 55.0 M, with dispatch taken as unchanged at 6.6 M over
4 752 blocks); the whole run 420.3 M, down from 469.8 M; start and ELF load 13.26 M, down from 13.57 M; CoreMark's
window 18.65 M, down from 21.16 M, the allocator, `memcpy`, and `memset` in it 37 286, down from 2 533 684, none of
it in compiling. The speed baseline's host
instructions per benchmark, measured on `re-write` with features 11, 3, and 12, before and after:

| benchmark | before | after | change |
|---|---|---|---|
| coremark | 20 293 389 | 17 911 006 | −11.74 % |
| aha−mont64 | 13 606 653 | 13 576 495 | −0.22 % |
| crc32 | 17 797 266 | 17 781 473 | −0.09 % |
| cubic | 18 680 108 | 18 651 268 | −0.15 % |
| edn | 18 663 194 | 18 626 153 | −0.20 % |
| huffbench | 13 107 776 | 13 072 031 | −0.27 % |
| matmult−int | 20 083 084 | 20 049 460 | −0.17 % |
| minver | 16 686 639 | 16 655 352 | −0.19 % |
| nbody | 11 873 805 | 11 860 867 | −0.11 % |
| nettle−aes | 15 914 919 | 15 878 006 | −0.23 % |
| nettle−sha256 | 11 728 335 | 11 697 158 | −0.27 % |
| nsichneu | 16 382 213 | 16 342 525 | −0.24 % |
| picojpeg | 17 245 822 | 17 206 935 | −0.23 % |
| qrduino | 14 089 828 | 14 054 721 | −0.25 % |
| sglib−combined | 14 972 435 | 14 952 601 | −0.13 % |
| slre | 14 720 575 | 14 701 787 | −0.13 % |
| st | 15 662 266 | 15 621 902 | −0.26 % |
| statemate | 10 303 006 | 10 268 396 | −0.34 % |
| ud | 15 673 425 | 15 648 968 | −0.16 % |
| wikisort | 11 123 659 | 11 097 923 | −0.23 % |

Feature 4: one author, its design read (ten findings, the lead's BKPT premise reversed among them), a diff read with
three findings and one fix round. `./x gate` 83 s. BKPT has 25 vectors, `bkpt` set by a rule, QEMU's FORCED HardFault
recorded in each; WFE has 30, every prelude now starting with a SEV; WFI alone stays without vectors. 14 302 vectors,
`./x vectors check` passing on both oracles.

Feature 8: one author, its design read; a spike, no gate and no diff read. The report is
[spikes/register-options.md](spikes/register-options.md) (branch `study/register-options`, a616284a8): over all 20
benchmarks, memory operands -1.60 % instructions and -0.23 % cycles, one base pointer -1.42 % and -1.81 %, both
-2.23 % and -1.83 %; the noise floor is a median of 0.23 % per benchmark. Without nsichneu (-13.2 % cycles with no
instruction removed) one base pointer gives about -1.0 % cycles.

Agents' time from feature 3's start, 2026-11-30 12:09 to 16:19 UTC (tools/session-timing.py), over features 3, 4, 8, 11,
and 12, the reads of 5, 6, 7, 9, and 13, feature 6's bound and the start of its spike, and the clock fix; the features
overlapped, so it isn't split: lead 4.2 h wall clock; 22 agents, 8.6 h, of them reviews 0.9 h (10 %; target under
15 %), in tools 2.5 h (29 %; target under 25 %), feature 8's cycle runs and the gates among them.

Feature 13: one author, its design read (13 findings), a diff read (7 findings, no code defect) and one fix round;
two human decisions on migrations (FRED's `ERETU` accepted, `SYSRET` closed). `./x gate` 94 s; the branch's earlier
gate runs: one pass, one coverage failure, one on a dirty tree. `mprotect` calls on the arena, whole run of the
profile example: CoreMark 1 943, nsichneu 2 741, crc32 207, after it 0 each. System time, medians of two rounds of
31 runs at load 2.7: CoreMark 15.7 and 15.9 ms to 6.0 and 6.2, nsichneu 23.7 and 22.4 to 7.1 and 8.8, crc32 5.0 and
5.0 to 4.6 and 4.2; user time unchanged within noise; minor faults +0.1 to +1.0 %. `CPUID` 33 ns, not trapped.
Callgrind's generated code is unchanged (338 257 098 host instructions). The speed check counts user instructions
only: CoreMark -0.56 %, the others -0.01 to -0.02 %, no new baseline. Measured before the `CPUID` at each run's
start, but for the speed check.

Feature 9: one author, a design read (11 findings), two diff reads since it was rebuilt without stubs (7 findings,
then 8, one of them a crash near the time scale's end), and the human's two changes to the mechanism: no stubs, and
resuming inside a cached block. `./x gate` 131 s on the branch (92f6cb3f7); its earlier gate runs failed on the 10 s
limit of sim-vectors' tests under load, one on clippy. Against 81d7a7862, callgrind: the window over all 20 305.51 M
to 299.77 M host instructions (-1.88 %, CoreMark -0.40 %), whole runs 404.48 M to 403.52 M (-0.24 %, CoreMark +0.74
%), compiling a block 10 116 to 11 143 (+10 %), bytes a block 630 to 627; with a stub per boundary it was +30 % and
+48 %. A stop with its resume about 2 000 to 2 300 instructions (load 20 to 24), compiling a block about 10 600; a
missed lookup about 6 300 instructions, where the note estimated 2 000. CoreMark's whole run, medians at load 20:
user 2.78 to 2.05 ms, system 2.60 to 1.92 ms, page faults 1 172 to 347 (the cache's hash). Cycles wait for the quiet
time. The speed baseline's host instructions per benchmark, before and after (the gate's since feature 12, so
feature 13's share is in it):

| benchmark | before | after | change |
|---|---|---|---|
| coremark | 17 911 006 | 17 738 614 | -0.96 % |
| aha-mont64 | 13 576 495 | 13 306 168 | -1.99 % |
| crc32 | 17 781 473 | 17 266 611 | -2.90 % |
| cubic | 18 651 268 | 18 339 364 | -1.67 % |
| edn | 18 626 153 | 18 222 885 | -2.17 % |
| huffbench | 13 072 031 | 12 591 686 | -3.67 % |
| matmult-int | 20 049 460 | 19 542 775 | -2.53 % |
| minver | 16 655 352 | 16 294 072 | -2.17 % |
| nbody | 11 860 867 | 11 654 433 | -1.74 % |
| nettle-aes | 15 878 006 | 15 803 587 | -0.47 % |
| nettle-sha256 | 11 697 158 | 11 487 310 | -1.79 % |
| nsichneu | 16 342 525 | 16 040 355 | -1.85 % |
| picojpeg | 17 206 935 | 16 981 554 | -1.31 % |
| qrduino | 14 054 721 | 13 871 917 | -1.30 % |
| sglib-combined | 14 952 601 | 14 618 294 | -2.24 % |
| slre | 14 701 787 | 14 401 952 | -2.04 % |
| st | 15 621 902 | 15 413 667 | -1.33 % |
| statemate | 10 268 396 | 9 925 885 | -3.34 % |
| ud | 15 648 968 | 15 350 388 | -1.91 % |
| wikisort | 11 097 923 | 10 919 747 | -1.61 % |

Feature 10's bound: [spikes/longer-blocks-bound.md](spikes/longer-blocks-bound.md) (branch
`study/longer-blocks-bound`, 1b5eb7174). Of the generated code over all 20 windows, B and BL inlined -1.36 %, the
conditionals too -6.01 % (loop rule (a), cap 48); in one window with its compiling, realistic, -0.63 % and -4.73 %
(CoreMark +10.0 % and +10.6 %); over the gate's whole runs, +2.0 % and +11.7 %, since the blocks compile 31.7 % and
154.5 % more guest instructions, paid back after 3.1 and 3.7 windows.

Agents' time, 2026-11-30 15:54 to 21:48 UTC (tools/session-timing.py; agents started in the window, so the clock
fix, feature 6's spike, and feature 13's design read are in the line before too, up to 16:19): features 9, 13, the
start of 6, feature 10's bound, the clock fix, the sim-vectors speed and the table fill, their reads: lead 5.9 h
wall clock; 13 agents, 9.1 h, of them reviews 0.6 h (7 %), in tools 8.2 h (90 %; target under 25 %): gates, builds,
and callgrind on a machine whose load was 20 to 48.

Agents' time, 2026-11-30 21:48 to 2026-12-01 19:09 UTC (tools/session-timing.py): the rest of features 6, 9, 10, and
13, features 14 and 15, the bench spikes, the reads, and the mutation run: lead 21.4 h wall clock; 11 agents,
17.3 h, of them reviews 0.5 h (3 %), in tools 9.0 h (52 %; target under 25 %).

Mutation run, `./x mutants --base d54ecd3a1` (2026-12-01): 76 mutants of `sim`, 57 caught, 16 unviable, 3 missed, in
3.5 min. One is equivalent (`HostFlags::of`: each flag has its own bit); two, in `Bytes`' counter, go with the counter.

Feature 6's spike: [spikes/byte-reads.md](spikes/byte-reads.md) (`study/byte-reads`, 6d81fb82a). Reading the flag
words as bytes: cycles -39.9 % over all 20 (CoreMark -12.8 %, aha-mont64 -62.1 %, st -65.3 %, nsichneu +0.5 %), host
instructions +0.18 %; the A/A of the total 0.04 %, the largest of a benchmark 1.06 %. The lead's check with the
CPU's counter of failed store forwardings (`ls_bad_status2.stli_other`, 3 runs each, most of them refused as not
quiet): st 888 M to 47 M, aha-mont64 808 M to 119 M, edn 667 M to 54 M, crc32 202 M to 10 M, CoreMark 56 M to 16 M.
The memory layout alone: nothing. Feature 9's cycles: +0.12 % over all 20 (A/A 0.03 %), instructions -2.06 %.

Feature 10's spike: [spikes/longer-blocks.md](spikes/longer-blocks.md) (`study/longer-blocks`, 82ba35af2), on a base
without the byte reads. Cycles: B and BL -0.54 %, conditionals too -2.31 % (nettle-sha256 +8.19 %), the largest A/A
0.52 %; CPU time of one-window runs +3.86 % and +5.88 %.

Feature 14: one author, its design read (nine findings), a diff read (four, no behavior defect) and one fix round.
`./x gate` 178 s on the branch (29ae2a164). Cycles on today's base (d777c47ce), 6 rounds, base, feature, and base
again (the sibling limit raised to 60 % during the run; without the runs above 20 % the total is -39.76 %): all 20
**-39.36 %** (A/A 0.20 %; largest of a benchmark 3.38 %, statemate), wall time -37.4 %, guest cycles equal; CoreMark
-13.4 %, aha-mont64 -62.3 %, st -64.5 %, matmult-int -59.0 %, nettle-aes, nsichneu, slre, and statemate unchanged
within the noise. The failed forwardings of the flag words fall to 0 in the path count (5.24 M before); the
counter's remaining events are same-width, their cause (memory renaming or 4 KiB aliasing) not resolved. Host
instructions +0.19 % over the window; the speed baseline rewritten, coremark -0.36 %, aha-mont64 +2.58 %, cubic
+0.31 %, minver +0.11 %, nbody +0.29 %, st +0.52 %, the rest within 0.01 %. A stop's block formed only as far as it
is cut: -13.5 % instructions a stop on aha-mont64 (N=100), about nothing elsewhere.

## Decisions
- The test layers are unit tests, ISA tests, model tests (the old L2 and L3), firmware tests, and system tests (the
  human, 2026-11-30).
- `A-vector-generator` and `A-vectors-hints` join this milestone, since hint vectors need a generator the rebuild may
  change (the human, 2026-11-30).
- `A-vectors-it-positions` joins feature 3: the new generator covers every class in every IT position (the human,
  2026-11-30).
- Feature 4 covers every described instruction without vectors today (19, `WITHOUT_VECTORS`), not only the hints;
  an exemption stays only where neither oracle can observe the effect, each agreed by the human (the human,
  2026-11-30).
- No standing permissions: the human decides (2026-11-30).
- The ISA tests' target `tests/l1/` becomes `tests/isa/` (the human, 2026-11-30).
- The core vendor's validation suite and the QEMU golden outputs belong to firmware tests, not model tests
  (the human, 2026-11-30).
- Other authors' tests whose names or comments the rename changes: the author drafts the edits uncommitted, the lead
  commits them, and the diff read checks that only names and comments changed (the human, 2026-11-30).
- Feature 5 only profiles; the human decides what changes from its report (2026-11-30).
- Feature 2: `jobs = max(1, min(cores / 2, (available memory - the host's share) / 3 GiB))` with a 150 s build
  timeout and each job's test threads capped, read at the run's start (the human, 2026-11-30, after the design read
  showed 6 GiB gave at most 5 jobs, not the lead's 8).
- Feature 5: a `#[doc(hidden)]` engine function lists each block's code range and guest pc for the profile's block
  map (the human, 2026-11-30).
- Features 2 and 5 run beside feature 1; feature 3 starts after feature 1 lands (the human, 2026-11-30).
- Feature 5: a `#[doc(hidden)]` accessor `sim_model_cortex_m::__private::translator` lets the profile example reach
  the translator inside `CortexM` (the human, 2026-11-30).
- Feature 3: the generator's classes come from the translator's decode tables, the stored vectors are generated anew,
  the compared state adds PRIMASK, FAULTMASK, BASEPRI, and CONTROL, and the tool is Rust with Unicorn in a crate of
  its own (the human, 2026-11-30).
- The backlog items the milestone takes are removed from specs/backlog/; the process README's "the human edits these
  files" may be wrong (the human, 2026-11-30).
- Feature 3, after its design read: the special registers set by an MSR prelude; FAULTMASK 1 only without a fault;
  both stack pointers stored; the generator's own pc-write and UNPREDICTABLE rules; the FP, stack-limit, NOCP files
  and the disagreement records kept; the oracle tests edited as in feature 1; a cargo-deny rule for Unicorn (the
  human, 2026-11-30).
- Feature 5: the flag stores around a clobbering scope get a share of their own in the report (the human,
  2026-11-30).
- Feature 5's region checks and the flag stores before an access get no feature here: the memory-access milestone's
  features 1 and 2 (routes, the flag-free check) redesign that path; the profile's numbers go to its concept as
  evidence (the human, 2026-11-30).
- Feature 3: one vector file per described instruction; PRIMASK is 1 only in a case that completes without an
  exception, as FAULTMASK (the human, 2026-11-30).
- Feature 3: each encoding gets a case for every pair of two fields' value classes (register roles, conditions,
  shifts, immediates, lists, SYSm, single bits), plus 2 random cases, about 31 700 vectors; generation runs only when
  the ISA changes, so its cost is acceptable (the human, 2026-11-30).
- From feature 5's report: feature 7 stores the flags once before a conditional branch instead of on both paths;
  feature 6 also measures a packed layout of the flags (one word, stored by `lahf` and `seto`) against today's four
  words (the human, 2026-11-30).
- The flag stores around a clobbering scope (3.3 %) wait for feature 6's measurement of the packed layout, which
  would make saving and restoring them cheap (the human, 2026-11-30).
- From feature 5's report: the static register map stays; feature 8, a spike, measures memory operands for R8 to R12
  and a freed `r15` (one base pointer for state and context) mapping one more guest register, in instructions and in
  cycles, before any change (the human, 2026-11-30). Not pursued: two guest registers packed in one host register
  (an extra instruction per read of the high half), `xmm` lanes (a move each way, as costly as memory), the budget in
  a host register (the same instruction count as in memory; the R76 spike measured it 0 to 3.2 % worse).
- From feature 5's report, the budget checks: no register for the budget; feature 9 checks the budget once at a
  block's entry against the block's most expensive path and, where the deadline falls inside the block, patches a
  `jmp` to that boundary's exit stub over its first bytes, so the run stops exactly there (the human's idea,
  2026-11-30); it takes `A-exact-event-stops`. Feature 10 measures blocks across direct branches after it. Code that
  changes is recompiled, not patched (the human, 2026-11-30).
- From feature 5's report: feature 11 drops the dead `mov` before an access, feature 12 reuses the compile buffers
  (the human, 2026-11-30).
- Feature 7 is dropped: storing the flags before a conditional branch's test only shrinks the code, since each run
  takes one path, which stores once today too (its design read); the flag stores before an exit (6.1 %) are left to
  feature 6's packed layout and feature 10's longer blocks (the human, 2026-11-30).
- Feature 12: the per-instruction box of the `#[instruction]` lowering goes (the item keeps the word and the
  lowering's index); `BlockOut` owns the layout, with `new(layout)`, `clear`, and `finish` returning the code's bytes,
  and `Finished` goes; the translation cache reserves room up front (the human, 2026-11-30).
- Feature 12, after phase 1: a block's item keeps the word and a generated `emit` function pointer, and `finish`
  returns a wrapper carrying the code's length (the human, 2026-11-30).
- Feature 3, after phase 2: the override ldrd-immediate/0031 (UNDEFINSTR by DDI0553 §C2.3.2.2.3, where both oracles
  raise UNALIGNED) is kept; the undefined words both oracles execute are not stored, a known oracle gap; the
  translator follows DDI0553 for CSDB, SSBB, and PSSBB inside an IT block and STRD (immediate) P=0 W=0 Rn=15 in this
  feature; WFI and WFE stay out of `gen all` until feature 4 (the human, 2026-11-30).
- Feature 12: the translation cache becomes a table of our own where 0 means empty, allocated zeroed for the
  arena's most blocks, in place of the reserved `HashMap`, whose 0xFF empty markers cost a 2 MiB memset (about 2.1 M
  host instructions) at every translator's start (the human, 2026-11-30).
- Feature 3, after its diff read: the two STREX/STLEX alignment overrides whose vectors start with FAULTMASK 1 (a
  lockup) get replacement cases with FAULTMASK 0; WITHOUT_VECTORS shrinks to WFI, WFE, and BKPT (whose oracles
  disagree on every case) now, and feature 4 decides those three (the human, 2026-11-30).
- Feature 12, after its diff read: the block's cold paths are an `arrayvec::ArrayVec`, a new dependency, in place of
  a hand-written bounded list over an array set to None at every block (the human, 2026-11-30).
- Feature 4: BKPT's vectors store DDI0553's HardFault by a rule of the generator, Unicorn's breakpoint recorded as a
  disagreement and queued for capture; WFE and WFI get vectors where both oracles can make them complete (the human,
  2026-11-30).
- Feature 4, after its design read, which found the lead's BKPT premise reversed: BKPT's rule stores `bkpt`, DDI0553's
  escalated HardFault with HFSR.DEBUGEVT (Unicorn's answer), QEMU's FORCED HardFault the recorded disagreement; `check`
  compares a rule-set outcome against the agreeing oracle and expects the recorded disagreement from the other, the
  README stating the exception; WFI stays exempt, since no case completes on both oracles (the human, 2026-11-30).
- Feature 6 is a spike first: today, narrow `u8` fields, the packed flags, and both, measured in instructions and
  cycles; the human decides from its report what becomes product code (the human, 2026-11-30).
- Feature 6, after its design read (the packed store saves at most one instruction of four, none after a compare,
  and costs more where flags are mixed or rax holds a value): the author first bounds both gains from feature 5's
  results, before any code, and the human decides from the bounds whether the spike runs; narrow fields pay where
  `./x bench`'s cycles drop beyond the A/A noise floor, not by the speed check's instruction count (the human,
  2026-11-30).
- Feature 6, from its bound (spikes/state-fields-bound.md): the packed flags are dropped, since they add host
  instructions in every realistic case (+5 to +7 % of the bench window); the clobbering-scope stores stay as they
  are. Feature 6 goes on as a spike of byte reads: the emitters read the flag words as bytes, no field's type changes,
  measured in cycles by `./x bench` against an A/A noise floor, since 4.8 M byte stores are followed by a 4-byte read
  of the same word, a possible store-forward stall (the human, 2026-11-30).
- From feature 8's report: neither register variant becomes a feature yet; feature 6's spike adds a variant with
  today's register map and the one-base variant's memory layout, to separate nsichneu's gain from the registers'
  (the human, 2026-11-30).
- The bench tool's clock run is fixed before `./x bench-reference` runs again (the human, 2026-11-30): it is the
  gate build's CoreMark, whose window the translator cut to about 6 ms, where it read 1.3 to 1.5 GHz against the
  stored 4.75 GHz (feature 8's report): 994 `mprotect` calls, 6 to 7 ms of kernel time, whose cycles `cycles:u`
  doesn't count, against 2 ms in user mode; the clock run is now the bench build's CoreMark. `./x bench-reference`
  calibrated with it, so it would have stored an idle clock that is too low, and its clock check would have rejected
  nothing.
- Feature 9, after its design read: the author drafts the edits of other authors' tests that rely on the late stop,
  each new value derived from the cycle costs, and the lead commits them; the patch rule's test records the jump
  targets' offsets, with no new dependency (the human, 2026-11-30).
- The engine's `mprotect` calls go: the arena is mapped twice, once writable and once executable, rather than
  writable and executable at once, which keeps W^X (the human, 2026-11-30).
- Feature 13: `libc` and `memmap2` become direct dependencies of sim-engine; a `CPUID` before entering generated code
  if code was written since the last entry, on every x86-64 host; Linux x86-64 only until the engine is ported (the
  human, 2026-11-30).
- Feature 10: the spike may measure a guessed branch direction and loop rules, which change cost only (product code
  needs its own decision, principles.md, "Optimizations"); its bound runs after feature 9 and decides whether jumping
  back inside a block is measured (the human, 2026-11-30).
- Feature 13: a host that returns to user mode by FRED's `ERETU`, not a serializing instruction, could run stale
  code after a migration between the `CPUID` and the stub; accepted as a named risk, over a system call per write batch
  or memory writable and executable at once (the human, 2026-11-30).
- Feature 13, after its diff read: the `CPUID` also runs at the start of every `Translator::run`, since a migration in a
  system call between two runs returns by `SYSRET`, which doesn't serialize; what stays accepted is a migration during
  a run on a host that returns by `ERETU` (the human, 2026-11-30).
- Feature 9 builds patching directly, without the spike against a cut copy, since feature 13 makes a write cheap; its
  report measures a stop (the human, 2026-11-30).
- Feature 6's cycle rounds and `./x bench-reference` wait for a quiet time the human names (2026-11-30).
- Feature 9, from its author's check of the note: where liveness dropped a boundary's flags, its exit stub runs the
  instructions from the last boundary with correct flags again, computing them (over deleting the liveness pass, +0.46 %
  instructions over all 20, aha-mont64 +2.21 %); `Armv8m::new`'s doc bounds cycles by `i32::MAX` (the human,
  2026-11-30).
- Feature 9, from its measurements (a stub per boundary: compiling +30 % a block, code +48 %, whole runs +2.1 %): no
  stubs; a patched jump goes to one stop routine that saves the host flags, Rust finishes the stop from the boundary's
  record, and where liveness dropped the flags the missing instructions run as a block compiled for that stop; this
  replaces the stub that runs them again (the human, 2026-11-30).
- Feature 9: the first entry of a run reuses the cached block whose boundary is the pc, loading the host flags to match;
  only a branch inside a run compiles its target (the human, 2026-11-30). The design read's claim that a block can't be
  entered in its middle was wrong.
- The 10 s limit of a unit test stays; the slow part of `sim-vectors` behind its slow tests is found and fixed (the
  human, 2026-11-30).
- Feature 9's branch also reserves the assembler's room for local labels, which feature 12 left at 0, as a commit of
  its own (the human, 2026-11-30).
- The four rules tests of sim-vectors reuse a translator (the author drafts, the lead commits), and after feature 9 the
  engine stops filling its 64 KiB table twice at a translator's start (the human, 2026-11-30).
- Feature 9: the translation cache's hash keeps neighbouring pcs together, so that the resume lookup's probes touch few
  pages, if its diff read finds that sound with the linear probing; the squash writes a new speed baseline (the human,
  2026-11-30).
- Feature 9 keeps the cache's hash of neighbouring pcs: +0.03 % host instructions over all whole runs, +1.4 % where a
  run stops every cycle, against 15 to 40 % less time of the whole runs measured and a quarter of CoreMark's page
  faults (the human, 2026-11-30).
- Feature 10, from its bound: loop rule (b) and the cap of 96 go; the bound is extended with a rule against compiling
  the same code twice (a block goes on into a target only where no block starts yet, else chains to it) before the human
  decides on the spike (the human, 2026-11-30).
- The mutation run stays at the milestone's end (the human, 2026-11-30).
- Feature 10: the spike builds d3 (at most one other copy of the target's code), with B and BL alone and with
  conditional branches, at cap 48 (the human, 2026-11-30).
- The spikes' cycle rounds (features 6, 9's comparison, 10) run without the calibrated idle clock and its clock check,
  with the check for other load and the A/A floor, once the other workspaces' heavy work ends; only `./x
  bench-reference` needs a quiet machine, at the milestone's end (the human, 2026-11-30, over the earlier line on a quiet time).
- Feature 10 ends after its spike, measured and not built (the human, 2026-12-01).
- Feature 14: byte accesses of the flag words, from feature 6's spike, with the block of a stop formed only as far as it is
  cut as a commit of its own (the human, 2026-12-01).
- A spike tests a deterministic estimate for `./x bench` under valgrind (instructions, simulated cache misses and branch
  mispredictions, and simulated failed store forwardings from an access trace) against the cycles measured for the
  spikes' variants; `./x bench` is to be deterministic under any load, `./x bench-reference` accurate on a quiet machine,
  with our simulator in it too (the human, 2026-12-01).
- Feature 14: aha-mont64's host instructions rise by about 2.5 %, over the gate's 2 %, for 62 % fewer cycles: accepted,
  with a new baseline (the human, 2026-12-01).
- The bench tools become feature 15 of this milestone (the human, 2026-12-01).
- Feature 15, from what each tool is for: `./x bench` measures our simulator under callgrind (instructions split into
  start, compiling, and generated code; instruction-cache misses; the estimate; the failed store forwardings), writes a
  committed file, and compares with any commit's; the gate runs it, the file must be current (the 2 % limit: below);
  `./x bench-reference` gives wall time of us and the competitors on a quiet
  machine; perf stays in `./x perf` alone. The forwarding count gets a faster way than the memory trace first (the
  human, 2026-12-01).
- Feature 14 keeps the careful wording on the stalls left; 4 KiB aliasing isn't looked into there (the human,
  2026-12-01).
- Feature 15: the 2 % counts on both the estimate and the window's instructions; the committed file is current within
  0.1 %; `./x bench-reference` needs comparable, repeatable numbers without special settings: a spike tests duet
  benchmarking (us and the competitors at the same moment, ratios, in pairs and all four at once) before the note's
  wall time is decided (the human, 2026-12-01).
- Feature 15's `./x bench-reference` runs each simulator alone, one after another and interleaved over three rounds, on
  a quiet machine; no duet, no pairs, nothing in parallel: duet and parallel runs repeat no better and change the ratios
  (spikes/duet-bench; the human, 2026-12-01).
- Feature 15's `./x bench-reference` shows each simulator's peak memory too (the human, 2026-12-01).
- Feature 15, from its author's check of the note (the lead): bench/reference/reference.json is deleted, the
  quiet-window run writes it anew.
- Feature 15's 2 % limit is against `main`, in place of where a feature's branch left (the human, 2026-12-01): small
  losses add up, and a feature may lose what a later one gains back. The gate reports the rises over 2 % and doesn't
  fail on them; the human approves them with the merge. The committed numbers are the record: no `[accepted]` table,
  no `milestone-branch` setting.
- Feature 15, from its design read (the human, 2026-12-01): the reference's keys keep today's full machine key; a ratio
  whose A/A is over 8 % is shown with a "?"; every simulator pinned to two cores; no start time; numbers of another
  toolchain, CPU, or ELF aren't compared.
- `sim-vectors` becomes a mutant group: the oracles catch a wrong vector, not a case the generator leaves out.
  `sim-macros` and `sim-vectors-unicorn` stay out, with the reason in testing.md (the human, 2026-12-01).
- `./x bench-reference` gets `qemu-icount`, QEMU with `-icount shift=0,align=off,sleep=off`, as the previous
  implementation had; the rewrite had lost it (the human, 2026-12-01).
- The generator rejects unaligned store-exclusives, which both oracles complete against DDI0553 §E2.1.125; the committed
  vectors and their overrides stay. No test regenerates the committed vectors: it would pin every draw. Which pairs
  the kept cases lose is measured before the merge (the human, 2026-12-01).
- Feature 16, from the measurement that 661 pairs have no executed vector (none failed in the translator): a pass in
  `gen` for the missing pairs outside IT blocks, always on, its vectors (about 407) appended to the class's file;
  `gen`'s classes run in parallel; no permanent check of the corpus (the human, 2026-12-01).
- Feature 16 regenerates the integer vector files at their seeds (the human, 2026-12-01): the allowed differences are the
  appended vectors, the 10 msr-register vectors whose BASEPRI value has low bits, and the strex and stlex ones the
  alignment rule rejects, whose three overrides go; a test of ours keeps the translator's UNALIGNED there. So there
  is no `gen --missing` and no new file. Oracle disagreements are settled by DDI0553 where it decides (a study first).
- Feature 16, from the study of the 366 disagreements at seed 1 (the human, 2026-12-01): rules state an outcome with a
  condition (a store with PC as base, unaligned multiple and ordered accesses: 110 cases); words that DDI0553 calls
  UNPREDICTABLE aren't drawn and SP writes that aren't a multiple of 4 are rejected; PLDW, YIELD, ISB in an IT block,
  MSP and PSP, and FP words stay for the hardware. The M33 manual's choices for UNPREDICTABLE words aren't vectors.
- Feature 16: the regeneration may replace the vectors of the store and load files whose draws change because a word
  that is both UNDEFINED and UNPREDICTABLE is no longer drawn, P=0 W=0 with Rt 13 or 15 included; condition: no item an
  old executed vector covered is lost, but for items of such words (the human, 2026-12-01).
- Feature 17 in this milestone, not the next: the vector files are then replaced once. Feature 16's squash waits for
  the spike: without its pass and regenerated files if the spike leads to feature 17, complete if not (the human,
  2026-12-01).
- Feature 17 from its spike (the human, 2026-12-02): `single8e`; pairs of every two columns, values included, and
  triples of an operation with two edges; 4 IT vectors per encoding and MOV's conditions; LDRD and STRD with sz 11
  UNDEFINSTR by a ruling; a row stops at the first known disagreement, 2 per encoding recorded; features 16 and 17
  land as one commit, without 16's pass and regenerated files.

- Feature 17: no option for other values (no seed, no salt); the irregular values come only from the case (the human,
  2026-12-02).
- Features 16 and 17 landed as one commit (2026-12-02): 56 298 vectors in format A, 12.2 MB; 265 813 of 307 504 pairs
  and 6 950 of 6 950 triples shown, the rest without a word (40 579) or a register (1 024), and 88 lost to known
  disagreements; 19 of 20 planted translator bugs found by the corpus, the 20th by a unit test; `gen` 34 s with 8
  threads, 111 s with one, the same bytes; feature 16's regenerated records restored.
- No second full mutation run after features 16 and 17: feature 17 ran the mutants over its changed lines four times,
  and the diff read judged the survivors (the human, 2026-12-02).

Agents' time, 2026-12-01 19:09 UTC to 2026-12-02 (tools/session-timing.py): `qemu-icount`, the mutation review of
sim-vectors, features 16 and 17 with their spike, studies, and reads: lead 19.7 h wall clock; 11 agents, 9.6 h, of
them reviews 0.9 h (9 %), in tools 6.8 h (71 %; target under 25 %).

