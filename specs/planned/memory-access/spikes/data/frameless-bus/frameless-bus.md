# The frameless helper and the inlined bench model on the bus (feature 12), measured

This is a measurement only. The branch is `frameless-on-bus` = c2b35af76, the memory-access tip. Each variant was in the
working tree, uncommitted, and the tree is clean again. Nothing is merged. The raw files are in `target/scratch/fb/`.

`./x bench c2b35af76` was run once per variant. Each variant ran alone against c2b35af76:
- F: the frameless helper;
- V1: the inlining study's V1, plus the `#[expect]`s;
- F+V1: both.

## Instructions per access

A cell gives the window's change, then the change per access. The change per access is the window's change divided by
all the benchmark's accesses (P + M). The access counts come from the earlier studies.

| Benchmark | P / M accesses | Window c2b35af76 | F | V1 | F+V1 |
|---|---:|---:|---:|---:|---:|
| `membench-registers` (mix) | 999 968 / 489 328 | 138 684 035 | -11 229 789 (-8.10 %) / -7.54 | -6 726 963 (-4.85 %) / -4.52 | -34 990 095 (-25.23 %) / **-23.49** |
| `poll-short` | 982 600 / 78 201 | 106 941 903 | -5 965 325 (-5.58 %) / -5.62 | -6 378 402 (-5.96 %) / -6.01 | -27 273 134 (-25.50 %) / **-25.71** |
| `poll-long` | 1 008 794 / 1 335 | 105 129 485 | -5 061 946 (-4.81 %) / -5.01 | -6 061 002 (-5.77 %) / -6.00 | -26 258 113 (-24.98 %) / **-25.99** |
| `timebase` | 987 000 / 693 001 | 157 955 818 | -12 903 036 (-8.17 %) / -7.68 | -4 674 002 (-2.96 %) / -2.78 | -36 348 045 (-23.01 %) / **-21.64** |
| `status` | 960 000 / 1 040 001 | 178 953 063 | -16 946 055 (-9.47 %) / -8.47 | -7 214 002 (-4.03 %) / -3.61 | -44 620 064 (-24.93 %) / **-22.31** |
| `items` | 1 026 000 / 4 684 001 | 409 303 791 | -69 070 035 (-16.88 %) / -12.10 | -9 012 002 (-2.20 %) / -1.58 | -109 448 044 (-26.74 %) / **-19.17** |
| `writes` | 1 001 000 / 369 201 | 117 888 389 | -12 077 020 (-10.24 %) / -8.81 | -9 016 802 (-7.65 %) / -6.58 | -34 023 629 (-28.86 %) / **-24.83** |
| `config` | 1 048 800 / 1 955 101 | 231 500 857 | -29 451 929 (-12.72 %) / -9.80 | -8 361 902 (-3.61 %) / -2.78 | -60 209 138 (-26.01 %) / **-20.04** |
| `coremark` | 0 / 807 554 | 58 916 853 | -14 324 262 (-24.31 %) / -17.74 | 0 | -14 324 262 (-24.31 %) / **-17.74** |
| `membench-arrays-dot` | 0 / 215 249 | 34 428 685 | -5 314 621 (-15.44 %) / -24.69 | 0 | -5 314 621 (-15.44 %) / **-24.69** |
| **Sum over 55** | | 4 819 528 217 | -843 927 974 (**-17.51 %**) | -57 445 077 (-1.19 %) | -1 054 393 101 (**-21.88 %**) |

- `generated` is equal on all 55 windows in every variant.
- Rust: F -32.63 %, V1 -2.22 %, F+V1 -40.77 %.
- No window rises in any variant:
  - F: -26.71 % (`membench-system-calls`) to -4.81 % (`poll-long`);
  - V1: no change outside the 8 register benchmarks;
  - F+V1: -28.86 % (`writes`) to -7.04 % (`membench-arrays-biquad`).
- Every window's change is in `fb/tables.md`.
- **F and V1 only pay together on the peripheral accesses.** On the 8 register benchmarks, F alone saves 5 to 12 per
  access and V1 alone 1.6 to 6.6. Together they save 19 to 26. With either one missing, the peripheral arm calls the
  model, so the frame stays.
- **`membench-arrays-dot`: F recovers its loss and more.** It lost +0.90 % in feature 12. With F it is -15.44 % against
  c2b35af76, -24.7 per access. Its window is 29.11 M; 3386e0c41's was 34.12 M.
  - The split reads go through the cold `read_unaligned`, then `split_read`.
  - `split_read` grew from 706 to 1 804 bytes: with no bus rare call left, the arms inline in it for each transfer.
- **`membench-code` falls less than `membench-system`** under F: -13.43 % against -23.54 %, on the same programs. This is
  an inference, not measured: the code runs in SRAM, so that 16 MB's mark flag is set. Every data write to SRAM then
  takes the cold `write_rare` (point 4 below), which repeats the access from the start.

## What made the frame go

All four changes are needed. Each was removed alone from F+V1 (`fb/disasm-ab-*.txt`), and each brought the frame back.

1. **The helper's rare paths are tail calls with its own signature** (sim-engine `native.rs`):
   - `read` and `write` answer only `Alignment::Aligned`;
   - a split or a refusal goes to the new `#[cold] #[inline(never)] unsafe extern "C" fn read_unaligned` /
     `write_rare<I, C, FORM>`, with the helper's 5 arguments, by a `jmp`;
   - `write_rare` also takes the write over a mark. It runs today's full path: `I::align`, `split_read` /
     `split_write`, `code::write`, `faulted`.
   - `faulted` stays a call on the fault branch. LLVM shrink-wraps it there (`push rax; call; movabs; add rsp; ret`), so
     the hot path pays nothing for it. A `black_box` on its return makes it a `jmp`, but it isn't needed (`ab-nobb`).
2. **`unaligned` in sim-isa-armv8m `memory_map.rs` is `#[inline]`** instead of `#[cold] #[inline(never)]`, as in the
   earlier study. Out of line, the call stays in the aligned path as dead code, since its loop may not return. It keeps
   4 to 5 pushes on every form but the byte forms (`ab-unaligned`). `Translate::align` is unchanged.
3. **The bus's own rare call is compiled out for a chip with no 16 MB of several windows.** This is in sim
   `memory.rs` and is private to the bus.
   - A new constant of the description, `Several::<C>::ANY`, says whether a slot can be `SEVERAL`: two windows with a
     part in one 16 MB, or 254 or more targets.
   - Where it is false, `Bus::read` and `::write` answer a slot that no arm took as `Err(BusFault)` inline, which is
     what `read_rare` gives for `Region::None`.
   - Where it is true, the cold `read_rare` / `write_rare` is called as today.
   - Without this change (`ab-several`), the `read_rare` call returns into the helper, and its `Result` merges with the
     arms'. Context and address then live in callee-saved registers on every path: 3 pushes on all 10 forms.
   - Things that don't work:
     - Making `read_rare` `extern "C"`, so that it can't unwind and needs no abort pad, lets LLVM shrink-wrap the byte
       and halfword reads only (`x3`). It doesn't for word reads, whose jump tables merge into the same return, nor for
       writes.
     - No helper-side change can do it: the bus's cold call is inside the inlined `Bus::read`, and its `Result` has to
       come back to the helper.
4. **The write's marks test on the hot path is the 16 MB flag alone** (`Code::near`, new, `pub(crate)` in sim-engine
   `code.rs`). With the flag set, `write` tail-calls `write_rare`, which runs the full `covers` and the core's write.
   - With `covers` (bits test) inline (`ab-covers`), every write form keeps 3 pushes: register pressure (5 arguments
     live to the tail call, plus area index, base, bits pointer, and the shift in `cl`) and the `areas[...]` bounds
     check's `panic_bounds_check` call.
   - Avoiding the bounds check with `get` still leaves 2 pushes (`x5`).

**Interfaces touched: none.**
- `Bus`'s public items are unchanged, and no method was added, engine-only or other.
- `Several` and `shares_16mb` are private to `sim::memory`.
- `Code::near` and the two cold helpers are `pub(crate)` or private in sim-engine.
- `unaligned` is private to the ISA.

The limit: a chip whose description has a 16 MB of several windows (the U585's peripherals at 0x4000_0000 likely do)
gets `read_rare` back on the path. For it the bisection is not rare: every peripheral access in that 16 MB takes it.
Removing the frame there needs one of two things:
- the bisection's dispatch inline in `Bus::read` (by index into the arms), which is still not an interface change;
- or a bus interface that hands the miss to the caller before anything is done, the earlier study's `read_routed`, which
  is the engine-only kind bus.md rules out.

The reason: as long as `Bus::read` returns a `Result` from a call into the helper, the helper's fault path needs the
context and the address after that call.

## The disassembly: no push and no `sub rsp` on the aligned hot paths

From `fb/frames.sh` on `disasm-{f,fv1}{,-profile}.txt`:

| Runner / variant | `read::<0,2,3>` | `read::<6,7>` | `write::<1,4,5>` | `write::<8,9>` |
|---|---|---|---|---|
| CPU-only (`profile`), F = F+V1 | no push | no push | no push | no push |
| bench machine, F+V1 | no push | no push | no push | no push |
| bench machine, F alone | no push | **3 pushes at the entry, every path** | no push | 3 pushes, **shrink-wrapped onto the peripheral arm only** |
| c2b35af76 (base) | 5 pushes + `sub $0x70,rsp` | same | same | same |
| V1 alone | 3 to 5 pushes | 5 | 3 to 6 | 6 |

The only stack use left is the fault branch's `push rax` around the `faulted` call.

**F without V1 on the peripheral accesses.** The non-inlined model brings the frame back:
- on the word reads, at the entry of every path, RAM and flash included: `push r14; push rbx; push rax`. The model's
  `Result` merges with the RAM arms' return.
- on the word writes, on the peripheral arm only, shrink-wrapped.

So a chip whose model is not inlined pays the frame on its read helper's every path. CoreMark's CPU-only helpers have
no model and are frameless with F alone.

**What is left on the hot path** (F+V1):
- **CPU-only SRAM word read, 19 instructions:** alignment `test; jne` 2, chip pointer 1, slot 3, route `cmp; je` 2, the
  window and slice-length checks 8, load 2, `ret` 1. The frameless study had 19; c2b35af76 has 36 or more.
- **SRAM word write, 21 instructions:** alignment 2, chip 1, slot and flag `mov; shr; cmpb; jne` 4, route 3, window and
  slice 7, store 2, `xor eax; ret` 2. The earlier study's `push rbx`/`pop rbx` and the value move are gone.
- **Peripheral read:** the helper part has the shape of the earlier study's 13: alignment 2, chip 1, route 5, window 3,
  `mov eax,edi; ret` 2.
- Still there:
  - `mov eax,edi` before `ret` on each read (1);
  - the slice-length test after the window (bounds.md check 7, kept on purpose);
  - the flag test on every write (2);
  - the site's 12 saves in the generated code.
- **Writes into a 16 MB with marked code** (code in RAM) now pay a `jmp` and a redone access in `write_rare`. This is
  likely `membench-code`'s smaller gain. It could be recovered with a non-cold variant that runs the bits test and then
  `Bus::write`; that is not measured.

## Sizes, bytes (release)

| Function | c2b35af76 | F | V1 | F+V1 |
|---|---:|---:|---:|---:|
| bench `read::<0>` / `<2>`,`<3>` / `<6>`,`<7>` | 218 / 417, 420 / 437, 440 | 118 / 145, 146 / 224, 223 | 218 / 417, 420 / 1 135, 1 138 | 115 / 146, 146 / 823, 823 |
| bench `write::<1>` / `<4>`,`<5>` / `<8>`,`<9>` | 406 / 663, 666 / 701, 704 | 129 / 149, 149 / 230, 230 | 406 / 663, 666 / 1 294, 1 297 | 129 / 149, 149 / 833, 833 |
| bench `read_unaligned::<2,3,6,7>` (new, cold) | - | 336, 158, 461, 226 | - | 336, 158, 1 209, 874 |
| bench `write_rare::<1,4,5,8,9>` (new, cold) | - | 297, 574, 366, 702, 402 | - | 297, 574, 366, 1 302, 925 |
| bench `split_read` / `split_write` | 706 / 814 | 1 290 / 780 | 1 503 / 1 610 | 1 804 / 1 566 |
| `Bus::read_rare` / `write_rare` | 399 / 245 | gone (compiled out) | 284 / 245 | gone |
| `unaligned` | 275 | inlined | 275 | inlined |
| bench `.text` | 591 725 | 588 733 (-2 992) | 594 701 (+2 976) | 596 893 (+5 168) |
| CPU-only word read / word write | 399 / 641 | 141 / 148 | = base | 141 / 148 |
| CPU-only `.text` | 590 877 | 588 669 (-2 208) | 590 877 | 588 669 |

## Check

`./x check` on F+V1 passes (`fb/check-fv1.log`): fmt, clippy, and nextest of `.` and of `hardware/fw`, 142 s.
- V1's four `#[inline(always)]` carry `#[expect(clippy::inline_always, reason = …)]`. The reason names the measurement:
  without the model inlined, the helper calls it and keeps its frame; `#[inline]` isn't taken.
- `./x gate` and memcheck were not run.

## Patches (`fb/`)
- `patch-fv1.diff`: F+V1, as checked and benched.
- `patch-f.diff`: F, the files `crates/sim`, `sim-engine`, and `sim-isa-armv8m`.
- `patch-v1.diff`: V1 with the `#[expect]`s, `sim-model-bench`.
- Experiments:
  - `patch-f1.diff`: the first cut, tail calls and `unaligned` only;
  - `patch-bus-externc.diff`: `read_rare` as `extern "C"`;
  - `patch-counter-inline.diff`, `patch-v1-counter.diff`, `patch-fv1-step1.diff`.

## Files and method
- The `./x bench` outputs: `bench-{f,v1,fv1}.txt`. The base is `numbers-base.toml`, c2b35af76's `bench/numbers.toml`.
- The tables: `tables.md`, from `uv run --no-project python -I tables.py numbers-base.toml F=… V1=… F+V1=…`.
- The runners are in `bin/`, the helpers' listings in `disasm-*.txt`, and the sizes in `sizes-*.txt` (`build.sh NAME`).
  `frames.sh LISTING` gives each form's first instruction, its pushes, and its calls.
- The steps:
  - `f1`: tail calls only;
  - `fv1`: plus V1;
  - `x1`: counter read inlined, which shows `read_rare` alone keeps the frame;
  - `x2`: `faulted` as a `jmp`;
  - `x3`: `read_rare` `extern "C"`;
  - `x4`: `x3` without V1;
  - `x5`: `Several` and `covers` without the bounds check;
  - `x6`: `near`;
  - `fv1b`, `fv1c`: final, `fv1c` = `fv1`;
  - `ab-*`: the ablations.
- Not done: callgrind per class. The per-access figure is over all accesses, not split into P and M.
