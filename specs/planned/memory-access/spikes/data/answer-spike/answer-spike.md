# Spike: `Bus::write(transfer, value, at) -> Result<X, BusFault>` that performs

Measured with the route-maps study's scripts (`measure.sh`, `regs.py`; copies in `target/scratch/as/`), the CPU-only
runner and the seven maps, callgrind host instructions, the same `ref.txt` and `counts.txt` as
`target/scratch/n1314/` of worktree `agent-a897bb82fa97421c6`. All tables: `target/scratch/as/tables.md`. The
prototype re-measured here (`an2`) gives the same numbers as n1314's `an` to the instruction, and so does the closure
(`ct2`).

## The result

| Spike (branch) | X | worst regret vs closure | worst regret vs feature 13 (f13's own) | per write vs closure, maps | CPU-only vs closure | pushes before the route, write forms, all maps | `inline(always)` |
|---|---|---:|---:|---|---|---|---|
| as built (`spike-f14-x0` = `proto-f14-answer`) | `Option<u16>` | 10.10 % (G0) | 7.26 % (0.42 %) | +6 to +39 | 0 | 0 0 0 3 3 on every map | no |
| **x1b** (`spike-f14-x1b`) | **`Option<TargetId>`, `TargetId` an enum of 512 values** | **0.12 %** (1b) | **0.01 %** (3.02 %) | **0 on six maps; 0.00 to 0.99 on 1b** | **0** | **0 0 0 0 0** | **no** |
| x1 (`spike-f14-x1`) | `Written(NonZeroU32)`: 1 nothing, index+2 a target, `Err` in the niche | 0.12 % (1b) | 0.01 % (3.02 %) | as x1b, to the instruction | 0 | 0 0 0 0 0 | no |
| x2 (`spike-f14-x2`) | `Option<u16>`, bench block writes `inline(always)` | 4.60 % (U585) | 2.34 % (0.73 %) | +4 to +14 | 0 | 0 0 0 0 0 | yes, and still slow |
| x3 (`spike-f14-x3`) | x1, range table indexed by X, no test of the tag | 1.36 % (G0) | 0.01 % (2.06 %) | +0.2 to +6 | +0.5 to +1.0 | 0 0 0 0 0 | no |
| basis: closure + x2's inlining (`spike-f14-ctinl`, bench map) | closure | 0.00 % | | 0 (= closure exactly) | | 0 0 0 0 0 | |

"Regret vs feature 13": the spike's regret, and in brackets feature 13's regret against that spike. The read forms keep
`0 0 0 3 3` on the maps in every scheme, the closure included. The five benchmarks of the note's targets for x1b (bench
machine and CPU-only): CoreMark -20.47, `statemate` -15.07, `arrays-dot` -24.99, `membench-code` -18.86, `poll-short`
-127.4, `writes` -122.0: the closure's and shape 2's numbers. x1b meets all of the note's targets (no push before the
route, at most 0.3 per access above shape 2, worst regret against shape 2 at most 0.5 %). `./x cargo nextest run -p
sim -p sim-engine` on x1b: 1002 passed. (Under plain `cargo test`, the page-cost tests fail at random on x0 and x1b
alike; they hold only with one process per test.)

### Per write against the closure (window difference / writes), x1b and x2

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| x1b, CPU-only, 1, 2, 3, 4, 5, 6 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| x1b, 1b U585 SRAM split | 0.05 | 0.68 | 0.32 | 0.99 | 0.00 | 0.01 | 0.05 | 0.34 | 0.52 | 0.19 | 0.12 | 0.34 |
| x2, 1 full U585 | 8.77 | 11.96 | 10.83 | 12.34 | 8.05 | 9.62 | 8.78 | 10.31 | 12.09 | 12.42 | 13.67 | 6.06 |
| x2, 5 bench | 8.35 | 9.96 | 9.41 | 10.84 | 6.05 | 7.62 | 8.36 | 9.00 | 10.16 | 10.69 | 12.51 | 5.23 |

## What actually cost
The cost is not the type and not the inlining. It is that the answer is **two scalars**. `Result<Option<u16>,
BusFault>` is a tag (0 `None`, 1 `Some`, 2 `Err`, a `u16`) plus the index (another `u16`). Every leaf of the tree
writes both into one join (`mov $0x1,%r8w; mov $0x1,%dx; movzwl; test; jne` → `cmp $0x2; je; movzwl %dx;
sub -0x10b0(%rbx,%rax,8); cmp -0x10ac(%rbx,%rax,8); jb`), and the tree's nodes set the `Err` tag ahead of each window
check (`mov $0x2,%ax`). LLVM doesn't thread a two-value join, so the range test stays after it with a variable index.
The leaves of the five bench blocks then become identical up to a constant, and LLVM tail-merges them into one `call
write_block` with the block in `%esi`. That call keeps the context and the address live across it, so 3 pushes at the
helper's entry on every path, RAM's too.

With the answer in **one scalar** whose test is a compare (`slot >= 2`, or `!= None` on a niche-packed `u16`), LLVM
jump-threads the join: each leaf's answer is a constant, so the test folds per leaf. RAM's leaf does `sub
-0x10a8(%r8),%esi; cmp -0x10a4(%r8),%esi; jb` at a constant offset right after the store, as the closure does. The
peekless leaves return directly. Nothing merges the bench blocks, every model is inlined, and there is no frame. On six
maps x1 and x1b run the closure's instruction count to the instruction on every benchmark; their listings differ
from it only in block layout (where the cold `wiped` and `faulted` tails sit).

- **x2, the inlining alone:** `#[inline(always)]` on `write_block`, the blocks' target write as a named
  `#[inline(always)]` fn, and the four peripherals' `write` take the frame away (0 pushes on every map). But the
  two-scalar join stays, with its indexed test, and costs 4 to 14 per write: 4.60 % worst regret. The same inlining
  on the closure changes nothing (`ctinl` = `ct` on the bench map). So the 12–39 is not only the non-inlined call:
  `Option<u16>` (two scalars) does not perform once feature 15 inlines the models.
- **x3, no branch on the tag:** without the branch, LLVM has nothing to thread. Every write, the peripherals' included,
  runs the indexed load and compare at the join: +0.5 to +1 per write on CPU-only, up to +6 on the maps, 1.36 %. The
  branch is what makes it fast.
- **The 1b residual (0.12 %):** the three SRAM parts have identical leaves (one model, offset constants), and LLVM
  tail-merges two of them with the index in a register (`mov $0x4,%r8d; jmp`, then `sub -0x10b0(%rax,%r8,8)`): 1 to 2
  instructions on those parts. This is the same merge that caught the bench blocks, now only where leaves are
  byte-identical. Left alone: it is within the targets.
- **4, X = the window base or target-relative info:** not built. The core would still have to map a base to its range,
  a search or a hash, where the index costs nothing once X is one scalar. Nothing in the listings asks for it.
- **5, other levers** (`#[cold]` edges, reordering the tree): not needed. The one-scalar answer already makes the join
  vanish.

## The best plain-return X
**`Result<Option<TargetId>, BusFault>`, as decided, with `TargetId` laid out so that the whole answer is one `u16`.**
In the spike, `TargetId(Index)`, where `Index` is a `#[repr(u16)]` enum of the 512 values `I0..I511`
(`crates/sim/src/memory/target_id.rs`, generated). `None` and `Err` take the niches 512 and 513. A `const` assert
checks `size_of::<Result<Option<TargetId>, BusFault>>() == 2`. `TargetId::new(index)` reads a `const` table of the
values, since the `sim` crate forbids `unsafe`. The public API is the note's (Decisions 4 and 5); only `TargetId`'s
private field changes from `u16` to the enum. With x1's `Written(NonZeroU32)` the numbers are equal to the
instruction: a choice of text, not of speed. Neither needs `inline(always)` beyond what the prototype has.

Costs of x1b: a 530-line generated file of variants (or a `macro_rules!` that builds it), and the invariant that the
answer stays one scalar: the `const` assert holds the size, and the listing check (0 pushes on the write forms) shows a
lost threading. A later field on the answer (for example a second id) would bring the two-scalar join back.
