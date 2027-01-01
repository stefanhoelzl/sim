# The bus's route

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`
Read first: [translator](translator.md), [coding guidelines](coding-guidelines.md#runtime-hygiene)

The route leads each transfer by its address to the target of a chip's description whose window holds it. It's one
page table per chip type: an entry per 1 KB page of the 32-bit space, and a table of functions per route that reaches
the target's leaf. A bus whose interceptors configured a range has a table of its own, with the marks of the ranges'
pages ([a bus's own table](#a-buss-own-table)). Its cost is the same for every chip of the Cortex-M class, whatever
its number of windows: a shift, one load, and an indirect jump, where a comparison tree pays its depth on every
access. A chip that lists an interceptor adds the mark's test, the same for every such chip. The engine's access helpers
and the bus's own accesses take the same route.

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
- **Mark**: the entry's bit after the route's ten, on a page that a range of an interceptor
  ([interceptors](interceptors.md)) touches; an access there takes the general path.
- **Shared page**: a page that a window edge splits, so that it holds more than one window or a window and a gap.
- **Table of functions**: an array of `ROUTES` (1 024) functions, one per route, built by the compiler for one visitor
  or one helper form: the target's leaf at `1 + i`, a bus fault at 0 and past `SHARED`, the tree at `SHARED`.
- **Leaf**: the code of one target for one kind of access, `Leaf<C, const I: usize>` with its target's constants
  (`TARGET`, `ID`, `AT`, `LEN`, and the wiring's and the agenda's).
- **Watched target**: one with a model, a master, or a connection, or that consumes one, on a chip whose accesses may
  end a run ([agenda](agenda.md#concepts)).
- **Quick access**: `Bus::read_quick` and `Bus::write_quick`, an access that finishes in its target's function. What it
  can't finish it answers as a `General`: `General::Whole`, with no transfer made, or `General::Delivery`, with the
  transfer made and its delivery left.
- **General path**: the bus's full access (`Bus::read`, `Bus::write`), which makes what a quick access left whole: at a
  watched target, where it backs bytes or a slot may lie before the run's end; at a target with a connection on any
  other chip; and where a listed count doesn't answer
  ([a count at an access](signals.md#a-count-at-an-access)).

## How it works
### The page table
- **The table** (`Table`) is one anonymous mapping of 8 MB, typed `&'static [[u8; 2]; 1 << 22]`, made by memmap2's
  `MmapMut::map_anon` and split by `as_chunks_mut`, with no `unsafe`. The host backs only the pages the build writes:
  zero is the route of no window.
- **The build** (`built`) writes each window's whole pages with its route and marks the page of each window edge that
  isn't a multiple of 1 KB `SHARED`. It clamps a window's end to 2^32, as `Window::offset` clamps its reach. An empty
  window writes nothing.
- **Once per chip type.** `Table::of::<C>()` makes a bus's `Table` around the one that `Table::shared::<C>()` returns
  from a registry, a `Mutex<BTreeMap<TypeId, &'static Top>>` keyed by `TypeId::of::<C>()`: `Table::shared` builds the
  table under the lock at the first call in the process and keeps it to the process's end, so every bus of `C`, its
  clones, and `TargetId::holding`, which has no bus, share it, a bus until its first range. Each thread keeps the last
  table it took in a `thread_local!` `Cell`, so a thread that asks one chip type again takes no lock. The registry
  inserts a table only once its build ends, so `Table::shared` takes a poisoned lock through
  `PoisonError::into_inner`. `built` leaks the mapping by design, through `leaked`, with its expectation on
  `Box::leak`.
- **A failed mapping** aborts through `std::alloc::handle_alloc_error`, as a failed allocation does, in
  `memory/table/unmapped.rs`, which `coverage-exempt-files` of the root `Cargo.toml` lists: that call ends its process
  before the process writes its coverage profile.
- **The entry's bounds**: a `const` assertion in `table.rs` requires `SHARED < ROUTES` and the mark after it within 16
  bits, so that the build of `sim` fails where `MAX_TARGETS` grows past a table of functions or an entry.
- **The description's checks** stay in the tree's `KEYS` of `All<C>` (sorted bases, windows apart, at most
  `MAX_TARGETS` targets, word-aligned ends): `Table::shared` names them, so the compile tests of a wrong description
  keep their messages.

### A bus's own table
The table lies in the bus's agenda, which every leaf and every view with a slot reaches. On a chip that lists
no interceptor the bus's own accesses read the chip type's table, by a constant of the chip. The engine's helpers read by
the context's pointer on every chip ([the helpers](#the-helpers)).
- **On a chip that lists one,** the bus holds either the chip type's table or, from its first range on, an anonymous
  mapping of its own, which it frees. An access of the bus's own (`Table::marked`) reads either by the same two loads,
  and compares the length of the mapping, a value (`Table::held`); a mapping of another length, which nothing makes,
  reads as a table with the mark on every page. A helper of the engine compares none: it has the table by a pointer
  ([the helpers](#the-helpers)).
- **At its first range** the bus maps its table and writes the routes of its windows, as the build does, so that the
  host backs only those pages. A clone of a bus with ranges builds its own from them.
- **A set of a range** marks its pages. A release takes the marks away and marks again the pages that another range
  touches.
- **A marked page** has no quick access: the helper leaves for `read_general` or `write_general` before it reads its
  table of functions, and `Bus::read_quick` and `Bus::write_quick` answer `General::Whole`. `Bus::read`, `Bus::write`,
  and a master's transfer walk the interceptors there ([interceptors](interceptors.md)).

### The helpers
- **`read::<I, C, FORM>`**, the load the generated code calls for its form, stores the context's `before`, the sum of
  the budget and the access word from which the access's instant follows, reads the route (`route_in`, the one reading
  of a table) by the pointer to the bus's page table that the context holds (`Context::routes`), and jumps to
  `Reads::<I, C, FORM>::TO[route & (ROUTES - 1)]` with its own five arguments. The engine takes the pointer where a run
  starts and after each access that may change the table (`table-is-the-bus-s`,
  [access site](access-site.md#invariants-not-enforced-by-types)). The callee's signature is the helper's,
  so the call is a sibling call, which LLVM emits as a `jmp`, and the helper keeps no frame. `write` does the same
  through `Writes`.
- **The rows** are `read_at::<I, C, FORM, R, BY_CALL>` and `write_at`, the helper's body for one route `R` (`Route`):
  `To<T>` calls `Bus::read_quick_at::<T, BY_CALL>` or `Bus::write_quick_at::<T>`, the target's leaf with no route,
  inlined; `Gap` answers `Bus::unrouted`; `Shared` calls `Bus::read_quick` or `Bus::write_quick`, whose route takes the
  tree. `ReadTo::<I, C, FORM, T>::AT` and `WriteTo`'s are the target's row below the description's length and `Gap`'s
  past it, a constant the compiler picks, so the compiler builds no function of a target past the description.
  `sim::targets!` passes the literals 0 to 511 to the macro that writes each row, and `sim::by_route!` lays the rows
  out by route.
- **Off the quick path**, a row leaves by a tail call with the helper's arguments, so that no call returns into it: an
  unaligned access, and a `General::Whole` answer, to `read_general` or `write_general`, which redo the access from the
  start by the bus's general path; a `General::Delivery` answer to `undelivered`; a bus fault to `refused` ([the
  frameless helper](#the-frameless-helper)).
- **The generated code's fast path** to plain ranges of memory ([the access site](access-site.md)) doesn't take the
  route.

### The frameless helper
A helper keeps no frame on any form: it pushes nothing before the route, and its path holds only the aligned access.
Every other case leaves it by a tail call of a cold function, `#[cold] #[inline(never)]`, with the helper's
`extern "C"` signature and its five arguments, which LLVM emits as a `jmp`:

| From | To | Why |
|---|---|---|
| a row, an access the core doesn't make one transfer, or a `General::Whole` answer | `read_general`, `write_general` | the access by the bus's general path, from the start |
| a row of a load, a `General::Whole` answer of a watched target that backs no bytes and has a listed count | `read_by_call` | the quick load again, whose callback may ask the count by a call, and which keeps a frame for it; it isn't `#[cold]`. A target on a shared page has none, since `Shared` keeps `Route::BY_CALL` false: its read goes to `read_general` |
| a row, a `General::Delivery` answer | `undelivered` | the delivery of the transfer that the row made, by `Bus::deliver_quick`, with the answer in the place of the operand |
| `read_general`, `write_general`, an access the core doesn't make one transfer | `read_unaligned`, `write_cold` | the transfers of the core's split, or its refusal |
| a row, a bus fault | `refused` | an address inside `Translate::OWN` to the architecture's answer ([interrupts](interrupts.md#the-cores-own-registers)); else, or where it refuses too, the stores of the access's reactions tested, then the fault |
| a row, a store accepted into translated code | `wiped`, `wiped_ended` | a change of code ([the patched exit](access-site.md#the-patched-exit)) |

- **The load's `before`.** `read` stores the sum of the budget and the access word into the context's `before` before
  the route; `read_general`, `read_unaligned`, and `undelivered` take the instant from it. A
  store passes its own word and budget, which `write_general`, `write_cold`, and `undelivered` take.
- **The ends stay in the rows' line.** `read_answered` and `write_answered`, the match on the quick access's answer, are
  `#[inline(always)]`: called, they give each access of a register a frame. The answer that `General::Delivery` holds,
  the value and the refusal, is 8 bytes, one register of the helper's arguments (`Undelivered`).
- **One cold shape per direction.** `read_unaligned` and `write_cold` match `I::align(...).transfers()`: an aligned
  access is one transfer there too. `split_read` and `split_write`, generic over the chip alone, take the transfers in
  order; `faulted`, cold, builds the fault at the access's address.
- **The architecture's split stays off the aligned path.** `sim-arch-armv8m`'s `memory_map::unaligned` is `#[inline]`:
  out of line, its call stays in the aligned path as dead code, since its loop may not return, and keeps pushes on most
  forms; inlined, the helper's `let Alignment::Aligned(t) = ... else` drops it. `Transfers::until` counts over its
  array's values, not through a pointer into it, which LLVM's tail-call pass took as escaping from a split the helper
  drops, so that a call stayed a call.
- **After the access.** `wiped` answers through `core::hint::black_box`, so that the compiler doesn't fold its
  constant into the row, which keeps the call a tail call there.

### The bus's own routes
`Bus::read`, `Bus::write`, `Bus::read_quick`, `Bus::write_quick`, `Bus::fetch`, `Bus::view`, `Bus::view_mut`, and
`TargetId::holding` reach their leaf through `table::find`: `Arms::<C, V>::ALL[route](visit)`, a table of
`fn(V) -> V::Out` for the visitor `V` (`table::Visit`), whose row `1 + i` is `Visit::leaf::<i>`, built the same way
from `Arm::<C, V, I>::LEAF`. One mechanism of leaves by index serves the helpers and the bus. A master's transfers
reach theirs the same way, by the visitor `StepLeaf`; each reads the route in the agenda anew, so that a range set by
the call before it counts ([masters](masters.md#a-masters-wake-up)).

- **No window check in the read and write leaves.** A page whose route names a window lies wholly in it, and a
  `Transfer` is naturally aligned and at most 4 bytes, so it never crosses a page: `access_at` takes the offset with no
  compare (`page-in-window`): `addr - base`, or, in a window of a power of two bytes at a multiple of it, the address's
  low bits, which the compiler knows to lie below the window's size, so that it drops the compare with the end of a
  callback range that ends there. The fetch keeps its check in `fetch_at`, which also refuses bytes a read callback
  computes.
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
([the tree's design](../../crates/sim/src/memory/tree.rs)). Its visitor `ByTree` checks that the leaf's
window holds the access (`Window::offset`) and calls the same table of functions' row of that target, or `none`. On a
chip where no window edge splits a page (`Split::ANY` false), no route is `SHARED`, the row is `none`, and the tree
isn't built.

## Guarantees
- An access's route costs the same on every page a window holds whole, whatever the number of windows: a shift, a
  load, a mask, and an indirect jump; on a chip that lists an interceptor also the mark's test, and for an access of the
  bus's own the length's compare.
- The route answers what a linear scan of the windows answers, at every access, on every chip: `sim`'s route.rs, on
  descriptions made for each case whose targets record their index, and `sim_test_support::test_routes!`, beside
  every other description outside the oracle tests, compare each access around the windows' ends with the scan.
- No access through the route allocates, once the first bus of the chip type exists.
- The types carry `table-is-the-space`: the table has 2^22 entries, the index `addr >> 10` is below that by its type,
  and the helper masks a table of functions' index to its length; the route has no `get` and no miss path, so no panic
  is reachable from it.

## Invariants not enforced by types
- **`page-in-window`** (`sim` memory.rs, `access_at`): a route names a window only for a page that lies wholly inside
  it. No type carries a range relation of a table's contents: the build makes the route from the same constants as the
  window. Exit: an access past its window's end would reach its target at an offset past its size, whose view answers
  a bus fault or whose callback sees an offset it never sees on the board; in a window of a power of two bytes at a
  multiple of it, a wrong route lands inside the window, at the offset of the address's low bits. Tests: the linear scans
  of `route.rs`, `offsets.rs`, and
  `tree.rs` over chips of 1 to 9 windows and of 512, at each base, the byte below, the last byte, a gap, and each
  16 MB boundary; `pages.rs`'s chips of the worst window shapes of Cortex-M class chips, every access of
  `sim_test_support::routes::accesses` and the `sweep` over each 256 MB of the space; `holding.rs`'s
  `each_access_s_first_byte_is_held_by_the_window_a_scan_finds` on the bench machine.
- **`rare-from-scratch`** (`sim-engine` native.rs, `read_at`, `read_by_call`, `write_at`, `read_answered`,
  `write_answered`, `undelivered`): up to its tail call of `read_general`, `read_by_call`, `write_general`,
  `read_unaligned`, or `write_cold`, a helper does nothing with an effect but the load's store of `before` into the
  context, which the cold function reads in place of the word and the budget. Its path to the jump is `I::align`,
  `entered`, the route, and the quick access. Where that answers `General::Whole`, it made no transfer and changed
  nothing but the bus's record, which the general path writes anew or leaves empty; the cold function, total over every
  alignment, redoes the access from the same arguments and makes it once. Where it answers `General::Delivery`, it made
  the transfer, and the tail call is to `undelivered`, which makes none: it hands the answer to `Bus::deliver_quick`
  with the helper's address and its form's width, which are the transfer's. A tail call after the access, to `refused`
  or `wiped`, is outside it. A type carries that the bus delivers an answer at most once: only the bus makes an
  `Undelivered`, and nothing copies it. No type carries the rest, since Rust has no effect in a signature. The entry's
  assumption: `Translate::align` is a function of its arguments, and takes no state. Exit: a transfer made twice, a
  peripheral's register read twice, observable; or a delivery along another target's connections; never memory. Tests:
  `sim-engine`'s undelivered.rs and `sim`'s quick.rs, whose target counts its transfers and its deliveries, in each
  width, taken and refused, where its callback sets an output, a slot, both, and neither; forms.rs, whose targets
  record each transfer and its instant for every form, aligned, split, and refused, in Normal and Device memory;
  wide.rs's stores over the code, of one transfer and split; general.rs's targets, which record each access of the
  general paths and its instant.

- **`marks-are-the-ranges`** (`sim` memory/intercept.rs, `Ranges::add`, `Ranges::remove`, `Ranges::mark`): a page has
  the mark exactly where a range of an interceptor touches it. No type carries a relation of two tables' contents;
  only these three write either, and `==` compares the ranges alone. Exit: an access that misses its catch-up, stale
  bytes. Tests: `the_marks_are_the_ranges`, `a_release_takes_one_equal_range_away`,
  `a_clone_has_ranges_of_its_own_and_buses_compare_by_them`.

## Performance
- The route is 10 host instructions in a read helper and 7 in a write helper, the jump included; a helper pushes
  nothing before it on any form (`specs/planned/connections/spikes/page-table.md` at `caefe55d3`, its listing check).
- Against the comparison tree on the bench machine's 59 windows, an access of `membench-registers` costs 7.8 host
  instructions less and a store to SRAM about one more; over seven route maps of Cortex-M class chips, the full
  STM32U585's 219 targets among them, the table's worst regret is 0.30 % against the tree's 28.80 %
  (`specs/planned/connections/page-table-report.md` at `caefe55d3`).

## Limits
- The table reserves 8 MB of address space per chip type in a process, backed only where windows are. On a host whose
  anonymous mapping commits its whole size, as Windows does, the table takes 8 MB of memory per chip type.
- A bus with a range reserves 8 MB more of its own, until it's dropped.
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
  (`specs/planned/connections/spikes/window-survey.md` at `caefe55d3`).
- A page that a window edge splits takes the comparison tree, by a cold call, not a sub-table per page. Why: no
  sub-tables' storage, grain, or shift; the tree exists, and its tests pass; few chips have such pages.
- Each target reached through a table of functions by a tail call from the helper, not a `match` on the entry compiled
  to a jump table. Why: the jump table met LLVM's cold call-site rule, a small inlining budget for a row taken under 2 %
  of the time, so the write helpers kept a frame; a function per target needs no inlining, and the helper keeps none.
  The build doesn't take a global `-cold-callsite-rel-freq=0`: it changes inlining in every crate and is an internal
  LLVM option.
- The bus's own visitors through a table of `fn(V)`. Why: one mechanism of routes for the helpers and the bus.
- One table per chip type in a registry, kept to the process's end, not one per bus. Why: a bus's clone stays free of
  an 8 MB copy, and `TargetId::holding` needs no bus. **Reversed for a bus with a range of an interceptor,** which has
  a table of its own. Why: the marks are a bus's; a mark in the entry costs an access its test alone, where a bus's own
  bitmap of marks costs eleven host instructions; and a clone builds its table from the ranges, with no copy.
- A bus's own table is an anonymous mapping that the bus owns, whose length `Bus::read` and `Bus::write`, the masters'
  transfers, and the walk compare. Why: safe code gets no reference of a fixed size beside its owner. Not taken: a pool
  of tables never freed, a crate that holds an owner beside its reference, a type of `sim`'s own with `unsafe`.
- The engine's helpers read the table by a pointer in the context, with no compare. Why: it's the one form that brings a
  helper back to its cost before the interceptors, the engine holds the memories' host addresses so already, and `sim`
  stays without `unsafe`; the compare cost the mix of `membench-registers` 2.9 % and that of `membench-code` 2.8 %.
- A thread keeps its last table beside the registry. Why: tests on many threads of one process contended for the lock
  past the unit tests' watchdog.
- The table in an anonymous mapping by memmap2, not a zeroed allocation. Why: the coding guidelines' runtime hygiene
  asks a large table reserved up front to be an anonymous mapping.
- A failed mapping aborts as a failed allocation does, and `Bus::new` and `TargetId::holding` stay infallible. Why: the
  mapping fails only on a host with less address space than it, which no supported host is.
- A quick access of a watched target that sets an output leaves its delivery to a cold function, which gets the answer
  as a value, not by a flag in the agenda. Why: the delivery is rare, and a call of it would give the helper a frame;
  the bus can't deliver a value twice that nothing copies.
- A count of another ratio than one to one answers in a second function of the load. Why: its callback calls, and in one
  function with the first a load of a one-to-one count would keep the frame too. It changes only the cost: the general
  path gives the same values, so no test fails without it, and `sigbench-periodic` and `sigbench-chain` in
  `bench/numbers.toml` watch the cost.
- `Bus::read_quick` and `Bus::write_quick` are crate interfaces, hidden from the docs. Why: a caller that made the
  access again after a `General::Delivery` would make the transfer twice, and only the engine calls them.
- An address in a gap empties the record on a chip with connections. Why: it changes no result, and the core's test of
  a faulted access's record then finds no stale change.
- No window is special: not the memories tested first, not a split weighted by window size, not a hint from generated
  code on stores into translated code. Why: the first makes some windows special, the second assumes that size
  predicts access frequency, and the third serves one case only.
- The general path by a tail call with the helper's arguments, its instant from the context's `before`. Why: a call
  that returns into the helper gave every helper a frame for the targets with models; the tail call keeps none.
- Every rare case leaves the helper by a tail call, and the architecture's `unaligned` is inline. Why: each cold arm
  inside the helper, and the architecture's split out of line, kept pushes and a stack frame on the aligned path of
  every form (`specs/planned/memory-access/route.md` at `53b89502d`, "Tests that decide done").
