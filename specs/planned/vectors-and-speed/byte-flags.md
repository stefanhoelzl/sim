# Feature 14: the flag words read and written as bytes

Status: agreed by the human (2026-12-01), from feature 6's spike ([spikes/byte-reads.md](spikes/byte-reads.md)); the
design read's nine findings folded in. Milestone:
[vectors-and-speed](README.md). Backlog: `A-state-field-types`, closed with the fields' types unchanged.

## Goal
A flag store writes one byte of a 4-byte word (`setcc BYTE`), and a later read takes all four (`cmp DWORD`, `mov`,
`bt`), which the CPU can't serve from the pending store: about 11 cycles each on Zen 4. The spike's byte reads cut the
cycles by 39.9 % over all 20 benchmarks (the largest A/A 1.06 %), host instructions +0.18 %, guest cycles equal. Done
when the generated code accesses N, Z, C, V, Q, and GE as bytes alone, the stalls that are left are named with their
cause, and `./x gate` passes.

## How
- As the spike's variant 2 (`study/byte-reads`, 644b423c4): `cmp BYTE [f], 0`; `movzx r32, BYTE [f]` for a value; the
  carry from its word `cmp BYTE [c], 1`, then `cmc` in the normal sense and nothing in the inverted one (`adc` needs
  CF = C); constants `mov BYTE`; MRS and MSR of the APSR. `cmp` for `bt` loses no kept flag: `carry_in` runs after
  `clobber()` or in setters of all flags (flags.rs:247, 270).
- And the sites the spike left: SEL's read of GE (simd.rs:396-420), GE's stores (simd.rs:121, system.rs:306), the
  sticky Q stores (dsp.rs:80, dsp_multiply.rs:34, saturate.rs:48, 309, 321). `store_carry` is a byte already; its
  `bt DWORD` reads a register's word and stays.
- The words' other bytes stay 0: Rust and MSR write 0 or 1 (GE 4 bits), `pmovmskb` is masked (the read checked each).
  The other state words (ITSTATE, T, event, exception, execution_state, the masks) are DWORD on both sides.
- **One width by structure:** one module owns the six words: a newtype `FlagWord` with a private offset and a few
  functions (store by `setcc`, a constant, a low byte; `movzx`; `cmp`; `xor`/`or` into al) over the Emitter and a
  `FlagScope`; `field!` gets `compile_error!` arms for n, z, c, v, q, ge. The privacy and the arms are the structure;
  a unit test checks that no other module takes `offset_of` of the six.
- **The stalls left:** the CPU still counts failed forwardings with byte reads (README.md, "Measured": aha-mont64 119 M,
  edn 54 M, st 47 M, roughly, under load). The author finds where (`perf record` on `ls_bad_status2.stli_other`, or an
  address trace) and names each cause: a guest's own narrow store and wide load, Rust's 4-byte reads of the flags after
  a stop (`resumed`, flags.rs:81, state copies), or another word. A width in our code is fixed here; anything larger goes
  to the human.
  Found: no narrow-store, wide-load pair in generated code is left but the guest's own (29 loads in the 20 gate-build
  runs); the remaining counts come from same-width forwarding and possibly 4 KiB aliasing; their cost isn't resolved
  under load, and the counter doesn't track cycles.
- **A commit of its own:** a stop's block (`translate_first`) is formed only as far as it is cut; `form`'s signature
  stays for the other author's helper (translate/runs/mod.rs:129). Its gain is measured alone, by feature 9's `steps`
  runner (the study's v0, -4.2 % of a whole run stopped every 100 cycles, held another change too). Test: the block of a
  stop fetches nothing past its count (a `Code` that counts fetches).

## Public API
None; `Armv8mState`'s fields keep their types.

## Tests that decide "done"
- The ISA vectors, feature 9's stop and resume tests, slicing, and the stored cycles pass unchanged; no other author's
  byte test needs an edit (the read's port).
- A byte test of mine per form: a flag as a condition (each test), as a carry in both senses, as a value, as a
  constant; MRS, MSR, SEL, GE's store, the sticky Q.
- Cycles A/B on today's base by `study/byte-reads`' script on a moderately quiet machine.

## Speed check (the human)
aha-mont64 rises by about 2.5 % host instructions (the `cmc`s), over the gate's 2 %; its cycles fall by 62 %. The human
accepted it (2026-12-01): the feature rewrites the baseline, the change per benchmark in the milestone file.

## Risks
- The saving is of Zen 4; another CPU forwards differently, but none forwards a byte store to a wider read.
- The spike's base (470514e74) predates features 13 and 9; the cycles A/B on today's base decides what it gives now.
