# The profile: where sim's cycles go against QEMU's

Status: the report of a profile on 7844a4319; no product change. Files in [lean-code/](lean-code/); scripts with
`ROOT` and `SCRATCH` in place of the machine's paths.

## Short answer
- The ratio to QEMU varies because QEMU's cost varies. Per guest instruction
  ([per-instruction.txt](lean-code/per-instruction.txt)), sim costs 1.3 to 2.4 cycles (nsichneu 4.2), QEMU 1.3 to 6.8
  (nsichneu 16.5). These cycles were taken before runs with a busy SMT sibling were repeated: read them as a picture.
- Share of QEMU's cycles in its generated code (`qprof.sh`): aha-mont64 93 %, coremark 55 %, qrduino 35 %, minver 30 %,
  crc32 21 %, nsichneu 20 %. The rest is the block lookup (`helper_lookup_tb_ptr`, 57 % of nsichneu),
  `cpu_exec_loop` (55 % of crc32), and the software TLB (qrduino).
- sim's own costs, by benchmark: flag spills and shifts (aha-mont64), region checks (edn, matmult-int), instruction
  cache misses (nsichneu about 890 per 1000 guest instructions, nettle-sha256 100).

## The prototypes
Each on the one before, the minimum of 5 interleaved rounds, all 20 ([full.txt](lean-code/full.txt)):

| | cycles | instructions | largest |
|---|---|---|---|
| P1, [flags and native shifts](lean-code/p1.patch) | -3.0 % | -2.3 % | aha-mont64 -29 %, st -10 % |
| P2, [short encodings](lean-code/p2.patch), with P1 | -5.9 % | -2.4 % | nsichneu -13 %, nettle-sha256 -9 % |
| P4, [`imul` and shifts with free flags](lean-code/p4.patch), with P1 and P2 | -6.4 % | -2.6 % | matmult-int -7 % |

The design read found two defects in the flags of P1, which are in P2 and P4 too: a fault of an exclusive store loses
flags, and a stop after a conditional setter in an IT block loses C ([less-code.md](../less-code.md#how)). No test of the
tree sees them.

P1 passes every test of `./x check` (its formatting and two lints open). P2 fails 28 unit tests; the ones read pin
encoded bytes. P4 fails 26 in its two crates, of the same names. The 20 benchmarks' self-checks pass with P2 and P4.

## The bounds
Throwaway code, 3 rounds ([bounds.txt](lean-code/bounds.txt)):
- **No region check** (`p3.py`: guest memory in one 4 GiB reservation), with P2, 8 benchmarks: -17.9 %, with the flags
  kept in EFLAGS across accesses -20.4 %; P2 alone -6.2 % there. For `A-guard-arena-design`.
- **No budget code**, on the base, 12 benchmarks, the median: -8.7 % cycles for -7.2 % instructions. The gain is about
  the instructions' share, but for statemate (-17.9 % for -7.9 %), st, and huffbench. A floor of 7 cycles a block by the
  budget's read-modify-write through memory was the first guess, and edn and slre speak against it.

## Limits
- One Zen 4 machine with other agents' builds on it. A run goes to the quietest core and is repeated where the SMT
  sibling takes over 8 to 10 % of the dispatch slots; identical code still differed by up to 7 % at 3 rounds. nsichneu,
  cubic, and nettle-sha256 kept a high share.
- An early "P2" run measured a stale binary and is left out; every later build removes the old one first.
