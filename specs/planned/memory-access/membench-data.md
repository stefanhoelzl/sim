# Feature 2: membench-system and membench-arrays

Status: agreed; the design read's ten findings folded in, the human's two decisions taken. Milestone:
[memory-access](README.md). Benchmarks: [workloads.md](workloads.md). Kernels and proportions: [feature 1's
report](study/report.md#kernels-and-proportions).

## Goal
The two data parts of membench, on today's translator, so that features 3 and 4 have their baseline: per part one ELF
per kernel and one mix of its kernels in the report's proportions. Done when:
- the 16 kernel ELFs and the 2 mixes build in both of `tools/bench/build.py`'s builds and pass their self-checks on
  sim and on QEMU, QEMU `-icount`, Renode, and Unicorn;
- each mix's measured shares of accesses match the report's proportions within 0.5 points;
- `bench/numbers.toml` holds the new entries (`./x bench --write`), the benchmark tests hold their stored cycles (a
  baseline of today's translator, not an oracle: nothing else has run them), and `./x bench-reference` gives a ratio
  for each;
- `./x gate` passes.

## The benchmarks
| Part | Kernels (ELF `membench-<part>-<kernel>`) | Mix |
|---|---|---|
| system | `queue`, `stream`, `lists`, `alloc`, `packets`, `calls`, `copies`, `interpreter` (S1 to S8) | `membench-system` |
| arrays | `dot`, `biquad`, `fft`, `strided`, `cipher`, `hash`, `bignum`, `pixels` (A1 to A7, A3 as `fft` and `strided`) | `membench-arrays` |

What each kernel does, its working set, and what it keeps of its context are the report's kernel tables; they are the
specification. The report's decisions hold: no kernel depends on guest time, copies and fills are loops of the
kernel's own and never a C library routine, `ram-flag-poll` and writes into code are out.

## How the kernels are written
- One fresh agent writes all 16, from a brief that names only the report's
  [patterns](study/report.md#patterns), its kernel tables, and the code rules below. It names nothing of the access
  path's design or the fast path's ideas ([workloads.md](workloads.md#the-benchmarks)).
- Code rules:
  - C, with the triggers and output of `bench/firmware/common/bench.h`; data and constants of the kernel's own, no
    project's code; nothing depends on guest time.
  - One call is one repetition, on the same input each time, so the result of a call doesn't depend on how many ran
    before; a call is at most 1 % of its mix's accesses.
  - No result depends on an absolute address (the platforms' memory maps differ: QEMU's `mps2-an505` has RAM at
    `0x3800_0000`); a pointer is never hashed, compared by value, or folded into a checksum.
  - The checksum covers every output the call produces, by value (FAILED_APPROACHES.md, "A checksum that isn't
    value-sensitive").
  - An unaligned access is written as a `memcpy` of a fixed size 2 or 4 into a local, or through a packed struct's
    field, never by casting a pointer, so the compiler can't merge it into `LDRD` or `LDM`, which fault unaligned
    on the M33.
- The author integrates them into the build, the tests, and the tools, and doesn't change what a kernel does; a
  kernel it thinks wrong is a question to the lead.
- The diff read checks each kernel against the patterns it names.

## The mixes
- A mix calls its part's kernels in a fixed sequence, each with a repeat count; `MEMBENCH_SCALE` repeats the whole
  sequence, so both builds have the same shares.
- A kernel's share in a mix counts every access of its calls, its callees' included. `calls` (S6) calls small
  operations of S1 to S5 so that most of its accesses are frames and saves; the feature's report gives that share from
  its stack-pointer-relative sites, as run 2 of the study did.
- The repeat counts: each kernel ELF's window, measured once on QEMU with the spike's plugin
  ([spikes/qemu-access-counts.md](spikes/qemu-access-counts.md)), gives its accesses per call; count = proportion x
  the mix's target total / accesses per call, rounded; the target total is about 3 M accesses per sequence in the
  gate's build. The counts are frozen as constants in the mix's source.
- The check: the mix's own window is measured too; its total must equal the sum of count x accesses per call within
  0.1 %, and each share, count x accesses per call over the measured total, must be within 0.5 points of the
  report's proportion. The measurement and its commands are in this feature's report, `membench-data-report.md` in
  this directory.
- A mix is version 1 once its counts are frozen; a change makes version 2 ([workloads.md](workloads.md)).

## Sizes and self-check
- `MEMBENCH_SCALE`, as Embench's `CPU_MHZ`: in the gate's build each ELF runs 3 to 6 M guest cycles, like the Embench
  kernels; the competitor build scales it as `CPU_MHZ` 600 does. A kernel's working set is at most 20 KB, a mix's
  about 67 KB (system) and 49 KB (arrays), under the 192 KB of Renode's STM32L552.
- Each kernel checks what it can by itself (a copy equals its source, a decoded packet its encoding) and sets `r0`, as
  Embench's `verify_benchmark` does, and prints one line `checksum: 0x%08x` of its last call; a mix prints its
  kernels' lines.
- Since a call's result doesn't depend on the repetitions, the checksum lines are the same in both builds: one
  expected file, `bench/firmware/membench/expected.txt`, holds the values QEMU, Renode, and Unicorn agree on in the
  competitor build, as CoreMark's crcfinal for 3000 iterations (`tools/bench/coremark-crcfinal.toml`) came from them.
  A gate-scale run on Unicorn, whose layout is the CPU-only machine's, confirms that the gate's build prints the same.

## Changes to the tools
- `common.verdict` checks the membench ELFs' lines against `expected.txt`, beside CoreMark's lines; its CoreMark
  table stays as it is. The Rust benchmark tests read the same file.
- The speed check (`tools/gate/speed.py`, `tools/bench/bench.py`) compares over the benchmarks both files hold and
  shows the others as new: `main`'s file lacks the membench keys until the milestone merges, and today that makes
  every benchmark "not comparable". A test covers a file with new keys.
- `tools/bench/test_wall_time.py:261` counts 20 benchmarks; it becomes `len(BENCHMARKS)`. The test isn't the author's
  (AGENTS.md rule 3): the lead decides this edit before it is made.

## Where it goes
- `bench/firmware/membench/`: one C file per kernel, one per mix, shared helpers; the platform layers as they are.
- `tools/bench/build.py`: `MEMBENCH` lists the 18 ELFs; `common.BENCHMARKS` takes them; the tools change only as
  [Changes to the tools](#changes-to-the-tools) says.
- `crates/sim-model-cortex-m/tests/benchmarks/`: a test per ELF with its stored cycles, as the Embench kernels have.

## Decisions
The human's, 2026-12-02, on the design read's two questions:
- A kernel's share counts every access of its calls; `calls` (S6) keeps its operations of S1 to S5 small, so most of
  its accesses are frames and saves, and the feature's report gives that split.
- The membench stored cycles join "keep their guest cycles" in the milestone's "Done when".

## Public API
None.

## Tests that decide "done"
- Each of the 18 ELFs passes its verdict on sim (its test in the class `bench`, with its stored cycles) and on the four
  competitors (`./x bench-reference --benchmark <name>`).
- Each mix's measured total matches its counts within 0.1 %, and its shares are within 0.5 points of the report's
  proportions.
- The speed check's test with new keys; the verdict's test with membench lines.
- Once, in the feature's report: each checksum line changed by one bit fails its verdict; one output word of each
  kernel, corrupted in a build for the test, changes its checksum; each kernel's disassembly
  shows the accesses its patterns name (unaligned word loads in `packets` and `cipher`, multiple-register transfers in
  `calls`, constants loaded from flash in `dot` and `interpreter`).
- `./x test-tools tools/bench` passes with the longer list.

## Risks
- Today's translator may mishandle an access a kernel makes on purpose (unaligned words, narrow writes): a failing
  verdict is a find for the human, not a reason to change the kernel.
- The compiler may turn a kernel's accesses into other forms (a byte loop into words, a call inlined); the disassembly
  in the report decides, and the kernel's attributes fix it.
- The gate's benchmark tests, `./x bench`, and `./x bench-reference` take about twice as long (18 ELFs beside 20).
- The proportions are mostly estimates (the report's marks); version 2 follows the runs that settle them.

## Mechanisms added, each with what it replaces
- `bench/firmware/membench/` and `MEMBENCH`: none replaced.
- The membench lines of `expected.txt`: none replaced; CoreMark's check is unchanged.
- The speed check over common keys: replaces "not comparable" for a file with new keys.

## What it deletes
Nothing.

## Changes after the agreement
- The mix's target total is about 3 M accesses, not 1.5 M, so a call may make about 30 000 accesses and the strided
  kernel keeps its 1 024-point transform and the bignum kernel its full 64-limb multiply; a mix runs about 10 M
  cycles in the gate's build (the human, 2026-12-02).
- The strided kernel (A3, 22.9 %) is two kernels: `fft`, the 1 024-point FFT in plain C, at 17 % of it, 3.9 % of the
  arrays mix; and `strided`, the covariance updates and patches, at 19.0 %. The full FFT alone is about 41 000 to
  50 000 accesses, and with the table's makeup one call would be about 240 000. 16 kernels, not 15; the arrays mix's
  target total is about 5 M accesses (about 15 M cycles in the gate's build), the system mix's 3 M (the human,
  2026-12-02).
- The measured sizes (the feature's report): the system mix's window is 14.6 M cycles and the arrays mix's 64.9 M in
  the gate's build, not about 10 M and 15 M, because soft float costs `biquad`, `strided`, and `dot` 9 to 60 cycles
  per access; the shares are by accesses and hold. `bignum`'s self-check runs 5 M cycles after its window, so its ELF
  runs 9.1 M. The arrays mix's `.bss` is 59.8 KB, not 49 KB. The competitor runs fit their 600 s timeout (the lead,
  2026-12-02).
- After the diff read (the human, 2026-12-02): `dot` and `pixels` run at their table's sizes (FIR blocks of 64,
  overdraw 3) and `hash` hashes 2 KB of each 4 KB input, since the table's full 4 KB is about 70 000 accesses, above
  1 % of the arrays mix; the arrays mix's counts are measured again before they freeze. The arrays mix's size in the
  gate's build is accepted. In the competitor build the two mixes run at `MEMBENCH_SCALE` 150, the kernels at 600: at
  600 the arrays mix is about 4 minutes of guest time at 160 MHz.
