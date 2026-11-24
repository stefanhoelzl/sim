# Reuse: what carries over from legacy, and which crates

Status: draft, round 2 of the overall design review (review/reuse.md), not agreed. The coding guidelines' "Reuse before
writing", applied to the rebuild: each item moves as it is (reviewed as it moves, R38 Q8), moves with a named change,
or is replaced by a named mechanism of the design. "Reviewed as it moves" means: the item's tests move with it, and a
review reads it against the design's mechanisms, so no legacy mechanism comes back with it.

## Legacy code
| Item (legacy) | Decision | Why, and what changes |
|---|---|---|
| Thumb decoder and IR (`sim-isa`, `sim-isa-thumb`, `sim-ir`, `op.rs`) | moves, reshaped | the IR gets address knowledge, the five shapes, the time op, shared exits (pipeline.md P2); `InstructionSet::helper_may_make_work_due` goes (P9) |
| IR evaluator (`sim_ir::eval`) and the interpreter tier (`sim-engine` `interp.rs`, `Resume`) | two items: the evaluator moves reshaped as the oracle (it gains the P1 attributes, the time op, the P9 answers); the interpreter is rewritten on the new shapes (it is built on legacy's plan and slow paths), keeping `Resume`'s idea | review round 2, reuse 3 |
| L1 vector format, generator, Unicorn oracle (`sim-l1-format`, `sim-harness`, `oracle-unicorn`) | moves as it is | depends on no legacy mechanism; one RSP framing carries over (review reuse 10) |
| SVD reader and its override files (`sim-periph-stm32/regs/`) | the reader moves; the emitter is rewritten | the emitter produces the framework's register-description type (model-api.md "Roles"); the override files move next to the chip specs in `specs/hardware/` |
| timeline library (`sim_periph::time`) | split: the closed-form arithmetic, the `Ratio` grid, `check.rs` and the tests move; the interface is rewritten (legacy's public `value_at(Instant)`, `Now`, `Stamp`, the anchor handles, the generic `Map`/`Zip`/`Either`, and `Counter`'s `FormulaRecord` are replaced by model-api.md "Timelines") | review round 2, reuse 1 |
| exact rational time (`sim_time::Ratio`, the edge grid) | moves as it is | the source of truth for clock conversion (now.md) |
| FP pseudocode (`fp.rs`) and exception pseudocode (`exception.rs`) | moves | the core's Rust pseudocode, kept with its function names (testing guidelines L2); the backend's FP estimate counts it as existing |
| ELF loader (on `object` 0.37) | moves as it is | CoreMark needs it at the first milestone |
| semihosting (`sim-semihost`) | moves | a host port reached through the core's semihosting trap (pipeline.md P9; Arm `BKPT 0xAB`, RISC-V `ebreak`) |
| executable memory (`CodeMemory`, with the `region` and `wasmtime-jit-icache-coherence` crates) | rewritten: legacy's is a bump allocator freed all at once with W^X by protection toggling; the port needs per-unit retirement (model-api.md `unit-retired-after-run`) | review round 2, reuse 4 |
| interface types (`sim-iface`: pin, UART) | reshaped (R40 item 4): no methods that hand model code an instant (`BitTime::at`), no re-exports of legacy `sim-periph`, no legacy connector docs | review round 2, reuse 2 |
| unit types (`sim-types`: `Instant`, `SimDuration`, `Cycles`, `Ticks`) | moves, with now.md's split of a point (`Instant`, `CycleAt`) from an amount (`SimDuration`, `CycleCount`); the coding guidelines' unit list is updated in the "process and tooling" feature | review round 2, reuse 5 |
| the 8 accepted peripheral specs, their protected L3 tests, and the `spec/ref` notes | the specs and notes move to `specs/hardware/` as they are; the tests are ported to the new `Harness` by a reconciler, requirement IDs and assertions unchanged, checked mechanically (R40 item 5) | review round 2, reuse 6 |
| legacy models (`sim-periph-stm32`, NVIC, SCB, SysTick, MPU in `sim-cortex-m`), `sim-regs-macro`, `sim-machine`, `sim-board*` | replaced: rewritten on model-api.md, each in its feature, with its spec as the authority; the exception pseudocode moves (above) | review round 2, reuse 7 |
| tool crates (`sim-cli` public API, `sim-host`, `sim-profile`, `sim-gdb`) | decided per feature: `sim-cli` and `sim-host` with the CoreMark milestone, `sim-gdb` with the debugger feature (gdbstub revisited), `sim-profile` when profiling is needed; the RSP framing that carries over is `sim-harness` `l1/rsp.rs` | review round 2, reuse 7 and 8 |
| corpus tooling, `./x` and `tools/` | rewritten in the "process and tooling" feature | specs/process/README.md |
| cell-tracking recorder (`sim-types` `track`), register image, `Board::after`, the run loop | replaced (the agenda keeps a tournament tree, as legacy's lesson measured, rebuilt) | the operation record (dependencies.md), serving (model-api.md), advance and the agenda (advance.md) |
| Cranelift backend, `cranelift-jit` | replaced | our own backend (R29) |
| planned transfers (`legacy/specs/planned/reactive-state/docs/reference/model/transfers.md`: `TransferMaster`, `Slots`, `buffered()`) | the shape and the width-conversion and FIFO parts carry over into model-api.md "Transfers"; the trait itself is rewritten on the core spike's runner | review round 3 |

## Crates
| Need | Candidate | Decision |
|---|---|---|
| x86-64 encoder | `dynasm-rs` (MPL-2.0, allowed for it, R38 Q9), `iced-x86` (MIT) | measured against each other and the spike's own encoder (pipeline.md P6) |
| encoder oracle | a decoder as a dev-dependency (`iced-x86` decode, or `capstone`) | checks every emitted form |
| ELF | `object` | kept (legacy decision) |
| property tests | `proptest` | kept |
| GDB server | `gdbstub` | revisited at the debugger feature (legacy rejected it: its `Target` owns the system between events; its dependency `managed` is 0BSD) |
| agenda and per-model tournament trees, dependency registry | hand-written on dense ids, legacy `BitSet` | `priority-queue`'s license is wrong and `keyed_priority_queue` hashes on every update (review reuse 13); measured in the framework-core spike |
| incremental computation | salsa | not used: 10 to 25 times the hand-written mechanism (facts/lessons.md) |

## Policy
The legacy crate policy carries over unchanged (R38 Q10): the license allowlist, hot-path approval for a new
dependency, and the recorded choices (postcard, foldhash, sha2). It moves to a root `deny.toml` in the "process and
tooling" feature, with MPL-2.0 allowed for `dynasm-rs` only.
