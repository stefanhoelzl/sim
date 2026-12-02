# Spike: the budget measured

Status: the report of [feature 2](../budget-spike.md), a spike on feature 1's code (b99684b41); study code on
branches, no product change. The human decides from it whether a variant becomes a feature. Files in
[budget/](budget/), scripts with `ROOT` and `SCRATCH` in place of the machine's paths.

## Short answer
- **The bound** (variant 2, no budget code): -6.74 % cycles for -7.41 % instructions over all 20 (A/A +0.17 %).
  Cycles fall about as the instructions do; statemate (-15.4 % for -7.9 %) and huffbench are the exceptions.
- **A register for the budget reaches half of the bound with no instruction removed:** variant 4 (`r14`, freed by
  one base pointer) -3.28 % cycles, 49 % of the bound; variant 3 (`rbp`, taken from R7) -3.08 %, 46 %, though it adds
  0.94 % instructions. The control 4c (the same port, `r14` holding R12) is -0.05 %: the register is the gain, not
  the layout.
- **The chain guess holds:** loads held by a store-to-load interlock (`stli`) fall 27.5 % in variant 4, 12.7 % in
  3, and 24.2 % in the bound.
- **1b** (`[r15]` in mod 00) changes nothing beyond noise (+0.47 %). **Variant 5** (one read-modify-write per block)
  is dearer: +2.12 % cycles, +2.17 % instructions, since every exit that gave nothing back now takes its cost off.
- **The register chosen for variant 3 is R7:** 1.03 % of the generated code's instructions name `rbp`, the least
  of the ten mapped registers. **Variant 5's ceiling** is 32.2 %, over the 20 %, so it was measured.
- **Feature 1's stop-cost rise** is the blocks compiled for one stop: 0.0336 a stop on 00f1f0884, 0.0451 on
  63156ae23 (flags that nobody computed at more boundaries); the rise of coremark's Rust in the window is compiling
  work per block of feature 1's flag tracking. No variant flushes.

## Branches
All from b99684b41 through `study/budget-today`, which adds only the steps runner's seams (`study`, `guest`).

| Branch | Tip | Holds | Code (lines +/-) |
|---|---|---|---|
| `study/budget-today` | 120ff4691 | today, with the seams: variant 1, run twice | |
| `study/budget-1b` | 121d036cb | the budget's `add` and `sub` at `[r15]` in mod 00, a byte shorter | block.rs, +19 -16 |
| `study/budget-2` | e001c8d2f | the bound: no check, no give-back, nothing charged | block.rs, +7 -8 |
| `study/budget-3` | 6bfcbe749 | R7 leaves the map, `rbp` holds the budget, the stubs load and store it | 4 files, +42 -35 |
| `study/budget-4-port` | 1c2faa95b | ac3db9ff0 ported: the state copied into the context, `r15` one base, `r14` free | 13 files, +159 -109 |
| `study/budget-4c` | 6679ad80b | the port, `r14` maps R12 | 3 files, +9 -5 on the port |
| `study/budget-4` | e8083e26e | the port, `r14` holds the budget | 2 files, +41 -28 on the port |
| `study/budget-5` | 31f2dfacd | `cmp ; jl` at the entry, each exit takes its cost off, a signed charge | 3 files, +39 -32 |
| `study/budget-base00f` | 8a1392b2a | 00f1f0884 with the seams, for the attribution | |

The code: [`seams.py`](budget/seams.py), [`v1b.py`](budget/v1b.py), [`v2.py`](budget/v2.py), [`v3.py`](budget/v3.py),
[`port4.py`](budget/port4.py), [`v4.py`](budget/v4.py), [`v5.py`](budget/v5.py), and, for the tests that pin the
budget's bytes, [`regtests.py`](budget/regtests.py) and [`v5tests.py`](budget/v5tests.py).

## Correct first
- Variants 1b, 3, 4, 4c, and 5 pass `./x check` (858 tests, feature 9's stop and resume tests among them) and the
  property tests (`./x cargo nextest run -P props --cargo-profile props --workspace`: slicing, feature 1's
  property, 7 of 7).
- Tests changed, each pinning the bytes or the register a variant changes: block.rs's three tests of the budget's
  encoding (1b, 3, 4, 5); less_code.rs's two tests of `[r14 + disp8]`, rm 6 becoming rm 7 for `r15` (the port);
  the same test on R11 in place of R12, which 4c maps; native.rs's test of the offsets, which are below `r15` (the
  port). Variant 2 passes nothing by design and needs `#[allow(dead_code)]`.
- In the 20 gate windows (`guest.py`, [guest.txt](budget/guest.txt)), every variant but the bound has today's
  whole-run and window guest cycles, the stops `120`, and r0 1. In the 800 cycle runs of the bench build every
  self-check passed (`common.verdict`), with today's window guest cycles but in the bound, which charges nothing.

## Cycles
`abv.py` (the profile's `ab.py`, each run's self-check and guest cycles kept), 5 interleaved rounds, the minimum,
the bench build's 20, pinned to the quietest core; a run whose SMT sibling took over 10 % of the dispatch slots was
repeated up to 6 times. 2026-12-02, load 1.7 to 7.4 (median 3.0) on 16 threads, other workspaces running.
Cycles / instructions in %, against today; `*` a cycles delta beyond the benchmark's A/A (`today2`, the same binary).
Binaries' sha256 in [runners.txt](budget/runners.txt), each built with the old one removed first
([`build.sh`](budget/build.sh)); data in [cycles.json](budget/cycles.json), table by [`table.py`](budget/table.py).

| benchmark | today (M cycles) | today2 | 1b | 2 | 3 | 4 | 4c | 5 | SMT share |
|---|---|---|---|---|---|---|---|---|---|
| coremark | 1,176 | +5.2 / -0.1 | +1.7 / +0.0 | -2.0 / -9.9 | -0.4 / +2.1 | -0.7 / -0.0 | +2.9 / -0.6 | +6.8* / +2.6 | 4 % |
| aha-mont64 | 1,730 | +0.0 / -0.0 | +3.5* / -0.1 | +1.1* / -7.9 | +3.1* / +2.7 | +4.9* / +0.0 | +2.6* / -4.7 | +8.3* / +2.5 | 1 % |
| crc32 | 2,201 | +0.0 / +0.0 | +4.6* / +0.0 | -4.8* / -6.4 | -4.8* / -0.0 | -4.7* / +0.0 | +4.7* / +0.0 | +4.6* / +3.2 | 0 % |
| cubic | 3,094 | +0.0 / -0.0 | -0.2* / -0.0 | -8.5* / -7.8 | -2.6* / +0.4 | -3.6* / -0.0 | -1.7* / -3.4 | +1.1* / +1.7 | 14 % |
| edn | 2,526 | +0.0 / +0.1 | +0.1* / +0.0 | -2.5* / -4.8 | -1.6* / +0.6 | -1.9* / +0.0 | +0.1* / -1.4 | +5.7* / +2.3 | 1 % |
| huffbench | 2,203 | -0.0 / +0.1 | -1.9* / +0.1 | -13.0* / -11.4 | -9.1* / +0.7 | -9.2* / +0.0 | -0.5* / -0.3 | +1.8* / +4.0 | 1 % |
| matmult-int | 2,741 | -0.1 / +0.0 | +0.0 / -0.0 | -0.2* / -5.7 | -0.1* / +0.1 | -0.1* / +0.0 | -0.1* / -2.2 | -0.0 / +2.7 | 0 % |
| minver | 2,402 | +0.2 / +0.1 | +2.3* / +0.0 | -7.1* / -8.6 | -4.9* / +0.3 | -2.7* / -0.0 | +3.2* / -3.4 | +4.2* / +2.5 | 5 % |
| nbody | 1,836 | -2.4 / +0.0 | -0.6 / -0.0 | -9.2* / -8.7 | -4.7* / +0.6 | -3.5* / -0.2 | -2.7* / -3.1 | -0.8 / +1.9 | 8 % |
| nettle-aes | 2,064 | +0.7 / +0.0 | +0.9* / -0.1 | -2.6* / -1.8 | -1.4* / +1.1 | -1.0* / -0.0 | -2.9* / -3.8 | +2.0* / +0.5 | 5 % |
| nettle-sha256 | 1,725 | +0.1 / -0.0 | -1.9* / +0.0 | -7.1* / -4.1 | -1.1* / +3.0 | -3.1* / +0.0 | -5.0* / -4.1 | -1.3* / +1.9 | 12 % |
| nsichneu | 3,003 | +0.4 / -0.1 | -0.7* / -0.0 | -7.4* / -12.5 | -3.1* / +0.0 | -0.6* / +0.0 | -0.3 / -0.1 | +4.4* / +1.9 | 16 % |
| picojpeg | 2,357 | +1.8 / +0.0 | +2.9* / -0.0 | -3.6* / -3.9 | +3.3* / +2.8 | -0.7 / +0.1 | +0.4 / -1.4 | +0.5 / +1.5 | 4 % |
| qrduino | 2,078 | +0.3 / +0.0 | -0.2 / -0.0 | -8.2* / -7.0 | -4.1* / -0.0 | -4.8* / -0.1 | -1.2* / -1.7 | -0.6* / +1.4 | 2 % |
| sglib-combined | 2,236 | -0.1 / +0.0 | -0.6* / +0.0 | -11.7* / -10.5 | -6.2* / +0.1 | -6.2* / +0.0 | -1.0* / -1.3 | +2.0* / +2.4 | 2 % |
| slre | 2,348 | +0.0 / +0.0 | -0.1* / -0.0 | -12.1* / -11.4 | -6.7* / +1.1 | -7.7* / -0.0 | +2.7* / -0.2 | +0.6* / +2.2 | 1 % |
| st | 2,254 | -0.9 / -0.0 | -1.3* / +0.0 | -9.0* / -6.8 | -5.3* / +0.2 | -7.8* / -0.0 | -1.4* / -3.1 | +0.6 / +1.5 | 2 % |
| statemate | 1,330 | -0.1 / +0.0 | +0.2* / +0.0 | -15.4* / -7.9 | -7.1* / +0.3 | -7.7* / +0.1 | +0.6* / -0.3 | +1.3* / +3.6 | 1 % |
| ud | 2,201 | -0.1 / +0.0 | +1.9* / +0.0 | -6.7* / -8.2 | -1.8* / +3.3 | -1.8* / -0.2 | -0.3* / -0.8 | +0.5* / +2.0 | 4 % |
| wikisort | 1,641 | +0.1 / -0.2 | -0.4* / -0.0 | -5.5* / -5.7 | -2.7* / +0.2 | -2.8* / +0.0 | -0.3* / -1.0 | +2.2* / +1.7 | 5 % |
| all 20 | 43,146 | +0.17 / +0.00 | +0.47 / -0.00 | -6.74 / -7.41 | -3.08 / +0.91 | -3.28 / -0.00 | -0.05 / -1.85 | +2.12 / +2.16 | |

- The A/A of most benchmarks is under 0.2 %, so a mark there is a small delta beyond a small floor; coremark's A/A is
  5.2 %, and only variant 5 passes it.
- crc32 moves ±4.7 % in every variant, the same in each direction with no instruction changed (1b, 4c): a layout
  effect of its one hot loop, which gives nothing back.
- Share of the bound, cycles over all 20: 1b -7 %, 3 46 %, 4 49 %, 4c 1 %, 5 -31 %.
- cubic, nettle-sha256, and nsichneu stayed over the SMT limit in 113 of their 120 runs after 6 tries each, as in the
  profile; their minimum is kept.

### The chain guess
Where cycles fell more than instructions, the counters beside them, all 20, the sum of the minima against today
([stli.txt](budget/stli.txt), [fe.txt](budget/fe.txt), per 1000 cycles per benchmark): `stli` counts loads held by a
store-to-load interlock (Zen 4 PMC 0x24, umask 2), `fe` dispatch slots left empty by the front end (PMC 0x1A0, umask 1).

| | today2 | 1b | 2 | 3 | 4 | 4c | 5 |
|---|---|---|---|---|---|---|---|
| `stli` (today 876 M) | +0.6 % | -0.9 % | -24.2 % | -12.7 % | -27.5 % | -17.3 % | -10.5 % |
| `fe` (today 6,982 M) | +0.8 % | +15.7 % | +11.0 % | +30.2 % | +36.0 % | +1.5 % | +25.3 % |

The budget's read-modify-writes through memory hold loads behind them: a register removes as many interlocks as
removing the budget does, and the cycles follow. The front end's empty slots grow where the back end got faster.

## Instructions
`./x bench`'s counts without a build ([`icount.py`](budget/icount.py): `counts.measure_all` of each `profile-<variant>`,
callgrind of the gate build's window, the self-check of each run), all 20, against today ([counts.txt](budget/counts.txt)
per benchmark, [`ctable.py`](budget/ctable.py)):

| | today | 1b | 2 | 3 | 4 | 4c | 5 |
|---|---|---|---|---|---|---|---|
| generated code | 288,353,498 | +0.00 % | -7.44 % | +0.94 % | +0.00 % | -1.84 % | +2.17 % |
| Rust | 3,945,739 | +0.06 % | -4.89 % | +0.08 % | +0.40 % | +1.03 % | -0.26 % |

Variant 3's +0.94 % is R7's loads and stores; 4's Rust is the state's two copies per entry.

## Which register, and variant 5's ceiling
[`regs.py`](budget/regs.py) on overhead.py's callgrind files of today's 20 windows ([regs.txt](budget/regs.txt)): the
executed instructions of the generated code that name each mapped host register, per 1000, the slow-path glue's
push and pop left out.

| | R0 `rsi` | R1 `rdi` | R2 `r8` | R3 `r9` | R4 `r10` | R5 `r11` | R6 `rbx` | R7 `rbp` | SP `r12` | LR `r13` |
|---|---|---|---|---|---|---|---|---|---|---|
| all 20 | 42.8 | 43.3 | 44.4 | 65.2 | 27.7 | 21.0 | 20.0 | 10.3 | 19.7 | 22.2 |

R7 is the least used over all 20 and in 10 of them (SP in 6); its state word is `r_offset(7)`, so the unmapped arms need no field of its own.
In the same windows 2,979,993 of 9,243,633 entries end in an exit that gives back: 32.2 %, over the 20 % that would
have dropped variant 5 (crc32 0 %, edn 2.6 %, nsichneu 59.5 %).

## Stops
The longer-blocks spike's `steps` runner ([steps.rs](budget/steps.rs)) on the gate's 20, a stop every 100 and every
1000 cycles, the instructions counted by perf_event_open ([`stops.py`](budget/stops.py), [stops.txt](budget/stops.txt)).
Guest cycles and stops equal in every variant; the bound charges nothing and is left out.

| N | | 00f1f0884 | today | 1b | 3 | 4 | 4c | 5 |
|---|---|---|---|---|---|---|---|---|
| 100 | host instructions a stop | 2,419 | 2,497 | 2,498 | 2,497 | 2,608 | 2,609 | 2,450 |
| 100 | blocks compiled a stop | 0.0336 | 0.0451 | 0.0451 | 0.0451 | 0.0451 | 0.0451 | 0.0451 |
| 1000 | host instructions a stop | 2,443 | 2,517 | 2,517 | 2,516 | 2,627 | 2,628 | 2,469 |

Variant 4's stop costs 111 instructions more, the state copied twice at each of a stop's entries; 5's 47 fewer, a
partial exit that gives nothing back.

## Flushes
`stats().flushes` is 0 in every variant: the 20 gate windows (`profile` exits 1 on a flush), the steps runs at every
N, and the bench build's 21 whole runs ([bench-flushes.txt](budget/bench-flushes.txt)). The bytes per boundary, which
the boundary store reserves 64 of (boundaries.rs:13), at their least, nettle-sha256: today 63.6, 1b 63.1, the bound
57.8, 3 63.7, 4 64.2, 4c 63.9, 5 63.4. Under 64 the store fills before the arena does; the 64 MiB arena never fills
with these programs.

## Feature 1's stop-cost rise
Callgrind of `steps` at 00f1f0884 and at 63156ae23 (whose crates are b99684b41's), a stop every 100 cycles less the run
without stops, self cost per stop ([`attr.py`](budget/attr.py), [attr.txt](budget/attr.txt)): coremark +224
instructions a stop (2,292 to 2,516), aha-mont64 +600 (3,302 to 3,902). The functions that grow are the compiler's
(`write_block`, `plan`, `fetch`, `drain`, `finish`, `CodeMemory::write`, the emitters); `Tracker::stopped` adds 8.
The cause is the count of blocks compiled for one stop: coremark 564 to 1,997 for 43,790 stops, aha-mont64 8,155 to
12,611 for 39,609, all 20 0.0336 to 0.0451 a stop. Feature 1 stores flags only where they are read, so more
boundaries hold flags that nobody computed, and a stop there runs the instructions after the last exact boundary as a
block of their own (early-exits.md, "Flags nobody computed").

coremark's Rust in the window rises by 191,332 instructions (2,986,067 to 3,177,399, +6.4 %), in the compiling of
blocks, not in stops: `Armv8m::cycles` +45,571, `change_budget` +45,064 against `give_back`'s -26,752,
`Emitter::lea` +33,792, `dropped` +27,892, `store_host_flags` +26,630, and the flag scopes' closures.

## Limits
- One Zen 4 machine shared with other workspaces; the load is above. Each benchmark's A/A is one pair of 5 rounds.
- The instruction column of the cycles table is perf's `instructions:u` of the bench build's window; the counts
  table is callgrind's of the gate build's window. They agree in sign and size.
- Variant 3's register is chosen by instructions that name it, not by the loads and stores R7 would need; its
  measured cost is the +0.94 %.
- The stop cost of variant 4 includes the state's copies, 111 instructions a stop over today; the register spike
  measured about 80 an entry on its older state.
- The attribution's inclusive costs per function were not usable (callgrind_annotate's inclusive view of the
  inlined compiler); the self costs and the counts of blocks compiled carry it.
