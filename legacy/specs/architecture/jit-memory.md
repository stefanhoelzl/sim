# JIT memory

Crates: `sim-engine`, `sim-machine`
Read first: [execution](execution.md), [memory access](memory-access.md)

How an interpreted or a compiled block reaches guest memory. Plain RAM and flash are host memory that a block
reads and writes directly after one page-table test; the register image serves a peripheral register word that
needs no model, inline at a constant address or by the slow path; everything else goes to the machine through a
slow path. The page table and its flags, the constant-address specialization, code-write detection, and the
machine's page bits keep the direct paths exact: every mode and every path gives the same guest behavior.

```text
 load or store at addr
   │
   ├─ constant address, Memory, page fast at translation ──► baked host address (no test)
   ├─ constant address, image word ──► kind byte ──► image word or formula; else slow path
   │
   └─ e = table[addr >> PAGE_BITS]   (load table or store table)
        │
        ├─ low byte == MAPPED ──────────────────► host access at addr + e - MAPPED
        ├─ MAPPED | NEXT_* only ── stays in page ► host access
        │                         └ crosses ─────► slow path
        └─ otherwise ───────────────────────────► slow path: PAGE_IMAGE and kind byte ──► image
                                                   else Env::read / Env::write ──► machine
```

## Concepts
- **Page table**: two flat tables of one entry per guest page, one for loads and one for stores, owned by
  `GuestMemory`. An entry is the host address of the page minus its guest address, OR-ed with flag bits of its
  access kind. The page size is one constant of `sim-engine`, `PAGE_BITS` (4 KiB pages), which the machine's page
  arithmetic takes too.
- **Guest-memory region**: host-backed guest memory (RAM, flash) of whole 4 KiB host units at every page size,
  held in a fresh zeroed mapping: adding a region writes nothing, and a unit the guest never touches costs no host
  memory.
- **Fast path**: the entry's low byte is exactly `MAPPED`; the host address is `addr + entry - MAPPED`, with
  the `- MAPPED` folded into the access offset.
- **JIT flags**: `READONLY` (flash: stores slow) and `CODE` (translated code on the page: stores slow), in the
  store table only; `PAGE_IMAGE` (a word of the page has a kind of the table's access kind), in both tables, read
  by the slow path only.
- **Image mapping**: a register block's [register image](../glossary.md) mapped at a site of a peripheral window
  (`Engine::add_image`, with the block's `MappedLayout`), add-only like the regions. Its page entries hold the
  index of the mapping in their high bits and never `MAPPED`, so every fast path and every Rust reader of host memory
  sees no host memory there. A page several windows share chains their mappings: the entry names the first, and
  each names the next on the page.
- **Kind byte**: one per slot of a mapping, written by the machine (`Engine::set_word_kind` between runs,
  `BusCx::set_word_kind` in a slow path): `KIND_LOAD` (a word load reads the slot), `KIND_STORE` (a word store
  writes it under the register's store mask), `KIND_FORMULA` (a word load computes the register's counter from its
  formula record, `formula_value`), and `KIND_PLACED`, only beside `KIND_FORMULA` (the record has a place: the
  count goes in a field narrower than the register, `((v << lsb) & mask) | other`). A change of a kind byte
  invalidates no block.
- **Image slot**: a `u16`, the number of a stored word of the block's extent or of a register's view slot after
  it. The block's `ImageLayout` holds the extent and each view slot as a `u16` that the register block macro
  writes, and the macro refuses a block of more than 65 536 slots. The kind bytes of a mapping cover every `u16` slot,
  and a word past them is unmapped.
- **Machine bits**: `SLOW_ACCESS` (every access slow, instruction fetches included) and `SLOW_STORE` (stores
  slow), set by the machine as `PageBits` through `Engine::set_page_bits` or `BusCx::set_page_bits`.
- **`NEXT_*` flags**: `NEXT_SLOW_LOAD` and `NEXT_SLOW_STORE` mark a page whose next page an access of that
  kind must not reach directly.
- `ConstTarget`: how an access at an address known at translation time compiles to `Memory`, `Bus`, `Mmio`, or
  `Unmapped`.
- **Baked load**: a load at a constant address whose host address is part of the code, with no run-time test.
- **Sticky set**: pages whose machine bits turned slow under a baked load; the lowering never bakes a load on
  them again.

## How it works
### Constant addresses
The front-end tracks constants within a block, such as literal-pool loads and MOVW and MOVT. At translation,
`Env::resolve` classifies each access at a constant address:
- `Memory` (RAM or flash): the code bakes the host address of the guest page. The block has an index under the
  page of the load and, for a load crossing into the next page, under that page too.
- `Bus`: the machine answers `Bus` for everything but guest memory. An aligned word access to a word an image
  mapping maps, whose register's layout allows the access's direction, plans `Path::Image`
  ([Register image](#register-image)); every other access takes the page-table path, so it reaches the slow path
  and the [engine cache](memory-access.md).
- `Mmio` (a direct slow-path call) and `Unmapped(fault)` (a fault without a bus call) exist in the interface;
  the machine doesn't answer them.

The engine also folds literal-pool loads from flash into constants (`sim_ir::optimize_reading`); the block
registers the folded bytes like code, so a write to them invalidates it. Stores at constant addresses test the
entry at run time and need no index. No code holds anything element-specific: not a handler or a gate, only the
host offset of guest memory while the page stays fast, and the host addresses of an image word and of its kind
byte, which the code tests at run time.

### Dynamic addresses
Generated code and the interpreter load the entry of the access's page from the table of its kind and test its
low byte. All flags fit in the low byte, so one compare decides. A store test covers every store flag; a load
test ignores `READONLY` and `CODE`, which are absent from the load table. An image page has no `MAPPED`, so every
access at a run-time address to it fails the test and reaches the slow path.

### Code-write detection
- Translating a block from a page sets `CODE` on it. A store to such a page takes the slow path, performs the
  write, and invalidates every block overlapping the written range. Loads stay on the fast path.
- The same check covers DMA, core stacking, flash programming, and debugger writes. The machine's direct
  memory path for bus masters stores with `Engine::fast_store` or `BusCx::fast_store`, the same page test,
  which fails on `CODE` pages and sends the write to the generic path.
- Invalidated blocks get a dead mark and lose their links; lookups check liveness.

### Machine bits
- The machine recomputes the bits of every page its taps and layers reach, aliases included, and hands them to
  `Engine::set_page_bits` between runs, or to `BusCx::set_page_bits` from a slow path. A change from a slow
  path also requests an exit, so no later access of the running block uses the old bits.
- A page that gets `SLOW_ACCESS` invalidates exactly the blocks with a baked or folded load on it, and joins the
  sticky set only if it invalidated one. A page slowed before any block baked a load on it stays bakeable. The
  sticky set survives code resets.
- A slow path accesses host memory itself only if no page it touches has a machine bit of its kind
  (`GuestMemory::machine_sees`); otherwise the access goes to `Env::read` or `Env::write`.
- Translation fetches instructions from `SLOW_ACCESS` pages through the machine's bus.

### Register image
The machine maps the image of each peripheral register block at each site of its window, and sets and clears the
kind bytes as it learns which register words need no model ([MMIO](mmio.md#register-image)). The engine serves a
word by its kind byte:
- At a constant address, `Path::Image` lowers to a test of the kind byte, then a load of the word (`KIND_LOAD`),
  a masked store `old & !mask | data & mask` (`KIND_STORE`, the mask skipped where it's all ones), or, for a load
  of a counter register, its formula (`KIND_FORMULA`): the access's cycle from the run times the machine writes
  before each run, then the formula record's count at that instant. The formula's test reads the two formula bits
  of the kind byte: `KIND_FORMULA` alone gives the count as the register's value, and `KIND_FORMULA | KIND_PLACED`
  places it in its field, `((v << lsb) & mask) | other`, with the other bits from the record. A step and a run
  without a run clock write no run times, and the formula takes the slow path. With any other kind the access
  takes the slow call, with `IMAGE_DECIDED` in its info word, so the slow path doesn't test the image again. The
  interpreter sends `Path::Image` to the slow path.
- At a run-time address, the slow path tests the image only on a page with `PAGE_IMAGE` in the table of the
  access's kind and no machine bit of that kind: one test of the kind byte (`KIND_LOAD | KIND_FORMULA` for a
  load), the word served at once, and a formula computed out of line, which computes the access's cycle only then
  and places the count in its field where the byte says `KIND_PLACED`.
  No model and no machine code runs. A byte, halfword, or unaligned access is a plain slow call.
- Each access the slow path serves from the image sends `EngineProbe::ImageServed`; inline code sends none. A
  machine whose code hooks return `false` from `CodeHooks::plans_image` gets no `Path::Image`, so every such
  access passes the slow path ([Profiling](profiling.md#mmio-and-slow-path-reasons)).
- Each mapping counts its words of each kind per page and direction, and the engine keeps a page's `PAGE_IMAGE`
  in a table while a mapping on its chain has a word of that table's kind there, so a kind change updates the flag.
- A machine bit denies the image (`SLOW_ACCESS` for loads, both machine bits for stores). A tap added after a
  block baked `Path::Image` clears the kinds whose entries read the Watch, so the baked kind test fails and the
  tap sees the access.
- A change of a kind byte is a plain two-way write: it invalidates no block and adds no page to the sticky set,
  because generated code tests the byte at every access.

### Lent memory
Every slow-path call and every translation gets guest memory through its `BusCx`: `memory()` to read, and
`write_memory` to write RAM or flash, which invalidates overlapping blocks like `Engine::write_memory`. If the
running block receives a hit, the exit request goes out and the block ends after the current instruction.

## Details and edge cases
- **Page crossing**: no access tests for crossing. Regions are host-contiguous, so an access running into the
  next page of the same region is a correct host access. A page whose next page needs the slow path for an
  access kind (no host memory, `SLOW_ACCESS`, flash or `CODE` or `SLOW_STORE` for stores, another base, or the
  end of the address space) carries that kind's `NEXT_*` flag.
- A page with a `NEXT_*` flag sends halfword and word accesses to a cold edge check: with only `MAPPED` and the
  flag set and the access inside its page, the access stays on the fast path; otherwise it takes the slow path.
  Byte loads ignore `NEXT_SLOW_LOAD`. Every change of a page's flags or base recomputes the `NEXT_*` flags of
  the page before it.
- A page without host memory has a zero entry. The tables come from fresh anonymous memory and need no fill.
- Changes of the memory map or of path elements at run time (a tap, a clock gate, a deferred writer's grant)
  change the machine bits of the pages they reach and invalidate through the same mechanism.

## Guarantees
- Constant-address specialization behaves exactly like the generic path, in time and faults. Disabling it
  (`EngineConfig::specialize`) must not change behavior; `sim-engine`'s differential tests and
  `sim-machine`'s core tests run both ways.
- A fast-path access never reaches a byte of another page that its kind must not access directly.
- Stale code never runs after a code write: the write invalidates the blocks before any of them runs
  again.
- A `GuestMemory` property test compares every page's host address with the one derived from its region; the
  JIT fuzz test verifies every lowered block (`Engine::inspect`).

## Performance
- The page test is one load and one compare per access; a baked load has no test.
- Without the `NEXT_*` edge check, every access to the last page of a region would be slow: on S1, the stack
  top of the firmware made 23 M slow loads and 20 M slow stores, 27.9 G instead of 10.4 G host instructions.
- At 4 KiB pages the two page tables take about 8 MiB each per machine; with separate load and store tables,
  both access kinds use `addr + entry` without masking the entry.
- Page size, every speed row at 1 KiB against 4 KiB pages, with the register images in place (callgrind
  instructions per iteration; at 4 KiB the page of TIM2, TIM3, and TIM4 maps to an image chain, at 1 KiB each
  block has its own page): `s3_dma` +28.4 % (a bulk copy goes page by page, with a per-master entry for each page),
  `s4_startup` +20.0 % (four times the page entries a machine builds), its translations +1.8 %, `s3_timdma`
  +1.8 %; no row is faster by more than 1.5 % (`s5_huffbench`), and every other row, `p2_timebase` with its reads
  through the chain included, stays within 0.1 %.

## Limits
- Code-write detection works per page. A page with both code and hot data sends every store to it to the
  slow path.
- Generated code serves peripheral registers inline only from the register image: a byte, halfword, or unaligned
  access, a register the layout gives no kind, and every register of the core's window and of GPDMA take the slow
  path ([register DSL](register-dsl.md#limits)).

## Decisions
- A software page table, not host page faults. Why: portable to every host, little `unsafe`, deterministic,
  and no microsecond fault cost for accesses that go to MMIO.
- The page size is one constant of `sim-engine`, measured, not an engine configuration: 4 KiB. Why: no user needs
  to choose it, a constant keeps every page computation a shift by a literal, and 1 KiB pages cost `s3_dma` and
  `s4_startup` far beyond the speed check's limit while no row gains more than 1.5 %
  ([Performance](#performance)).
- A guest-memory region's host memory is whole 4 KiB units, also below 4 KiB pages. Why: the 4 KiB alignment pads
  a unit of a smaller page, so the pages of a region would not be contiguous.
- Separate load and store tables. Why: each entry is clean for its access kind, so neither path masks the entry;
  the store table's size per machine (8 MiB at 4 KiB pages, 32 MiB at 1 KiB) is a price this design accepts.
- No per-access crossing test; `NEXT_*` flags on the page before. Why: the test cost every access, and a plain
  region-end flag put every stack top on the slow path.
- Only the host offset of guest memory gets baked, and for a word of a register image the host addresses of the
  word and of its kind byte, whose kind the code tests at run time. Why: which element answers a register, and
  whether a register needs its model, can change at run time.
- Kind flips are two-way writes of the kind byte, with no invalidation and no sticky set. Why: the code tests the
  byte at every access, so a kind that comes and goes costs no translation.
- Every access at a run-time address to an image page takes the slow path, whose handler serves the image; no
  inline second level and no RAM-like page. Why: an inline second level adds code to every access at a run-time
  address, and translation is most of S1's cost; a RAM-like page applies to no U585 page.
- Pages under baked loads that turn slow become sticky, and only those. Why: a page whose bits change repeatedly
  costs one invalidation, and a machine's start, which slows every page until a place teaches it, makes none sticky.
