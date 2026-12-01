# Feature 14: the flag words read and written as bytes

Status: agreed by the human (2026-12-01), from feature 6's spike ([spikes/byte-reads.md](spikes/byte-reads.md)).
Milestone: [vectors-and-speed](README.md). Backlog: `A-state-field-types`, with the fields' types unchanged.

## Goal
A flag store writes one byte of a 4-byte word (`setcc BYTE`), and a later read takes all four (`cmp DWORD`, `mov`,
`bt`), which the CPU can't serve from the pending store: about 11 cycles each on Zen 4. The spike's byte reads cut
the cycles by 39.9 % over all 20 benchmarks (the largest A/A 1.06 %), host instructions +0.18 %, guest cycles equal.
Done when the generated code accesses N, Z, C, V, Q, and GE with one width each, the stalls that are left are named
with their cause, and `./x gate` passes.

## How
- As the spike's variant 2 (`study/byte-reads`, 644b423c4), ported to today's code: `cmp BYTE [f], 0`; `movzx r32, BYTE
  [f]` for a value; `cmp BYTE [c], 1` for the carry, which gives CF = NOT C, the tracker taking the inversion; constants
  `mov BYTE`; MRS and MSR of the APSR. The words' other bytes stay 0, so Rust reads them as today.
- **One width by structure:** an operand macro per flag gives the access its width, so that an emitter can't name a flag
  word with another; nothing addresses a flag's word through `field!` any more.
- What feature 9 added (the stop routine, `stopped`, `resumed`, the ITSTATE word) is checked for the same pattern: Rust
  writes whole words before an entry, which a byte read takes from the store queue.
- **The stalls left:** on the spike's byte reads the CPU still counts failed forwardings (aha-mont64 119 M, edn 54 M,
  st 47 M; roughly, under load). The author finds where (`perf record` on `ls_bad_status2.stli_other`, or an address
  trace) and names each cause: a guest's own narrow store and wide load, the engine's words, or another state word. The
  same pattern in our code is fixed here if it is a width; anything larger goes to the human.
- **A commit of its own:** the block of a stop (`translate_first`) is formed only as far as it is cut, as in
  `study/longer-blocks`' v0, 4.2 % fewer instructions a stop at N = 100 there.

## Public API
None; `Armv8mState`'s fields keep their types.

## Tests that decide "done"
- The ISA vectors, feature 9's stop and resume tests, slicing, and the stored cycles pass unchanged.
- The emitters' byte tests whose code changes (other authors': drafts for the lead) and one of mine per form: a flag
  from its word as a condition (each test), as a carry in both senses, as a value, as a constant; MRS and MSR.
- The macro's width, as a compile-time fact where it can be: an access of another width doesn't compile.
- The speed check within its limit; a new baseline if instructions change; cycles A/B on a moderately quiet machine
  by `study/byte-reads`' script, before and after on today's base.

## Mechanisms
Replaces `DWORD` accesses of the flag words and the `bt` form of the carry.

## Risks
- The saving is of Zen 4; another CPU forwards differently, but no CPU forwards a byte store to a wider read.
- The spike's base predates features 11 to 13 and 9; the cycles A/B on today's base decides what it gives now.
