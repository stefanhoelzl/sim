# The map routine: one shared comparison tree per chip in place of the linear chain (feature 17, measurement)

Not merged. Branch `fastpath-routine` (089328d9f, six commits on `fastpath-own` 69a1426f9; pure measured at 871e6735f, hybrid at 089328d9f); scripts, ELFs,
raw numbers in `target/scratch/fps/` of worktree `agent-af304ae2ba091e78f`. Host instructions under callgrind, as
`./x bench` and the route maps' scripts count them (window = generated + Rust).

Three schemes:
- **own**: `fastpath-own`, the site's inline range, then ranges 1..7 of the map in a linear cold chain, then the helper.
- **pure** (what was asked, `FASTPATH_PURE=1`): the site's inline range, then on a miss `call` of one shared routine
  per direction and width, generated once per chip from the map, over every plain range (no limit), then the helper.
- **hybrid** (default of the branch): pure, but a site's cold path still tests the map's ranges of 64 KiB and more among
  the context's first 8 (the memories: flash) itself, as own does; the routine holds the small ranges (peripherals').
- **helper** (u585p only, `FASTPATH_NO_ROUTINE=1`): the inline range, the large ranges, then the helper: the baseline
  for "routine vs helper".

## Tables

### 1. The 22 baselines against main's translator, % (per access) — `vsmain-routine.md`

| benchmark | own | pure | hybrid |
|---|---:|---:|---:|
| coremark | +1.84 (+0.39) | +1.75 (+0.37) | **+2.03 (+0.43)** |
| embench-crc32 | +0.01 | **+6.39 (+1.20)** | +0.01 |
| embench-nettle-aes | +0.04 | **+7.53 (+1.24)** | +0.04 |
| embench-picojpeg | +0.03 | **+2.07 (+0.34)** | +0.04 |
| embench-nettle-sha256 | +0.03 | +1.69 | +0.04 |
| embench-slre | +0.02 | +1.59 | +0.02 |
| other 14 Embench | +0.01 to +0.04 | +0.02 to +0.95 | +0.01 to +0.05 |
| membench-system | +0.08 | +0.57 | +0.28 |
| membench-arrays | -0.00 | +0.44 | +0.03 |
| **within 2 %** | **22 of 22** | **19 of 22** | **21 of 22** |
| the 20 together | +0.13 % | +1.37 % | +0.15 % |
| the 55 against df1c8ae8a | -44.73 % | -43.97 % | -44.71 % |

- pure: every flash read pays the call: `call; lea; cmp; jae; mov; mov; ret; jc` = 8 against own's 6 in cold code. crc32
  and nettle-aes read their tables from flash on most accesses: +1.2 per access, the 2 % gone.
- hybrid: `generated` equals own's on CoreMark to the instruction (14 407 989) and within 0.01 % elsewhere; the whole
  +0.19 points on CoreMark are Rust of the prototype's bookkeeping in translation (CoreMark: +32 k: refresh +11 k, the
  emitter's cold path +13 k, `execute` +7 k), not generated code. CoreMark misses the 2 % by 0.03 points; own's margin
  was 0.16. A production cut that skips the routine machinery on a chip with no small range has own's Rust exactly.
- The register benchmarks and membench-code on the bench machine: hybrid equal to own within 0.002 % (its map has no
  small range, so no routine; `poll-long` 85.92 M both, `poll-short` 82.97 M both).

### 2. The seven maps: worst regret (`tables-routine.md`)

| group | own | pure | hybrid |
|---|---:|---:|---:|
| {own, pure, hybrid} | 0.03 % (rp) | 1.91 % (g0) | 0.06 % (g0) |
| {map, cache, merge, own, hybrid} (the note's group) | 1.65 % (g0) | – | 1.68 % (g0) |

pure costs every peripheral (callback) read +3 on all seven maps (the call of a routine whose only range is the flash):
the register benchmarks +2.3 to +3.2 %, sum of the 12 windows +2.1 to +2.3 % per map. hybrid: +0.03 % per map (Rust).
The note's target "worst regret at most 1.7 %" holds for hybrid (1.68 %), 0.02 points left.

### 3. The full-U585 map with plain peripheral registers (u585p)

The map: the u585 map's 212 windows, the 101 nonsecure peripheral windows (`0x4000_0000..0x5000_0000`) each a model of
12 word registers, registers 1-2, 4-5, 7-8 plain, 0, 3, 6, 9-11 callbacks, the rest of the window a reserved callback
range (`rm/plainregs.rs`): 303 plain ranges of 8 bytes, none mergeable, plus SRAM and flash: **305 plain ranges**. The
five bench blocks as on the other maps.

**Per plain-register access** (`fw/plainregs.c`: 100 rounds × 101 peripherals × 6 word accesses = 60 600 in the window,
a loop with its base table in SRAM; the same loop over 101 SRAM blocks is the baseline, served inline, ~5 per access):

| scheme | read: window | per access over the SRAM loop | write: window | per access over the SRAM loop |
|---|---:|---:|---:|---:|
| SRAM baseline (inline) | 709 001 | 0 | 761 033 | 0 |
| **hybrid / pure: the routine** | 2 382 505 | **+27.6** | 2 252 737 | **+24.6** |
| helper | 6 747 178 | **+99.5** | 7 333 810 | **+108.3** |
| own (linear ≤ 8: 7 peripheral ranges, the rest helper) | 6 748 920 | +99.5 | 7 335 552 | +108.3 |

So a plain-register access costs about 33 (read) and 30 (write) instructions through the routine against about 105 and
113 through the helper: **the routine saves 72 per read and 84 per write, 3.6× faster**. Of the routine's ~28: the failed
inline test 3, the flash test 3 (hybrid; pure: in the routine), `call`/`ret`/`jc` 3, the tree's 8 to 9 levels at 2 each
(~17), the leaf 3 + 2 (`test al, 3; jnz` in Device memory 2 more).

**The 12 benchmarks on u585p**, window, M:

| benchmark | own | helper | hybrid | pure | hybrid / own |
|---|---:|---:|---:|---:|---:|
| poll-short | 126.7 | 126.7 | 151.7 | 151.7 | **+19.7 %** |
| timebase | 154.2 | 154.1 | 170.5 | 170.4 | +10.5 % |
| status | 164.9 | 164.7 | 170.1 | 170.1 | +3.2 % |
| items | 226.7 | 226.6 | 212.6 | 212.6 | -6.2 % |
| writes | 129.4 | 129.4 | 154.4 | 154.4 | +19.3 % |
| config | 254.4 | 244.1 | 190.3 | 190.3 | -25.2 % |
| poll-long | 126.4 | 126.3 | 155.5 | 155.5 | **+23.1 %** |
| registers | 145.6 | 144.8 | 163.1 | 163.0 | +12.0 % |
| coremark | 20.04 | 19.09 | 17.39 | 17.27 | **-13.2 %** |
| arrays-dot | 27.71 | 26.92 | 17.52 | 17.44 | **-36.8 %** |
| statemate | 11.26 | 11.24 | 9.96 | 9.96 | -11.5 % |
| membench-code | 211.2 | 189.8 | 218.3 | 217.8 | +3.4 % |

- own on u585p loses the flash: its rule "writable first, largest first, at most 8" fills the 8 with SRAM and 7
  peripheral ranges, so every flash read takes the helper (CoreMark +16 %, arrays-dot +60 % over its seven-map windows).
  The routine keeps flash and every peripheral range fast.
- **The cost**: an access that no plain range serves (a callback register, the bench blocks here) walks the tree to a
  leaf and misses before the helper: **+24 to +29 per callback access** (poll-short +23.6, poll-long +29), against
  ~+21 for own's 7-range chain on this map and +3 on the seven maps. The register benchmarks, all callback accesses,
  rise 10 to 23 %. `config` and `items` fall because they also touch SRAM/flash in ways own sends to the helper.
- membench-code: its stores at or above SRAM's translated code walk the write tree (303 ranges) and miss: +3.4 %.

### 4. Code size and translation

| | own | pure | hybrid |
|---|---:|---:|---:|
| a load site's cold path before the helper, CPU-only (flash) | 35 B (one range) | 13 B (`call [rsp+d32]` 7, `jb rel32` 6) | 35 B |
| a site's cold path on u585p | 7 × 35 = 245 B | 13 B | 13 B (flash index ≥ 8: in the routine) |
| generated code over the 53 benchmarks, CPU-only (`size-*.txt`) | 9 205 440 B | 8 789 632 B (-4.5 %) | 9 208 960 B (+0.04 %, the prefix) |
| the routines on u585p, once per translator, fixed after the stubs | – | 6 routines 83 390 B + table 305 × 32 B = 93 536 B with the stubs | same |
| the routines on the CPU-only machine | – | read: one leaf each | none (no small range); 512 B prefix |
| translation on CoreMark (`Engine::block` inclusive, CPU-only) | 2 692 055 | 2 590 419 (-3.8 %) | 2 705 511 (+0.5 %) |

The routines per range per direction-width: ~41 to 49 bytes (the leaf ~25-31, a tree node `cmp eax, imm32` 5 + `jae
rel32` 6; dynasm writes every jump to a dynamic label as rel32, so short forms would save ~25 %). The table: 32 bytes a
range (host address, read and write limits per width), read rip-relative. The routines are written once at the first
run, outside every window; the refresh after a translation rewrites only the words of ranges whose targets may hold
code (flash, SRAM); a full refresh only at a new core, key, or bus.

### 5. The listing

The site's inline path is untouched (`git diff fastpath-own` changes only the cold path, memory.rs from :315), main's
shape; CoreMark's `generated` equals own's. The plainregs loop on u585p, one load (`dump-hybrid/site-u585p-plain-reads.s`):

```text
inline:  lea    eax, [r8 + 0x4]
         lea    ecx, [rax - 0x20000000]
         cmp    ecx, dword [rsp + 0x10070]        ; SRAM's read limit, word
         jae    cold
         mov    rdx, qword [rsp + 0x10060]        ; SRAM's host address
         mov    eax, dword [rdx + rcx]
back:    ...
cold:    call   qword [rsp + 0x10188]             ; the read-word routine (context word), 7 bytes
         jb     back                              ; CF set: served, 6 bytes
         6 pushes; mov esi, eax; mov edx, word; lea rdi, [rsp + 0x30]; mov r8, r15; mov rax, read<6>; call rax
         6 pops; bt rax, 32; jb fault; jmp back
```

A signed narrow load's served path jumps to the `movsx` before `jmp back` that the helper path shares. A store: the same,
the value in edx; a store's helper call still passes its changed exit in r9 (a served store is below the write limit).

The read-word routine on u585p (`dump-hybrid/rt-w32-head.s`): the large range first, then the tree:

```text
         lea    ecx, [rax - 0x08000000]           ; flash (index ≥ 8, so here)
         cmp    ecx, dword [rip + flash.read[2]]
         jae    tree
         mov    rdx, qword [rip + flash.host]
         mov    eax, dword [rdx + rcx]
         ret                                      ; CF set by cmp, kept by mov
tree:    cmp    eax, 0x42020c10 ; jae  R1         ; 8 to 9 levels over the 303 small ranges by base
         cmp    eax, 0x40014004 ; jae  R2
         ...
         cmp    eax, 0x40000010 ; jae  L2
leaf:    test   al, 3            ; jnz  own_ret   ; Device memory: an unaligned word misses (CF clear)
         lea    ecx, [rax - 0x40000004]
         cmp    ecx, dword [rip + r_k.read[2]]    ; this range's limit
         jae    own_ret                           ; miss: CF clear
         mov    rdx, qword [rip + r_k.host]
         mov    eax, dword [rdx + rcx]
own_ret: ret
```

Write routine leaf: `lea ecx, [rax - base]; cmp ecx, [rip + write_limit]; jae ret; mov rax, [rip + host]; mov [rax +
rcx], edx; ret`.

## The calling convention

- In: the address in eax (the site's already); a store's value in edx. The site's cold path: `call qword [rsp + D +
  routines[k]]` (the routine's address, a context word written with the stubs; block code stays position-independent),
  then `jc served`.
- Registers: only rax, rcx, rdx, which every access already clobbers (rcx the offset, rdx a load's host address, rax a
  store's host address), so the routine saves nothing; the flags, which the access spilled before. The stack: the call's
  return address below rsp, as the helper's pushes.
- Out: CF set = served, a load's value in eax zero-extended. CF clear = miss, eax and edx as they came in, and the site
  falls through to the helper as before. A hit's CF comes from the leaf's own `cmp` (below the limit), kept by the
  `mov`s; every miss ends in a leaf's failed `cmp` (`jae`, CF clear) or its alignment `test` (CF clear) and reaches a
  `ret`. An address below a leaf's base wraps its offset past every limit, so the tree needs no lower-bound test.
- Words: per range a 32-byte entry after the routines in the arena (rip-relative): host address, read limits, write
  limits per width; written by the refresh through the arena's write map where they changed; write limits stop below
  the target's translated code, as own's.
- Unaligned halfwords and words: a leaf of a range the ISA splits whole (`I::align` with no fault: Normal memory) serves
  them; a Device-memory leaf tests alignment first and misses.

## Tests

- Unit tests: the 29 that fail on `fastpath-own` (the note's list: the access shape, the cold-path bound, the code
  test, the context size, the arena fill, the bench machine's description tests and `CpuOnly` tests of the study's
  layout) fail the same; every other one passes (4 386 of 4 415 workspace, 13 of 13 `sim-model-cortex-m --lib`; its
  `unit` binary doesn't compile on `fastpath-own` either). See `tests-final.log`.
- The code-in-RAM firmware: the `flushes` test (2 and 79) passes. The `sim-model-cortex-m` benchmark tests of the code
  in RAM (`code_in_ram::*`, `membench_code*`, 11) fail on `fastpath-own` and here alike, after the run, in the harness:
  `harness.rs:67` reads the output from `sram.bytes()`, empty since the study moved the bytes into the region
  (`tests-own-cir.log`, `tests-final.log`); the test wasn't edited. `./x bench`'s verdict checks every membench-code
  ELF's output lines and passed on pure and hybrid.

## Findings

1. The routine is what makes hundreds of plain registers worth having: 3.6× cheaper per plain-register access than the
   helper (~33/30 against ~105/113 instructions), and the flash stays fast however many peripheral ranges the map has
   (own's cap of 8 drops it on u585p: CoreMark +16 %).
2. The routine alone (pure) breaks the 2 % margin: every flash read pays +2 (call/ret/jc), crc32 +6.4 %, nettle-aes
   +7.5 %, picojpeg +2.1 %; and every callback read on the seven maps +3 (worst regret 1.91 % in its group). Keeping the
   memories (≥ 64 KiB) in the site's cold path (hybrid) removes both: the generated code is own's on every map without
   small ranges.
3. hybrid's remaining misses are Rust of the prototype: CoreMark +2.03 % (0.03 over), worst regret 1.68 % (0.02 under
   1.7 %). The margins were 0.16 and 0.05 points; the bookkeeping (+0.19 on CoreMark) must go for this to land.
4. The tree's cost for a callback access is the open question: on a map with hundreds of plain ranges, every access to a
   callback register walks ~8-9 levels and misses (+24 to +29) before the helper — the register benchmarks +10 to +23 %
   on u585p. Ways out not measured: a leaf per peripheral window that misses at once for the window's callback offsets
   (the tree over windows, not ranges), short jumps, or a two-level dispatch on the address's high bits.
