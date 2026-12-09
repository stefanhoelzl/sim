# Where an access's host instructions go at df1c8ae8a, and what a fast path could remove

Measurement only, on branch `fastpath-profile` = df1c8ae8a (memory-access, features 1 to 15). Release, fat LTO, as
`./x bench` builds it, with line tables (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`); the line-table windows equal
`bench/numbers.toml` exactly on all 32 runs. Deterministic callgrind counts, no wall time. Nothing designed, nothing
merged. Estimates are marked **(est.)**. Raw data in `target/scratch/fp/` ("Files").

## Tables

### 1. RAM and flash accesses, host instructions per access

Site = the generated call site; Call = the 4 argument moves, `movabs`/`call`, and the fault test `bt`/`jb` (2 + 2 + 2
+ 2); Code test = `cmp byte [rsp+N],0; jne` after a store instruction. Helper parts by inline chain: Align = the
core's alignment test; Entry = the bus pointer from the context; Route = the tree's compares; Window =
`Window::offset`'s `lea`/`cmp`/`ja`; Target = RAM's or flash's code built in (index, the slice's length test, the
bytes' pointer, the load or store); Code = the write's test of the target's translated range (`sub`/`cmp`/`jb`); Return
= the `Result` merge and `ret`; Cold = `read_unaligned`, `write_cold`, `split_*` (the unaligned accesses). Instant is
0.00 everywhere (RAM and flash never ask for it). Rest = the window's instructions outside the accesses.

| Benchmark | Machine | Accesses | Reads, % | Saves | Call | Moves, flags, stage | Code test | **Site** | Align | Entry | Route | Window | Target | Code | Return | Cold | **Helper** | **Access** | Rest, % of window |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | CPU-only | 807 554 | 77 | 12.00 | 8.00 | 0.83 | 0.38 | **21.21** | 1.74 | 0.87 | 2.00 | 3.00 | 6.64 | 0.70 | 1.36 | 0.00 | **16.32** | **37.52** | 28.3 |
| `embench-statemate` | CPU-only | 954 517 | 36 | 12.00 | 8.00 | 1.49 | 1.25 | **22.73** | 0.42 | 0.74 | 2.00 | 3.00 | 5.57 | 1.93 | 1.90 | 0.00 | **15.56** | **38.29** | 10.3 |
| `membench-arrays-dot` | CPU-only | 215 249 | 91 | 12.00 | 8.00 | 0.39 | 0.14 | **20.53** | 1.75 | 0.74 | 1.68 | 2.52 | 5.68 | 0.25 | 1.34 | 24.32 | **38.30** | **58.83** | 55.0 |
| `membench-system` | CPU-only | 3 129 581 | 62 | 12.00 | 8.00 | 1.14 | 0.50 | **21.65** | 1.53 | 0.86 | 2.00 | 3.00 | 6.39 | 1.13 | 1.52 | 0.10 | **16.52** | **38.17** | 25.8 |
| `membench-code` | CPU-only | 3 129 581 | 62 | 12.00 | 8.00 | 1.14 | 0.50 | **21.65** | 1.53 | 0.86 | 2.00 | 3.00 | 6.39 | 1.13 | 1.52 | 0.10 | **16.52** | **38.17** | 25.8 |
| `membench-arrays` | CPU-only | 5 137 963 | 70 | 12.00 | 8.00 | 0.78 | 0.55 | **21.33** | 1.75 | 0.89 | 1.94 | 2.91 | 6.37 | 0.91 | 1.42 | 4.51 | **20.69** | **42.02** | 51.3 |
| `embench-nsichneu` | CPU-only | 1 229 786 | 100 | 12.00 | 8.00 | 0.01 | 0.01 | **20.01** | 2.00 | 1.00 | 2.00 | 3.00 | 7.00 | 0.01 | 1.00 | 0.00 | **16.01** | **36.02** | 18.2 |
| `embench-matmult-int` | CPU-only | 1 418 147 | 62 | 12.00 | 8.00 | 0.78 | 0.75 | **21.53** | 1.58 | 0.90 | 2.00 | 3.00 | 6.42 | 1.13 | 1.48 | 0.00 | **16.51** | **38.04** | 17.6 |
| `membench-registers` (RAM, flash) | bench | 489 328 | 69 | 12.00 | 8.00 | 0.94 | 0.42 | **21.36** | 1.69 | 0.77 | 11.78 | 3.00 | 6.11 | 0.93 | 4.11 | 0.00 | **28.40** | **49.76** | 22.4 |
| `membench-registers-items` (RAM, flash) | bench | 4 684 001 | 72 | 12.00 | 8.00 | 0.63 | 0.56 | **21.18** | 1.34 | 0.45 | 12.38 | 3.00 | 5.78 | 0.85 | 4.98 | 0.00 | **28.77** | **49.96** | 15.5 |
| `membench-registers-config` (RAM, flash) | bench | 1 955 101 | 77 | 12.00 | 8.00 | 0.94 | 0.06 | **21.00** | 1.50 | 0.75 | 11.79 | 3.00 | 6.27 | 0.69 | 4.80 | 0.00 | **28.82** | **49.82** | 16.2 |

The other 15 Embench kernels lie in the same band: 35.1 (`qrduino`) to 40.0 (`aha-mont64`) per access, site 20.0 to
22.4, helper 14.5 to 17.6 (`target/scratch/fp/gap2.md`). `membench-code` equals `membench-system` per access: the
range test costs the same whether RAM holds code or not, and no write hit translated code in the window.

### 2. Bench-peripheral accesses (the realistic 53-target bench machine), per access

Target here is the bench model, built into the helper (feature 15): the block's count (tick), the register's
`match` (a jump table for flag, counter, FIFO; compares for the port), and the register's logic.

| Benchmark | Accesses | Reads, % | Saves | Call | Moves, flags | Code test | **Site** | Align | Entry | Route | Window | Target (model) | Return | **Helper** | **Access** | Rest, % of window |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `membench-registers` | 999 968 | 87 | 12.00 | 8.00 | 0.27 | 0.27 | **20.54** | 2.00 | 1.00 | 8.50 | 3.01 | 19.30 | 4.75 | **38.56** | **59.10** | 22.4 |
| `membench-registers-poll-short` | 982 600 | 91 | 12.00 | 8.00 | 0.17 | 0.17 | **20.35** | 2.00 | 1.00 | 8.06 | 3.00 | 20.25 | 4.74 | **39.05** | **59.39** | 22.7 |
| `membench-registers-poll-long` | 1 008 794 | 100 | 12.00 | 8.00 | 0.00 | 0.00 | **20.01** | 2.00 | 1.00 | 8.00 | 3.00 | 20.99 | 5.00 | **39.98** | **59.99** | 24.2 |
| `membench-registers-timebase` | 987 000 | 100 | 12.00 | 8.00 | 0.01 | 0.01 | **20.01** | 2.00 | 1.00 | 10.00 | 3.00 | 16.05 | 4.99 | **37.04** | **57.05** | 28.7 |
| `membench-registers-status` | 960 000 | 83 | 12.00 | 8.00 | 0.33 | 0.33 | **20.67** | 2.00 | 1.00 | 8.00 | 3.00 | 20.37 | 4.50 | **38.87** | **59.54** | 22.0 |
| `membench-registers-items` | 1 026 000 | 75 | 12.00 | 8.00 | 0.50 | 0.50 | **21.01** | 2.00 | 1.00 | 10.00 | 3.00 | 12.99 | 4.25 | **33.24** | **54.25** | 15.5 |
| `membench-registers-writes` | 1 001 000 | 0 | 12.00 | 8.00 | 1.99 | 1.99 | **23.99** | 2.00 | 1.00 | 10.01 | 3.01 | 11.98 | 2.01 | **30.00** | **53.99** | 12.5 |
| `membench-registers-config` | 1 048 800 | 37 | 12.00 | 8.00 | 1.26 | 1.26 | **22.52** | 2.00 | 1.00 | 10.74 | 3.17 | 10.26 | 3.11 | **30.28** | **52.80** | 16.2 |

Against the earlier profiles: a CoreMark access 104.7 (report 2, feature 8) → 60.4 (feature 11) → **37.5**; a
peripheral access on the mix 115.9 → 86.1 → **59.1**. The call site didn't change (20 to 24); the helper went from 84
to 16 for RAM and flash. **The call site is now the larger part: 21 of CoreMark's 37.5.**

### 3. The gap to main, per benchmark

Main's window from main's `bench/numbers.toml` (the 20; ELF hashes equal) and, for the three membench rows, from
`measurement/numbers-main.toml` (report 2's count of main's translator). Accesses are the tip's (equal to report 2's).
"Generated" and "Rust" split the gap by where the instructions run: the generated rise is the call site plus its code
test less main's inline path, the Rust rise is the helper (main's Rust outside the accesses equals the tip's to
within 0.4 per access). Main's path = report 2's main inline path plus its flash path, per access (moves and flags
included). 2 % per access = 0.02 × main's window / accesses. Slack = what an access may cost above main's path for the
window to stay within 2 %, with today's code outside the accesses.

| Benchmark | Accesses | Main's window | Tip's window | Rise | Gap per access | of it call site | of it helper | Tip: site + code test | Tip: helper | Main's path | 2 % per access | Slack |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 807 554 | 16 926 436 | 42 253 617 | +149.6 % | 31.36 | 15.37 | 16.00 | 21.10 | 16.32 | 5.73 | 0.42 | 0.74 |
| `embench-aha-mont64` | 90 559 | 10 890 659 | 13 865 684 | +27.3 % | 32.85 | 15.31 | 17.54 | 21.83 | 17.58 | 6.50 | 2.41 | 2.46 |
| `embench-crc32` | 870 754 | 16 393 439 | 42 342 186 | +158.3 % | 29.80 | 13.20 | 16.60 | 21.00 | 16.60 | 7.80 | 0.38 | 0.38 |
| `embench-cubic` | 424 424 | 17 635 359 | 30 692 780 | +74.0 % | 30.77 | 13.44 | 17.32 | 21.24 | 17.33 | 7.79 | 0.83 | 0.84 |
| `embench-edn` | 1 123 627 | 17 967 543 | 53 430 492 | +197.4 % | 31.56 | 15.49 | 16.07 | 20.92 | 16.07 | 5.44 | 0.32 | 0.32 |
| `embench-huffbench` | 672 377 | 12 527 591 | 33 886 053 | +170.5 % | 31.77 | 16.05 | 15.71 | 21.69 | 15.72 | 5.64 | 0.37 | 0.38 |
| `embench-matmult-int` | 1 418 147 | 19 169 671 | 65 446 527 | +241.4 % | 32.63 | 16.13 | 16.50 | 21.53 | 16.51 | 5.40 | 0.27 | 0.28 |
| `embench-minver` | 477 880 | 15 797 655 | 31 042 389 | +96.5 % | 31.90 | 15.27 | 16.63 | 21.67 | 16.64 | 6.38 | 0.66 | 0.69 |
| `embench-nbody` | 232 379 | 11 172 335 | 18 336 314 | +64.1 % | 30.83 | 13.56 | 17.27 | 21.15 | 17.27 | 7.58 | 0.96 | 0.97 |
| `embench-nettle-aes` | 950 453 | 15 645 777 | 42 997 997 | +174.8 % | 28.78 | 12.71 | 16.07 | 20.35 | 16.07 | 7.64 | 0.33 | 0.33 |
| `embench-nettle-sha256` | 668 815 | 11 421 311 | 32 520 424 | +184.7 % | 31.55 | 15.26 | 16.29 | 21.44 | 16.29 | 6.19 | 0.34 | 0.34 |
| `embench-nsichneu` | 1 229 786 | 16 034 753 | 54 176 488 | +237.9 % | 31.01 | 15.01 | 16.01 | 20.02 | 16.01 | 5.01 | 0.26 | 0.26 |
| `embench-picojpeg` | 1 027 452 | 16 853 518 | 49 746 728 | +195.2 % | 32.01 | 15.75 | 16.26 | 22.05 | 16.27 | 6.30 | 0.33 | 0.33 |
| `embench-qrduino` | 696 984 | 13 659 669 | 34 185 325 | +150.3 % | 29.45 | 14.96 | 14.49 | 20.54 | 14.49 | 5.58 | 0.39 | 0.39 |
| `embench-sglib-combined` | 937 739 | 14 591 442 | 44 332 677 | +203.8 % | 31.72 | 15.15 | 16.57 | 21.18 | 16.57 | 6.01 | 0.31 | 0.33 |
| `embench-slre` | 738 449 | 14 345 018 | 37 031 012 | +158.1 % | 30.72 | 14.14 | 16.58 | 21.17 | 16.59 | 7.03 | 0.39 | 0.39 |
| `embench-st` | 256 164 | 14 565 702 | 22 500 628 | +54.5 % | 30.98 | 13.64 | 17.33 | 21.21 | 17.35 | 7.57 | 1.14 | 1.15 |
| `embench-statemate` | 954 517 | 9 921 015 | 40 736 804 | +310.6 % | 32.28 | 16.73 | 15.55 | 22.69 | 15.56 | 5.96 | 0.21 | 0.21 |
| `embench-ud` | 768 584 | 15 193 670 | 40 140 897 | +164.2 % | 32.46 | 15.44 | 17.02 | 21.34 | 17.02 | 5.90 | 0.40 | 0.40 |
| `embench-wikisort` | 489 064 | 10 627 819 | 25 998 355 | +144.6 % | 31.43 | 14.62 | 16.81 | 21.69 | 16.81 | 7.06 | 0.43 | 0.44 |
| `membench-system` | 3 129 581 | 65 397 578 | 161 021 069 | +146.2 % | 30.55 | 14.77 | 15.78 | 21.30 | 16.52 | 6.54 | 0.42 | 1.15 |
| `membench-arrays` | 5 137 963 | 261 349 489 | 443 469 633 | +69.7 % | 35.45 | 15.17 | 20.28 | 21.23 | 20.69 | 6.06 | 1.02 | 1.42 |
| `membench-arrays-dot` | 215 249 | 17 278 114 | 28 123 125 | +62.8 % | 50.38 | 13.72 | 36.66 | 20.47 | 38.30 | 6.75 | 1.61 | 3.24 |

- **The 20 together:** 755.7 M against main's 291.3 M, **+159.4 %** (`aha-mont64` +27.3 % to `statemate` +310.6 %).
- **Per access over the 20** (weighted by accesses): gap **31.30** = call site **15.03** + helper **16.27**. The tip's
  access is 37.5 (site 20.74, code test 0.50, helper 16.29) against main's inline path **6.20** (report 2's 5.78 over
  the 38, here with the flash path); report 2's 15.0 of the call site is unchanged to the second decimal.
- **The slack** is 0.21 (`statemate`) to 2.46 (`aha-mont64`) instructions per access above main's path, under 0.5 on
  14 of the 20. The other membench benchmarks are far below their baselines (`membench-code` 161.0 M against
  741e5e2e3's 956.5 M; `membench-registers-poll-short` 80.6 M against feature 13 step 1's 240.0 M), so the 20 and
  main's three membench rows decide the 2 %.

### 4. Candidates, estimated window rise against main (%), the larger 2 % bound

All **(est.)**: the window = the tip's instructions outside the accesses (stage included) + accesses × the candidate's
cost per access. "Inside" counts rises ≤ 2.0 %.

| Candidate | Cost per served access | Inside, of the 20 | Inside, of the 23 | Worst |
|---|---|---:|---:|---|
| (a) inline RAM/flash path at main's shape, helper as slow path | main's path (5.0 to 7.8), no code test | **20** | **23** | `nsichneu`, `edn`, `sha256` +0.0 |
| (a) + 1 per access | main's + 1 | 2 | 5 | `statemate` +9.6 |
| (a) + 2 per access | main's + 2 | 1 | 2 | `statemate` +19.2 |
| (a) + 1 per write only (a range test that costs one more than main's compare) | main's, writes + 1 | 14 | 17 | `statemate` +6.2 |
| (a) + 3 per write only (`sub`/`cmp`/`jb` of the range on the inline path) | main's, writes + 3 | 4 | 7 | `statemate` +18.5 |
| (b) every call-site save gone, the call kept | today's − 12 | 0 | 0 | `statemate` +195 (best `aha-mont64` +17) |
| (b) + every (c) item that keeps the call (−5 more) | today's − 17 | 0 | 0 | `statemate` +147 (best `aha-mont64` +13) |

Per benchmark at (a) + k per access (k = 0 to 4) and per write (k = 1 to 3): `target/scratch/fp/gap2.md`.

## The annotated accesses

Counts from the CoreMark run and the `poll-short` run; the plain build's instruction stream is the same (the windows
equal `numbers.toml`).

### A RAM word read: CoreMark, `LDR` from SRAM, 36 instructions (site 20, helper 16)

| # | Instructions | Part | Note |
|---:|---|---|---|
| 6 | `push rsi`, `rdi`, `r8`, `r9`, `r10`, `r11` | site saves | guest r0 to r5, mapped to the caller-saved host registers, every one, live or not |
| 4 | `mov esi,eax`; `mov edx,0x9`; `lea rdi,[rsp+0x30]`; `mov r8,r15` | site call | address, access word, context, budget; the word and budget feed only the instant, which RAM never asks for |
| 2 | `movabs rax,read::<…,6>`; `call rax` | site call | |
| 6 | `pop r11` … `pop rsi` | site saves | |
| 2 | `bt rax,0x20`; `jb` | site call | the fault bit |
| 2 | `test sil,0x3`; `jne read_unaligned` | align | the core's rule; LDR may be unaligned in Normal memory, so an unaligned one leaves for the split |
| 1 | `mov rax,[rdi+0x30]` | entry | the bus from the context's `space` |
| 2 | `cmp esi,0x20000000`; `jae` | route | the tree of two windows: one compare |
| 3 | `lea ecx,[rsi-0x20000000]`; `cmp ecx,0xbfffc`; `ja` | window | `Window::offset`, last byte inside |
| 5 | `mov ecx,ecx`; `lea r8,[rcx+4]`; `mov edx,0x20`; `cmp r8,[rax+0x28]`; `ja` | target | RAM's `load`: the slice's length test repeats the window's |
| 2 | `mov rax,[rax+rdx]`; `mov eax,[rax+rcx]` | target | the `Vec`'s pointer, then the access |
| 1 | `ret` | return | |

Main's same access is 5: `lea ecx,[rax-base]`; `cmp ecx,len-4`; `ja cold`; `mov rdx,[rsp+N]`; `mov eax,[rdx+rcx]`.
The helper's own window, pointer load, and access are those 5; the other 31 are the call (20) and the helper's
alignment, entry, route, repeated bounds test, and return (11).

### A RAM word write: CoreMark, `STR` to SRAM, 44 instructions (site 20, its moves 3, code test 2, helper 19)

| # | Instructions | Part | Note |
|---:|---|---|---|
| 3 | `mov eax,r10d`; `mov edx,esi`; `mov ecx,edx` | site moves | address to eax, value to ecx (main has the first two) |
| 6 + 4 + 2 + 6 + 2 | saves, arguments (`mov edx,0x7`), `movabs`/`call write::<…,8>`, pops, `bt`/`jb` | site | as the read |
| 2 | `test sil,0x3`; `jne write_cold` | align | |
| 1 | `mov rax,[rdi+0x30]` | entry | |
| 2 | `cmp esi,0x20000000`; `jae` | route | |
| 3 | `lea edx,[rsi-0x20000000]`; `cmp edx,0xbfffc`; `ja` | window | |
| 4 | `mov edx,edx`; `lea r8,[rdx+4]`; `cmp r8,[rax+0x28]`; `ja` | target | the repeated length test |
| 2 | `mov r8,[rax+0x20]`; `mov [r8+rdx],ecx` | target | the store |
| 3 | `sub esi,[rax-0x10a8]`; `cmp esi,[rax-0x10a4]`; `jb wiped` | code | feature 14: the RAM's translated range, `Range::holds`; a hit tail-calls `wiped` |
| 2 | `xor eax,eax`; `ret` | return | |
| 2 | `cmp byte [rsp+0x54],0`; `jne` | site code test | after the store instruction: did a store of it change code |

Main's: the two moves, then `lea`, `cmp`, `ja`, `mov rax,[rsp+N]`, `mov [rax+rcx],edx`: 7, with no code tracking (main
had no code in RAM).

### A peripheral read: `poll-short`, `BenchFlag.STATUS` while pending (843 200 of 870 400 reads), 60 instructions (site 20, helper 40)

| # | Instructions | Part | Note |
|---:|---|---|---|
| 1 | `lea eax,[rdi+0xc]` | (the instruction's address) | `BFLAG->STATUS`, a constant offset from a base register |
| 20 | 6 pushes, 4 arguments (`mov edx,0x6`), `movabs`/`call read::<BenchMachine,6>`, 6 pops, `bt`/`jb` | site | |
| 2 | `test sil,0x3`; `jne` | align | |
| 1 | `mov r8,[rdi+0x30]` | entry | |
| 2 | `cmp esi,0x40013800`; `jae` | route | the root of the 53-window tree |
| 1 | `mov ecx,0x1` | return | `Err` preset for the merge |
| 6 | `cmp esi,0x40033000`; `jae`; `cmp esi,0x40402000`; `jae`; `cmp esi,0x40401000`; `jb` | route | three more levels to `BenchFlag`'s leaf |
| 3 | `lea eax,[rsi-0x40401000]`; `cmp eax,0xffc`; `ja` | window | |
| 2 | `mov edx,esi`; `and edx,0xffc` | target | the register's offset |
| 4 | `mov rax,[r8+0x70]`; `lea rcx,[rax+1]`; `mov [r8+0x70],rcx`; `xor ecx,ecx` | target | the tick (the bench time is the access count) and `Ok` |
| 6 | `cmp edx,0x10`; `ja`; `lea r9,[rip+…]`; `movsxd rdx,[r9+rdx*4]`; `add rdx,r9`; `jmp rdx` | target | `match register`, a jump table |
| 5 | `mov edx,[r8+0x30]`; `cmp edx,1`; `jne`; `cmp rax,[r8+0x38]`; `jb` | target | `settle`: pending, not yet due |
| 4 | `test dl,dl`; `jne`; `xor r9d,r9d`; `jmp` | target | the value 0 |
| 4 | `cmp ecx,1`; `je`; `mov eax,r9d`; `ret` | return | the `Result` re-tested at the merge |
| 1 | `mov r8d,eax` | (the guest register write) | |

The block decode (`offset & !0xFFF` through a jump table, 9 at feature 11) is gone: the tree's leaf is the block.
Model work is 21 (offset 2, tick and `Ok` 4, match 6, logic 9), route 8, alignment, entry, window, and return 11.

## The candidates

### (a) An inline RAM/flash fast path in generated code, the helper as the slow path

**What it removes (est.):** today's 37.5 (CoreMark) or 38.3 (`statemate`) per access goes to main's 5.7 to 6.0: about
**31 to 33 per served access** (the 20.7 call site, the 0.4 to 1.25 code test, the 16 helper, less main's path), and
on `membench-arrays-dot` the split accesses' 24 cold instructions as well. On the realistic bench machine a RAM or
flash access goes from about 50 to about 6 (**-44**, the 12 of the route included), and a peripheral access pays the
inline checks it misses before the call (**+3 to +6** per access (est.): SRAM's `lea`/`cmp`/`ja` inline, flash's in
the cold code as main's).

**Can it reach 2 %:** yes, all 20 and all three membench rows at **exactly main's shape** (table 4: +0.0 at worst,
`membench-system` -3.5 %, `arrays-dot` -2.0 %). It has no slack to spend: one more instruction per served access leaves
2 of the 20, one more per served write leaves 14. So each of the following has to cost nothing on the served path:

1. **The host bytes.** A target that grants its bytes: the window and a pointer, generic (the translator learns windows
   and an offset in the context, no kind of target). `Ram` and `Flash` hold a `Vec<u8>`; `Target` (a crate interface)
   or `MemoryMapped` (the public API) needs a way to say so; no `unsafe` in `sim`, so the engine (or the generated
   code) holds the pointer. That is the human's decision (public API, rule 4).
2. **The base in the context at `[rsp+N]`,** written at each entry from the state, as main's: the `Vec` doesn't move
   inside a run; `state_mut`, `bus_mut`, and a clone happen outside one, so the next entry reads the new pointer.
3. **The windows as immediates,** from `C::TARGETS` at translation: SRAM inline, flash in the cold code (main's order,
   which report 2's "main's path" prices; flash first would favour `crc32` and `nettle-aes`, 60 % flash).
4. **Unaligned accesses served inline** by the last-byte check, as main's: word and halfword LDR/STR to Normal memory
   may be unaligned, all pieces share one instant, and a range that holds the last byte holds every piece. The forms
   with `Align::Natural` keep main's `test`/`jnz`. No inline window holds Device memory, so a refused unaligned access
   still reaches the helper. Without it `membench-arrays-dot` stays at about +64 % (report 2).
5. **Code tracking (feature 14) at zero cost per served write.** The helper's rule is: an accepted write into the
   target's translated range sets `changed` (`wiped`). Inline, a served write must not touch that range. Shape with no
   extra instruction: the write's window keeps RAM's base as an immediate and takes its limit from a context word, `cmp
   ecx,[rsp+L]` in place of main's `cmp ecx,imm` (one word per width, or the last byte's offset in `ecx`); the limit is
   RAM's size while RAM holds no translated range (every one of the 20, whose code is in flash), else the range's low
   end (`Range.lo`, a word), so a write at or above it misses and the helper answers it, `wiped` included. It is
   written at each entry from `Code`, whose ranges change only at translation (outside the code) and in `wiped`
   (which leaves the block). Flash ignores writes, so no write window holds flash. The cost of a range test instead
   (`sub`/`cmp`/`jb`, 3 per write): 4 of the 20 inside (`statemate` +18.5 %). `membench-code`, whose code is in RAM,
   would take the helper for its writes at or above its code, and has the room (161 M against 956 M).
6. **The code test after a store instruction** goes to the slow path: a served store can't change code, so the `cmp
   byte`/`jne` (0.15 to 1.25 per access, 9 of report 2's 38 decided by it alone) runs only after a store that took the
   helper, which needs a cold continuation of the instruction (LDM/STM's other words first; code size, not
   instructions).
7. **The realistic bench machine's tree** stays the slow path, unchanged; the inline checks are immediates of the
   granted windows, so the 53 windows and the 12-instruction route cost an inline access nothing. A chip of several
   RAM windows (the U585's SRAM1 to SRAM4) gets one inline window per site (main's choice: the largest), the rest
   through the helper, or one compare more per window it adds, which the slack doesn't allow.
8. **Exactness and faults:** a served access can't fault (its window holds the last byte); a miss calls the helper
   with the flags and ITSTATE stored before it (0.02 per access, as main's), so the fault and its state are the
   path's. The helper stays the oracle: with the inline path off, the observations are the same.

### (b) Fewer call-site saves (liveness)

**What it removes (est.):** at most the 12 pushes and pops per access, so a RAM access goes from 37.5 to 25.5 at best.

**The exactness problem:** at a faulting access every mapped guest register is live. The fault exit
(`Cold::Fault`, then the exit stub) writes all ten mapped registers to the state, and the exception's entry stacks
r0 to r3, r12, and lr and hands every register to the handler; a register dead for the code after the access is still
observed at the fault. The helper is `extern "C"`: Rust may clobber rsi, rdi, r8 to r11 (guest r0 to r5) on any path,
so liveness can't drop a push unless the helper is known not to touch the register on every path, the fault's
included, which Rust doesn't promise. Today's helpers do clobber rsi, rdi, r8 (the arguments), r9 on the bench machine,
and r8 and rdx in the target code. The register map leaves no free callee-saved host register (rbx, rbp, r12, r13 hold
guest r6, r7, sp, lr; r14 the state; r15 the budget), so moving r0 to r5 out of the way isn't free either. A helper
behind a hand-written stub with its own convention could keep them, but that is a call by other means.

**Can it reach 2 %:** no. Even with every save gone the call stays: 8 fixed instructions, already above main's whole
path, plus the helper's 16. Table 4: +17 % (`aha-mont64`) to +195 % (`statemate`); with the (c) items below as well,
+13 % to +147 %.

### (c) Anything else the numbers suggest (each keeps the call; none reaches 2 % alone or together)

| # | Idea | Removes per access (est.) | Where | What it needs |
|---:|---|---:|---|---|
| c1 | **RAM and flash tested before the tree** on many-window chips (hot windows first) | 9 to 10 per RAM/flash access | the realistic bench machine: route 12 against 2 on the CPU-only one; any chip with dozens of peripheral windows | a route order by expected traffic, or (a), which makes it moot for RAM/flash |
| c2 | **The repeated bounds test:** RAM's slice length test after the window's (`lea r8,[rcx+4]; cmp r8,[rax+len]; ja`, plus `mov edx,off`) | 2 to 3 | every RAM/flash access | the model's size known to the compiler (a fixed-size array), or the window's test trusted (`unsafe`, not in `sim`) |
| c3 | **The `Result` merge** (`mov ecx,1` preset, `cmp ecx,1; je; mov eax,r9d`) on the bench helper's return | 2 to 3 | bench-machine accesses (Return 4 to 5) | the leaves returning the value and fault bit directly |
| c4 | **The code test folded into the fault bit**: the helper's return carries "code changed", one `bt`/`jc` after the call | 2 per store instruction (0.15 to 1.25 per access) | every store | the helper's return convention; `wiped` already ends in the helper |
| c5 | **`call rel32`** for `movabs rax; call rax` | 1 | every access | helpers within ±2 GB of the code buffer |
| c6 | **The instant's arguments** (`mov edx,word`, `mov r8,r15`) | 2 where the target reads no instant | RAM/flash sites | the site knowing its target, which it doesn't |
| c7 | **Reads inline, writes through the helper** | about 31 per read | | no: `statemate` is 64 % writes, +100 % or more left |

c2, c4, and c5 together are about 4 to 5 per access on the CPU-only machine (c1 and c3 apply to the bench machine):
an access of about 33, five times main's.

## Method
```sh
F=target/scratch/fp; E=$(uv run --no-project python -I tools/bench/build.py)   # ~/.cache/sim-dev/bench/1919aa34…
CARGO_TARGET_DIR=$F/t CARGO_PROFILE_RELEASE_DEBUG=line-tables-only ./x cargo build --release \
    -p sim-model-bench --example profile --example bench-machine-profile      # runners kept in $F/bin, $F/t deleted
$F/runall.sh; $F/runall2.sh        # run.sh: bench.py's callgrind command, empty environment, 32 benchmarks
uv run --no-project python -I $F/fpsplit.py $F/runs/B $F/bin/RUNNER        # RUNNER: profile or bench-machine-profile
uv run --no-project python -I $F/rtables.py $F/runs                        # tables 1 and 2
uv run --no-project python -I $F/gap.py $F/numbers-tip.toml $F/numbers-main.toml specs/planned/memory-access/measurement/numbers-main.toml
uv run --no-project python -I $F/gap2.py $F/runs $F/numbers-tip.toml $F/numbers-main.toml \
    specs/planned/memory-access/measurement/numbers-main.toml specs/planned/memory-access/measurement-report-2.md   # 3, 4
uv run --no-project python -I $F/ann.py RUN RUNNER FUNCTION...; uv run --no-project python -I $F/gensite.py RUN FORM N [CLASS]
```
- `fpsplit.py` reuses `split.py`'s parsing and its call-site matching (the site is unchanged since feature 8) and
  splits the Rust by the innermost known frame of each instruction's inline chain (line-0 frames skipped, the merged
  load and the discriminant moves by their text). `split.py`'s own ranges are stale at df1c8ae8a (they name
  `Code::area`, `read_at` at old lines); fpsplit's are the tip's.
- **Class** (bench machine): an instruction with a model frame is a peripheral's, with RAM's or flash's a memory one;
  else the side of the tree's root (`Below`, `Above`); the shared ones (alignment, entry, root, return) split by the
  class counts. The class counts per helper are the executions of each leaf's window compare. A call site's class: its
  helper's sites by cost per call, highest first, until their calls equal the peripheral count; a tier of equal cost
  at the boundary takes a subset that sums to it. In 5 tiers of 4 runs more than one subset does; the choice moves only
  the site's moves and code-test columns between the classes: under 0.05 per access, except `items`, whose two word
  writes of 256 000 calls each cost the same per call (at most about 0.25 per access, est.).

**Checks:** the line-table window equals `bench/numbers.toml` on all 32 runs, `generated` too; the Rust parts sum to
the helpers' inclusive cost exactly on every run (no unattributed instruction); the class counts equal feature 11's
(`mix` 999 968 peripheral, 489 328 RAM/flash; `items`, `config` likewise); the accesses equal report 2's on every
benchmark; main's 20 ELF hashes equal the tip's.

**Caveats:** instructions aren't cycles (a `call`/`ret` pair and pushes cost more per instruction than `cmp`/`ja`).
The rises in table 4 assume everything outside the accesses stays as it is. The candidates' costs are estimates from
the listings; none was built.

## Files (`target/scratch/fp/`)
- `runs/<benchmark>/`: `callgrind.out`, `map`, `fpsplit.json`; `runs/coremark/ann-word.txt`,
  `runs/membench-registers-poll-short/ann-read6.txt`, `runs/membench-registers-{writes,config}/ann-write8.txt`
- `tables.md` (every run, with the checks), `rtables.md`, `gap.md`, `gap2.md` (table 3, the +k columns, table 4's
  per-write and call-kept columns per benchmark)
- scripts: `run.sh`, `runall.sh`, `runall2.sh`, `fpsplit.py`, `tables.py`, `rtables.py`, `gap.py`, `gap2.py`, `ann.py`,
  `gensite.py`; runners in `bin/`
