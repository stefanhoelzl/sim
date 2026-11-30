# Feature 6: the bounds of the packed flags and the narrow fields

Status: the bound before any code of [feature 6](../state-fields.md), by its design read's decision (the
milestone's Decisions). Evidence: the script, its output, and the bench run it reads; no product code changes.

The packed layout of the design note (bit C holds C) adds host instructions in every bound: +1.95 % of the bench
window at best, +6.81 % realistically. A packed word holding NOT C, x86's borrow, is the only form with a gain:
4.71 % on nsichneu and 1.45 % on CoreMark at best, but +0.16 % over all 20 at best and +5.02 % realistically.
Narrow fields change no instruction. 4.8 M executed reads of a flag's word follow a byte `setcc` to it in the same
block, a failed store forwarding each; at 11 cycles each, the most they can cost is 36 % of the window's cycles,
an upper bound that only `./x bench`'s cycles can test.

## Files and commands
| File | Holds |
|---|---|
| [`state-fields-bound.py`](state-fields-bound.py) | the script: reuses [overhead.py](../overhead/overhead.py)'s classes and adds the cases, the costs, rax, and the pairs |
| [`state-fields-bound.txt`](state-fields-bound.txt) | its output: every number below, per benchmark |
| [`state-fields-bound-bench.json`](state-fields-bound-bench.json) | the `./x bench` run whose host IPC turns instructions into cycles |

Run at 3306308f3 (rustc 1.99.0, valgrind 3.22.0, AMD Ryzen 7 7840U, Zen 4), in the repository's root:

```text
./x cargo build --release -p sim-model-cortex-m --example profile --features testing
E=$(uv run --no-project tools/bench/build.py)    # the gate build, key e33c2fad7, as feature 5
D=specs/planned/vectors-and-speed
uv run --no-project $D/overhead/overhead.py collect target/native/release/examples/profile $E target/profile
./x bench                                        # target/bench/results-*.json, copied as state-fields-bound-bench.json
uv run --no-project python -I $D/spikes/state-fields-bound.py target/profile $D/spikes/state-fields-bound-bench.json \
  > $D/spikes/state-fields-bound.txt
```

The window and the 20 benchmarks are feature 5's. Features 11 and 12 landed since: the window is 305 645 387 host
instructions (feature 5: 321 406 617), the generated code 302 263 495; the flag stores' instructions are unchanged.
Feature 5's class "flag stores" also holds 3 738 127 `cmp` and `bt` of a flag's word (overhead.py takes a memory
first operand for a store): the real stores are 38 851 644, 12.9 % of the generated code.

## The packed stores, by case
All 20, the bench window. Host instructions today and packed; "C" is the design note's word, "NOT C" the borrow's.

| case | runs | today | C: best / realistic | NOT C: best / realistic |
|---|---|---|---|---|
| all four from EFLAGS, C normal | 1 030 556 | 4 122 224 | 3 091 668 / 5 354 224 | 4 122 224 / 6 384 780 |
| all four from EFLAGS, C inverted (after `cmp`, `sub`) | 7 139 010 | 28 556 040 | 28 556 040 / 39 530 150 | 21 417 030 / 32 391 140 |
| mixed: EFLAGS and constants | 1 693 | 6 772 | 8 203 / 11 399 | 9 302 / 12 498 |
| mixed: EFLAGS, others in their words (after a logic setter) | 1 992 180 | 4 041 180 | 7 894 702 / 9 514 606 | 7 911 900 / 9 531 804 |
| single flag (`Carry::Stored`, a setter keeping C or V) | 1 553 290 | 1 553 290 | 4 557 054 / 4 557 054 | 4 557 054 / 4 557 054 |
| constant | 335 373 | 572 138 | 501 924 / 501 924 | 501 924 / 501 924 |

- **The sequences:** all four, `lahf ; [cmc] ; [and ah,0xC1] ; seto al ; mov [w],ax`, 3 to 5. Mixed with words,
  `lahf ; [cmc] ; and ah,m ; and BYTE [w+1],~m ; or BYTE [w+1],ah`, plus V's own byte. A single N, Z, or C,
  `setcc cl ; [shl] ; and BYTE [w+1],~bit ; or BYTE [w+1],cl`, 3 or 4. A V alone, `seto BYTE [w]`, 1.
- **Best:** no mask (every reader takes the word through `sahf` or a bit test) and rax never in the way (the store
  moved before the code that fills it). **Realistic:** the mask `and ah,0xC1` at every `lahf`, and `mov ecx,eax`
  and back where rax is live: 2 533 550 of the 8 169 566 all-four runs and 789 520 mixed runs, 6 646 140
  instructions. rax is live by a forward scan of the host code over jumps (`state-fields-bound.py`, `rax_live`).
- **The ceiling:** with every all-four run one instruction shorter and every other case free, the gain is 1 030 556
  (0.34 % of the window) with C, 7 139 010 (2.34 %) with NOT C. The other cases are not free: the logic setters
  (x86 clears CF and OF) and the single-flag stores make a merge.

## The loads
Today's `test_words` and carry reads, against `mov ax,[w] ; add al,0x7f ; sahf` (GE, GT), `mov ah,[w+1] ; sahf`
and a `cmc` with C (HI), `test BYTE` (one flag): +188 719 (+0.06 % of the window) with C, +823 050 (+0.27 %) with
NOT C, where each ADC's carry-in and each carry value needs one more instruction. CoreMark +20, nsichneu 0.

## The bounds
Stores and loads together, the change in host instructions (`state-fields-bound.txt`, the per-benchmark table):

| | CoreMark | nsichneu | all 20 |
|---|---|---|---|
| C, best: generated code / window | +1.15 % / +0.97 % | 0.00 % / 0.00 % | +1.97 % / +1.95 % |
| C, realistic: generated code / window | +6.07 % / +5.12 % | +4.72 % / +4.71 % | +6.88 % / +6.81 % |
| NOT C, best: generated code / window | -1.72 % / -1.45 % | -4.72 % / -4.71 % | +0.16 % / +0.16 % |
| NOT C, realistic: generated code / window | +3.21 % / +2.70 % | 0.00 % / 0.00 % | +5.08 % / +5.02 % |

With NOT C, ten benchmarks gain at best (nsichneu 4.71 %, slre 3.20 %) and ten lose (crc32 +4.89 %, st
+5.19 %); realistically, only nsichneu doesn't lose.

## Narrow fields
A narrow field changes no instruction count. Its one possible gain in cycles: a byte `setcc` to a flag's `u32` word
followed by a DWORD read of it (`cmp`, `bt`, `mov`, `xor`) fails store forwarding. "A read that has a partial overlap
with a preceding write has a penalty of approximately 11 clock cycles. The same applies to a read that is larger than
a preceding write" (Agner Fog, The microarchitecture of Intel, AMD, and VIA CPUs, 2026-05-23, §24.17 "Store
forwarding", AMD Zen 4, p. 252; the host is Zen 4).

| | CoreMark | nsichneu | all 20 |
|---|---|---|---|
| pairs in one block (the read 2 to 9 or more instructions after the `setcc`) | 56 117 | 0 | 4 821 509 |
| as a share of the window's host instructions | 0.31 % | 0 | 1.58 % |
| reads of a flag's word first in their block (its `setcc` in an earlier block) | 0 | 0 | 418 741 |
| the window's cycles (its instructions over the bench run's host IPC) | 5 620 397 | 9 708 665 | 145 948 779 |
| upper bound at 11 / 15 cycles a pair | 11.0 % / 15.0 % | 0 | 36.3 % / 49.6 % |

The pairs are mostly `sete [z]`, then `cmp DWORD [z],0` (2.2 M), and `setae` or `setb [c]`, then a `cmp`, `bt`, or
`mov` of C (2.2 M). The bound adds every stall in series. Out-of-order execution overlaps them,
and a stall that feeds only a predicted branch delays no other instruction, so the real effect is lower by an
unknown factor: only `./x bench`'s cycles against an A/A noise floor can measure it. A `BYTE` read of the word would
remove the same stalls without changing a field's type.

## Uncertain
- The packed costs are hand-counted sequences, not emitted code; the rax liveness and the cases come from the host
  code, so a flag counted "in its word" may be in EFLAGS too, where a packed store would cost less.
- A `sahf` load puts all four flags back into EFLAGS, which can save a later store; the bounds don't count it.
- The host IPC comes from one `./x bench` run on a machine that was not quiet (the run's own notes); IPC moves less
  with load than wall time does.
