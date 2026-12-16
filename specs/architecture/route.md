# The bus's route

Crates: `sim`, `sim-engine`
Read first: [translator](translator.md), [coding guidelines](coding-guidelines.md#runtime-hygiene)

The route leads each transfer by its address to the target of a chip's description whose window holds it. It's one page
table per chip type: an entry per 1 KB page of the 32-bit space, and a table of functions per route that reaches the
target's leaf. Its cost is the same for every chip of the Cortex-M class, whatever its number of windows: a shift, one
load, and an indirect jump, where a comparison tree pays its depth on every access. The engine's access helpers and the
bus's own accesses take the same route.

```text
 read::<I, C, FORM> ──► before stored ──► route = table[addr >> 10] ──► jmp Reads::<I, C, FORM>::TO[route]
 (the engine's helper)                     (one u16 load)                  ├─ 0 ──────► read_at::<Gap>: a bus fault
                                                                           ├─ 1 + i ──► read_at::<To<i>>: the leaf
                                                                           └─ SHARED ─► read_at::<Shared>: the tree
 Bus::read, write, fetch, view, TargetId::holding ──► table::find ──► Arms::<C, V>::ALL[route](visit)
 Bus::new ──► Table::of::<C>() ──► built once per chip type, kept to the process's end
```

- `sim::memory`'s `table.rs` holds the page table, its registry, and the tables of functions of the bus's visitors.
- `sim::memory`'s `tree.rs` holds the comparison tree that routes the pages a window edge splits.
- `sim-engine`'s `native.rs` holds the access helpers that the generated code calls, each of which reads the route and
  jumps to its target's function by a tail call.

## Concepts
- **Page**: 1 KB of the guest's address space, aligned; the table has 2^22 of them.
- **Route**: a page's entry, a `u16`: 0 for a page no window touches, `1 + i` for a page that the window of target
  `i` holds whole, and `SHARED` (`MAX_TARGETS + 1`, 513) for a page that a window edge splits.
- **Shared page**: a page that a window edge splits, so that it holds more than one window or a window and a gap.
- **Table of functions**: an array of `ROUTES` (1 024) functions, one per route, built by the compiler for one visitor
  or one helper form: the target's leaf at `1 + i`, a bus fault at 0 and past `SHARED`, the tree at `SHARED`.
- **Leaf**: the code of one target for one kind of access, `Leaf<C, const I: usize>` with its target's constants
  (`TARGET`, `ID`, `AT`, `LEN`, and the wiring's and the agenda's).
- **General path**: the bus's full access (`Bus::read`, `Bus::write`) at a target with a model or a connection, or
  that consumes one; the quick access (`Bus::read_quick`, `Bus::write_quick`) answers `General` there with nothing
  done.

## How it works
### The page table
- **The table** (`Table`) is one anonymous mapping of 8 MB, typed `&'static [[u8; 2]; 1 << 22]`, made by memmap2's
  `MmapMut::map_anon` and split by `as_chunks_mut`, with no `unsafe`. The host backs only the pages the build writes:
  zero is the route of no window.
- **The build** (`built`) writes each window's whole pages with its route and marks the page of each window edge that
  isn't a multiple of 1 KB `SHARED`. It clamps a window's end to 2^32, as `Window::offset` clamps its reach. An empty
  window writes nothing.
- **Once per chip type.** `Table::of::<C>()` returns the table of `C` from a registry, a
  `Mutex<BTreeMap<TypeId, Table>>` keyed by `TypeId::of::<C>()`: it builds the table under the lock at the first call in
  the process and keeps it to the process's end, so every bus of `C`, its clones, and `TargetId::holding`, which has no
  bus, share it. Each thread keeps the last table it took in a `thread_local!` `Cell`, so a thread that asks one chip
  type again takes no lock. The registry inserts a table only once its build ends, so `Table::of` takes a poisoned lock
  through `PoisonError::into_inner`. `Table::of` leaks the mapping by design, its expectation on `Box::leak`.
- **A failed mapping** aborts through `std::alloc::handle_alloc_error`, as a failed allocation does, in
  `memory/table/unmapped.rs`, which `coverage-exempt-files` of the root `Cargo.toml` lists: that call ends its process
  before the process writes its coverage profile.
- **The entry's bounds**: a `const` assertion in `table.rs` requires `SHARED < ROUTES` and `ROUTES` within 16 bits, so
  that the build of `sim` fails where `MAX_TARGETS` grows past a table of functions or an entry.
- **The description's checks** stay in the tree's `KEYS` of `All<C>` (sorted bases, windows apart, at most
  `MAX_TARGETS` targets, word-aligned ends): `Table::of` names them, so the compile tests of a wrong description keep
  their messages.

### The helpers
- **`read::<I, C, FORM>`**, the load the generated code calls for its form, stores the context's `before`, the sum of
  the budget and the access word from which the access's instant follows, reads the route (`Bus::route`), and jumps to
  `Reads::<I, C, FORM>::TO[route & (ROUTES - 1)]` with its own five arguments. The callee's signature is the helper's,
  so the call is a sibling call, which LLVM emits as a `jmp`, and the helper keeps no frame. `write` does the same
  through `Writes`.
- **The rows** are `read_at::<I, C, FORM, R>` and `write_at`, the helper's body for one route `R` (`Route`): `To<T>`
  calls `Bus::read_quick_at::<T>` or `Bus::write_quick_at::<T>`, the target's leaf with no route, inlined; `Gap` answers
  `Bus::unrouted`; `Shared` calls `Bus::read_quick` or `Bus::write_quick`, whose route takes the tree.
  `ReadTo::<I, C, FORM, T>::AT` and `WriteTo`'s are the target's row below the description's length and `Gap`'s past it,
  a constant the compiler picks, so the compiler builds no function of a target past the description. `sim::targets!`
  passes the literals 0 to 511 to the macro that writes each row, and `sim::by_route!` lays the rows out by route.
- **Off the quick path**, a row leaves by a tail call with the helper's arguments, so that no call returns into it:
  an unaligned access, and a `General` answer, to `read_general` or `write_general`, which redo the access from the
  start by the bus's general path, the instant from the context's `before`; a bus fault to `refused`.
- **The generated code's fast path** to plain ranges of memory (`sim-engine`'s `routine.rs`) doesn't take the route.

### The bus's own routes
`Bus::read`, `Bus::write`, `Bus::read_quick`, `Bus::write_quick`, `Bus::fetch`, `Bus::view`, `Bus::view_mut`, and
`TargetId::holding` reach their leaf through `table::find`: `Arms::<C, V>::ALL[route](visit)`, a table of
`fn(V) -> V::Out` for the visitor `V` (`table::Visit`), whose row `1 + i` is `Visit::leaf::<i>`, built the same way
from `Arm::<C, V, I>::LEAF`. One mechanism of leaves by index serves the helpers and the bus.

- **No window check in the read and write leaves.** A page whose route names a window lies wholly in it, and a
  `Transfer` is naturally aligned and at most 4 bytes, so it never crosses a page: `access_at` takes the offset,
  `addr - base`, with no compare (`page-in-window`). The fetch keeps its check in `fetch_at`, which also refuses bytes
  a read callback computes.
- **A gap.** The route 0 answers a bus fault. On a chip with connections it empties the record of changed bytes first
  (`unrouted`), so that the core, which tests a faulted access's record for a reaction's stores, finds none; on any
  other chip it keeps the record.
- **One lookup per fetch.** The sealed trait `Code` has `fetch_held`, the word and its target's `TargetId` from one
  route, the leaf's constant `Leaf::<C, I>::ID`; `Bus::fetch` is the same without the id. `sim-engine`'s `Code`
  widens the translated ranges of a block's target by it.

### Shared pages
The route `SHARED` reaches `Visit::shared`, which is cold, is out of line, and walks the comparison tree of `tree.rs`:
the windows of the description sorted by base (`tree::List`, its `KEYS`), a type per node, each split a compare of the
address with an immediate the compiler builds in, each leaf the last window whose base is at or below the address
([the tree's design](../planned/memory-access/route.md#how-it-works)). Its visitor `ByTree` checks that the leaf's
window holds the access (`Window::offset`) and calls the same table of functions' row of that target, or `none`. On a
chip where no window edge splits a page (`Split::ANY` false), no route is `SHARED`, the row is `none`, and the tree
isn't built.

## Guarantees
- An access's route costs the same on every page a window holds whole, whatever the number of windows: a shift, a
  load, a mask, and an indirect jump.
- The route answers what a linear scan of the windows answers, at every access, on every chip.
- No access through the route allocates, once the first bus of the chip type exists.
- The types carry `table-is-the-space`: the table has 2^22 entries, the index `addr >> 10` is below that by its type,
  and the helper masks a table of functions' index to its length; the route has no `get` and no miss path, so no panic
  is reachable from it.

## Invariants not enforced by types
- **`page-in-window`** (`sim` memory.rs, `access_at`): a route names a window only for a page that lies wholly inside
  it. No type carries a range relation of a table's contents: the build makes the route from the same constants as the
  window. Exit: an access past its window's end would reach its target at an offset past its size, whose view answers
  a bus fault or whose callback sees an offset it never sees on the board. Tests: the linear scans of `route.rs` and
  `tree.rs` over chips of 1 to 9 windows and of 512, at each base, the byte below, the last byte, a gap, and each
  16 MB boundary; `pages.rs`'s chips of the worst window shapes of Cortex-M class chips, every access of
  `sim_test_support::routes::accesses` and the `sweep` over each 256 MB of the space; `holding.rs`'s
  `each_access_s_first_byte_is_held_by_the_window_a_scan_finds` on the bench machine.

## Performance
- The route is 10 host instructions in a read helper and 7 in a write helper, the jump included; a helper pushes
  nothing before it on any form (`specs/planned/connections/spikes/page-table.md` at `7363a2d4d`, its listing check).
- Against the comparison tree on the bench machine's 59 windows, an access of `membench-registers` costs 7.8 host
  instructions less and a store to SRAM about one more; over seven route maps of Cortex-M class chips, the full
  STM32U585's 219 targets among them, the table's worst regret is 0.30 % against the tree's 28.80 %
  (`specs/planned/connections/page-table-report.md` at `7363a2d4d`).

## Limits
- The table reserves 8 MB of address space per chip type in a process, backed only where windows are. On a host whose
  anonymous mapping commits its whole size, as Windows does, the table takes 8 MB of memory per chip type.
- A window from near the bottom to 2^32 fills millions of entries at the chip type's first `Bus::new`: about 10 ms in
  a debug build, seconds under memcheck.
- The tail call from a helper is LLVM's sibling call, which Rust doesn't guarantee; a change shows in the helpers'
  listing as a push before the route.
- One indirect jump per access and form: a loop that alternates targets at one helper may meet more branch
  mispredictions than a tree's compares would.

## Decisions
- A flat page table over the whole 4 GB guest space, one `u16` entry per page, 0 a bus fault. Why: a route whose cost
  doesn't grow with the windows, for every Cortex-M class chip; the real STM32U585 has more than 200 targets. A
  two-level table adds a load to every access; a byte map per guest address needs 4 GB of address space per chip and
  holds at most 255 windows; host virtual memory holding the guest's data, with peripherals faulting, costs a signal
  per peripheral access and unsafe signal handling per OS.
- A fixed 1 KB page on every chip, not a page size per chip. Why: across 45 Cortex-M class chips, a page derived per
  chip is 1 KB on every chip with a real decoded block below 1 KB, and larger only where it saves address space, not
  memory; a rule that lets a few small windows keep a larger page needs a threshold the chips don't give
  (`specs/planned/connections/spikes/window-survey.md` at `7363a2d4d`).
- A page that a window edge splits takes the comparison tree, by a cold call, not a sub-table per page. Why: no
  sub-tables' storage, grain, or shift; the tree exists, and its tests pass; few chips have such pages.
- Each target reached through a table of functions by a tail call from the helper, not a `match` on the entry compiled
  to a jump table. Why: the jump table met LLVM's cold call-site rule, a small inlining budget for a row taken under 2 %
  of the time, so the write helpers kept a frame; a function per target needs no inlining, and the helper keeps none.
  The build doesn't take a global `-cold-callsite-rel-freq=0`: it changes inlining in every crate and is an internal
  LLVM option.
- The bus's own visitors through a table of `fn(V)`. Why: one mechanism of routes for the helpers and the bus.
- One table per chip type in a registry, kept to the process's end, not one per bus. Why: a bus's clone stays free of
  an 8 MB copy, and `TargetId::holding` needs no bus.
- A thread keeps its last table beside the registry. Why: tests on many threads of one process contended for the lock
  past the unit tests' watchdog.
- The table in an anonymous mapping by memmap2, not a zeroed allocation. Why: the coding guidelines' runtime hygiene
  asks a large table reserved up front to be an anonymous mapping.
- A failed mapping aborts as a failed allocation does, and `Bus::new` and `TargetId::holding` stay infallible. Why: the
  mapping fails only on a host with less address space than it, which no supported host is.
- An address in a gap empties the record on a chip with connections. Why: it changes no result, and the core's test of
  a faulted access's record then finds no stale change.
- No window is special: not the memories tested first, not a split weighted by window size, not a hint from generated
  code on stores into translated code. Why: the first makes some windows special, the second assumes that size
  predicts access frequency, and the third serves one case only.
- The general path by a tail call with the helper's arguments, its instant from the context's `before`. Why: a call
  that returns into the helper gave every helper a frame for the targets with models; the tail call keeps none.
