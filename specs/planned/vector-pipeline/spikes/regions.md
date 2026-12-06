# Spike report: the full regions on QEMU, and the stray stores

Status: a spike's report for [feature 3](../three-steps.md), measured on 7cce47630 (feature 2's oracles, 6aaa7af21,
and the design note).

## Question
(a) What does QEMU's gdbstub cost per case when the session writes the three filled regions in full before every case
and rewrites the oracles' Non-secure area, against today's blocks and zeroing? The target: at most twice today's round
trips per case. (b) Which cases store outside their regions, by where, in Unicorn's traces; and does any store into
the system control space (0xE000_E000 to 0xE000_EFFF, or its Non-secure alias 0xE002_xxxx)?

## What was built
Uncommitted, in the author's worktree (`scratch/spike/spike.diff`):
- counters in `crates/sim-vectors/src/rsp.rs`: packets (each a round trip), bytes sent, bytes received, framing
  included; QEMU steps (`Session::load`), and the generator's cases (its Unicorn trace);
- with `SPIKE_FULL` set, `Session::step` runs on the state whose blocks are the three regions of the note (from R15
  rounded down to 4 minus 0x1010, 0x2030 bytes within the code window; the whole data window; the whole stack window),
  zero but the case's blocks and the instruction, and reads them back after the step as it reads blocks today;
  `Session::load` then writes the regions and the whole 4 KiB Non-secure area (vector table and handlers) instead of
  zeroing the last case's bytes and the exception frame;
- Unicorn also hooks writes to unmapped memory, and the generator prints every traced store outside the case's
  regions.

Both runs make every class with today's generator, on the threads `./x` gives (`scratch/spike/run.sh`):
`./x vectors gen --class all --root scratch/spike/today` and
`SPIKE_FULL=1 ./x vectors gen --class all --root scratch/spike/full`.

## Numbers
Both runs write byte-identical vector files and capture queues: 111 618 QEMU steps over 64 962 cases.

| Run | Round trips | Per QEMU step | Per case | Bytes sent per step | Bytes received per step |
|---|---|---|---|---|---|
| today: blocks, then zeroing | 7 618 442 | 68.3 | 117.3 | 892 | 2 339 |
| regions written, blocks read back | 10 598 514 | 95.0 | 163.2 | 58 760 | 2 499 |
| regions written and read back | 13 372 147 | 119.8 | 205.8 | 59 189 | 49 814 |

The regions are 24 624 bytes and the Non-secure area 4 096; the client's `M` and `m` packets carry 1 KiB each, in
hex. Writing them costs 29 round trips per step, reading the regions back 25. The wall time rose from 47 s to 76 s
on a host shared with other work, which says little.

Stores outside the regions: 95 cases, all past the stack window's end, at 0x2800_4040 to 0x2800_4983: STR (immediate)
T3, STRB (immediate) T2, and STRH (immediate) T2 with SP as the base and an offset of 0x800 to 0xFFF (the known
disagreement of tests/vectors/README.md; Unicorn maps nothing there, QEMU's SSRAM1 faults). None stores into the code
window outside its region, into the Non-secure area, or into the system control space or its Non-secure alias.

## Verdict
**The target is met**: the full regions written and read back cost 1.76 times today's round trips per case (119.8
against 68.3 per step), and the outcomes stay the same. **No case stores into the system control space**; the only
stores outside the regions are the 95 past the stack window, which `expect` makes `-platform` from Unicorn's accesses.

## Open points for the human
- The bytes per step rise about 45 times (hex, both ways). Binary `X` packets would halve what is sent; the target is
  round trips, so the spike didn't try them.
