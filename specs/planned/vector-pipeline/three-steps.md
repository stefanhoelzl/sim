# Feature 3: the three steps and their files

Status: done (gate passed on 4b0ca2af9; [the spike](spikes/regions.md)). Milestone: [vector-pipeline](README.md).

## Goal
`./x vectors gen` becomes three commands linked only by files: `inputs` writes each class's cases from the plan with
no oracle, `record` runs them on one oracle and writes its results, and `expect` merges the results into the
expected outcomes and the disagreements. The ISA tests read the inputs and the expected files. Done when every
format-A vector of feature 2 shows its outcome unchanged in `expected/`, but those of `again` rows, the ISA tests pass
on the new files, and `./x gate` passes. A hardware results file isn't built here.

```text
 plan ──► inputs ──► inputs/<class>.txt ──► record --oracle X ──► results/X/<class>.txt
                            │                                            │
                            └──────────────► expect ◄────────────────────┘
                                               ├──► expected/<class>.txt
                                               └──► disagreements/<class>.txt
```

## The commands (public API)
```text
sim-vectors inputs --class <slug|a,b|all> [--root DIR] [--jobs N]
sim-vectors record --oracle <unicorn|qemu> --class <slug|a,b|all> [--root DIR] [--jobs N]
sim-vectors expect --class <slug|a,b|all> [--root DIR]
sim-vectors gen --class <slug|a,b|all> [--root DIR] [--jobs N]     inputs, record on both, expect
sim-vectors list
sim-vectors conformance
```
Each command overwrites its files; the git diff is the review (the human, 2026-12-06). `check`, `--known`, `--out`,
and `--records` go (crates/sim-vectors/src/cli.rs:24-27, 44-80). `./x vectors` runs `conformance` before `record`
and `gen` (x:867-878). `expect` fails on a results file whose ids or order differ from the inputs', or that is
missing.

## The files (public API)
Every number is lower-case hex without a prefix; fields are separated by `|`, every line has its kind's fields, an
empty field included; a header line, then one line per case in the plan's order. `<id>` is `<encoding> <row>`,
unique per class. An outcome is format A's field 7: `!<kind>`, or the changes, empty where only the pc moved on.
- **`inputs/<class>.txt`:** header `I|<class name>|armv8m.main+dsp`; a line
  `<id>|<insn>|<r0..r15>|<xpsr msp psp primask faultmask basepri control>|<memory>|<monitor>`. PRIMASK and FAULTMASK
  are the case's own. The memory is a pattern token: `w<word>` every word that word; `f<k>` the function `k`
  (0 odd, 1 even, 2 half, 3 word); `t<bits>` the branch-target words; `s` the store bytes; a `/sp` suffix clears the
  low two bits of every byte. It fills three regions, then the instruction is written at R15: from R15 rounded down to
  4 minus 0x1010, 0x2030 bytes, within the code window; the whole data window; the whole stack window. The rest of
  the memory is zero.
- **`results/<oracle>/<class>.txt`:** header `R|<class name>|<oracle>`; a line
  `<id>|<outcome with PRIMASK and FAULTMASK 0>|<outcome with the case's own>|<accesses>`. The second outcome is
  `-` where the case's masks are both 0 or the first run didn't complete. The accesses, Unicorn's only and empty
  for the others, are those of the first run: `r<addr>:<size>` or `w<addr>:<size>`, separated by spaces.
- **`expected/<class>.txt`:** header `E|<class name>|<oracles>`; a line per input, either
  `<id>|<primask faultmask>|<outcome>|<rule>|<others>`, the masks the outcome holds with, the rule and the
  `<oracle>=<outcome>` of the others empty unless a ruling set the outcome; or `<id>|-<reason>` with the reasons
  `disagree`, `unpredictable`, `platform`, `unexpected`.
- **`disagreements/<class>.txt`:** header `D|<class name>`; a line `<id>|<oracle>=<outcome>|<oracle>=<outcome>`,
  the outcomes with PRIMASK and FAULTMASK 0, for each case whose expected line is `-disagree` or ruled.

Each `<oracle>=<outcome>` is a `|` field of its own, in `expected/` as in `disagreements/`: an outcome contains
spaces (the human, 2026-12-06).

tests/vectors/README.md takes this section's text as its format description, with each pattern's byte at an address
written out as `Memory::byte` computes it (crates/sim-vectors/src/plan/values.rs:437-460); its "add-only" policy
(:16-18) becomes the human's decision on each change of `inputs/` and `expected/`. `thumb/<class>.txt` of format A,
`disagreements/*.json`, and `hw-capture-queue/` go (the human, 2026-12-06); `thumb/fp_*.json` and `thumb/stkof.json`
of format 2 stay.

## How it works
- **`inputs`** (generate.rs's `Run` split): the plan's rows, the triples', the others', and the undefined words
  (generate.rs:176-205, 364-390), each its first case. A word that writes the pc (`writes_pc(fields)`,
  rules.rs:469) and loads a word from an address that isn't a multiple of 4 gets its base moved as the second
  attempt moves it (plan/case.rs:223-224); a row that stands today keeps its case. `ALTERNATIVES`, `AGAIN`,
  `Plan::again`, and the attempt number go.
- **The oracle interface (crate interface):** `record` makes one oracle by name; `Oracle` gains `accesses()`, which
  only Unicorn's answers; `Oracles`, `TracingOracle`, and `MakeOracles` (oracle.rs:111-143, cli.rs:21) give way to a
  maker of one oracle by name.
- **`record`:** per case, the oracle's `step` on the state whose blocks are the three filled regions, the instruction
  in place; where it completes and the case's masks aren't both 0, a second `step` with them.
- **QEMU between cases:** before every case the session writes all three regions in full and rewrites its
  Non-secure area (oracle.rs:26-34), which a store from a small base can reach; every other Non-secure address a
  case can store to faults or reads as zero (the memory protection controllers, feature 2). This replaces
  `Session::dirty` and the frame zeroing (qemu.rs:174-177). The system control space stays: a store into it persists
  until the next reset.
- **`expect`:** builds each encoding's plan again (its rules, its pairs; the undefined words their expected
  exception, cases.rs), reads the inputs and the results, and decides each case on its outcomes with PRIMASK and
  FAULTMASK 0, in today's order (generate.rs:397-433): outside the windows (Unicorn's accesses), `unpredictable` (an
  unaligned pc load, SP bits 1:0), a ruling, a platform fault, agreement, DDI0553's outcome (`unexpected`). Where
  both oracles completed and agree, the outcome with the case's masks is the expected one, with those masks, if the
  oracles agree on it; else the one with 0. It prints the pairs and triples shown, left, and never
  (generate.rs:250-300).
- **The ISA tests** (crates/sim-isa-armv8m/tests/isa/main.rs): read `inputs/` and `expected/`, joined by id in order;
  fill the regions from the pattern, implemented from the README (the human, 2026-12-06), the rest zero; skip the `-`
  lines; compare as today, the writes against the filled memory. A test keeps its address space from vector to
  vector and writes only the bytes that differ from the previous vector's memory, replacing `cleared`
  (main.rs:687-696); target: each test under 100 ms of CPU (testing.md), the 1615 undefined T32 words included.
- **Goes:** `shrink`, `candidates`, `simpler_values`, `prepare`, `touched`, `reduce`, `still_disagrees`
  (generate.rs); `Case::keep`; `Config::records` and `Generated`'s record counts; `Disagreement` and its JSON
  (format.rs:308-345); the format-A reader and writer (format/text.rs) where the new files don't reuse them;
  `cli.rs`'s `Files`, `record`, `unrecorded`, `check`, and their tests (cli/tests*.rs); generate/tests_rows.rs:118-173;
  rulings.rs:308-309. Readers of `thumb/` follow: items/tests.rs:117, plan/tree/tests.rs:473-480,
  plan/tests.rs:1496-1520.
- **Docs:** tests/vectors/README.md; testing.md:31-37, 47, 105-108, 197; x:25; the crate docs (lib.rs:2-10,
  generate.rs:1-18, cli.rs:1-6). The backlog's `A-capture-queue-name` (hardware-captures.md) and
  `B-vectors-qemu-prelude` (ideas.md) go: their reason goes with this feature (the human, 2026-12-06).

## A spike first
No code has written 24 KiB of regions per case through the gdbstub. The author measures first, on feature 2's
cases: gdbstub round trips and bytes per case, today's and with the full regions (deterministic, unlike wall time
at the host's load); and from Unicorn's traces, the cases that store outside their regions, by where. Target: at most
twice feature 2's round trips per case. A store into the system control space, if any case makes one, comes back to
the human with its count.

## Tests that decide "done"
- A one-time check, an ignored test over feature 2's files at 6aaa7af21 (the `SIM_OLD` pattern,
  plan/tree/tests.rs:473-480) with a minimal format-A reader: every vector has an expected line of its id with the
  same registers, special registers (the masks the expected line's), monitor, and outcome, but the `again` rows';
  and each byte of its blocks is its token's pattern byte, the one outside check of both pattern implementations.
- `inputs` runs with an oracle maker that fails; `inputs` and `expect` twice give identical files; ids unique.
- The four formats' parsers and writers, a line of each kind both ways; `expect`'s order of reasons, a case each, and
  its errors on a stale or missing results file.
- The mask probe: a case that completes, and one that faults, with masks 1; QEMU's regions after a fault and after the
  pc moves to another region; the same filled bytes on both oracles; `--jobs 1` and `--jobs 4` give the same files.
- The ISA tests on the new files; `./x vectors conformance`; `./x gate`.
