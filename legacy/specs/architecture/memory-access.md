# Memory access

Crates: `sim-types`, `sim-periph`, `sim-regs-macro`, `sim-machine`, `sim-engine`, `sim-periph-stm32`
Read first: [machine description](machine-description.md), [MMIO path](mmio.md)

Every access of a bus master runs from one of its master ports through the interconnects to a chain: the memory
access middleware in front of a target, then the target. The build walks the interconnects' graph into one list per
pair of master port and target and runs each list as a chain; the chains stay fixed from build on, and only the
state of their parts changes at run time. The first access to a range walks the chain and leaves a place: the
chain's answer for that range, held while no cell its walk read changes. A place serves the later accesses of its
range without calling the models, and it teaches the engine cache: a page-table bit for guest memory, or an entry
of the CPU's place index for a register of a window, so the next access takes a fast path. Because a place keeps
only an answer that the cells its walk read decide, the cache changes the path an access takes, never its result.

```text
 bus master (CPU, a DMA model, the debugger)
   │ Request { addr, size, data, at, attrs } on one of its master ports
   ▼
 the port's decode: range ──► list ──► chain            no output decodes it ──► default slave
   │
   ├─► a place of the chain holds the access ──► the place serves it
   └─► none: the walk ─► request steps, in path order
                        ─► the target: Reconcile (deferred writers), the access rules, the answer
                        ─► response steps, back
                        ─► the Watch (taps)
   │
   ▼
 a place: the answer for a range, the cells the walk read, its expiry
   │
   ▼
 engine cache: CPU page tables │ CPU place index │ per-master page entries │ image kinds
```

## Concepts
- **Interconnect** (`BusMatrix`, `Bus`): connects master ports to targets. Its inputs are master ports or other
  interconnects; its outputs are address ranges, each leading to a target or to another interconnect
  ([interconnects](#interconnects)).
- **Master port** (`MasterPort`): a port of a model that masters the bus, declared through `MasterPorts`; the
  description's handle is `x.port(p)`. The core's are `CorePort::CAhb`, `CorePort::SAhb`, and `CorePort::Eppb`.
- **Memory access middleware**: a model on the path, at one of its positions, through `MemoryAccessMiddleware` (a
  pure step, `&self`) or `MemoryAccessMiddlewareMut` (an acting step, `&mut self` and `fx`), both in
  `sim_periph::middleware`. A `#[position]` method of the model gives the description its handle
  (`rcc.usart1_bus()`).
- **List**: what the build makes of the graph for one pair of master port and target: the middleware steps in path
  order, the target, and the address of the target's offset 0. Equal lists of two ports are one list.
- **Chain** (`Chain`): a list as the machine runs it: its steps, its target, and its places.
- **Place** of a chain: an address range with one answer per table key and direction, the cells its walk read, and
  its expiry ([learned answers](#learned-answers)).
- **Table key**: the values of the selectors (`Selector`) on a port's lists: the models a step is on whose value
  chooses among answers, such as a remap. A port keeps one table of places per key, at most 4, the least recently
  used evicted.
- **Core's private part**: the addresses of the core on no master port (the internal private peripheral bus, PPB),
  which the core answers itself at its own register window, through a chain of its own
  ([the core's private part](#the-cores-private-part)).
- **Key** (`Key`): the coordinates of a CPU access in one word: address, width, direction (`Kind`: `Load`,
  `Store`, or `Fetch`), and the attribute values of the CPU's slow path. A `Request` is a key, the store data, and
  the time `at`.
- **Attributes** (`Attrs`): privilege level (0 is the most privileged), security domain (`Domain`), debug,
  master, and access kind. The kinds are neutral; no architecture's names appear in them.
- **Read set of a walk**: the [cells](../glossary.md) the steps, the access rules, and the target of a walk read,
  each under the slot of the part that read it, and the machine's own cells (`MachineCell`: the grants of each
  deferred writer and the Watch's taps).
- **Engine cache**: what the machine learned from walks and places, kept in [views](#three-views-of-the-one-cache);
  each entry holds until a cell its walk read changes.
- **Watch**: the machine's observer behind every place and every walk of the chains, holding the taps
  ([taps](machine-description.md#taps)).
- **Path element**, **capability**, `Req`, and **cacheable answer** (`Cacheable<T>`): the capability traits of
  `sim_periph::element` (`Translate`, `Guard`, `Timing`, `Reconcile`, `Target`, `Shape`, `Observe`) and their
  derive ([the element derive](#the-element-derive)). No chain has a path element as a step.

## How it works

### Interconnects
A description builds the paths with handles:

```text
 let matrix = BusMatrix::new();
 let s_ahb = matrix.input(core.cpu.port(CorePort::SAhb));
 matrix.output(usart_range).with(rcc.usart1_bus()).to(&usart1).from([s_ahb]);
 matrix.output(sram_range).to(&sram);
```

- `input(source)` takes a master port or another interconnect; `.with(handle)` on an input puts middleware on that
  input's paths only, which other masters never see.
- `output(range)` decodes an address range; `.with(handle)` puts middleware in front of its target, `.to(target)`
  leads it to a model's register window, a `MemoryBlock`, or another interconnect, and `.from([inputs])` names the
  inputs that reach it. Every input reaches an output without `.from`.
- The outputs of an interconnect are in absolute addresses. A nested interconnect decodes only the addresses inside the
  output that leads to it, and an access from an upstream interconnect enters it through the input that names the
  upstream.
- The build walks the graph from every master port into its lists and decodes each port's ranges. An address that no
  output decodes, or that the input doesn't reach, gets the default slave's answer, `BusError::Unmapped`.
- A master port no interconnect attaches has no list: its accesses answer `BusError::Unmapped`, and
  `Machine::unconnected()` lists it.
- A list only names the slots of its parts; middleware doesn't own the parts behind it, so one middleware keeps its
  state across every list it's on.

### The walk
`Chain::access` serves an access from a place of the chain that holds it, or walks the chain:
1. The request steps run in path order. A step passes the request, forwards a changed one, or answers itself;
   `within` states the range around the address where the step gives the same answer. Each step runs in a walk
   frame of its own, which records the cells it reads, its expiry, and its range.
2. The target runs its Reconcile step first: the deferred writers that cover the accessed bytes catch up, except
   for the writer's own beats ([deferred writers](machine-description.md#deferred-writers)).
3. A window's access rules run in front of its fields ([register DSL](register-dsl.md#access-check)), then the
   register-policy layer and the model answer ([MMIO path](mmio.md#the-generic-path)); guest memory answers from
   host bytes.
4. The response steps run back to front.
5. The Watch shows the access to every tap that wants it.
6. The walk leaves a place: its answer for the intersection of the steps' ranges, the cells it read, and the
   earliest next change of a timeline value a step or a rule read.

A step whose answer has a latency pauses the access; the steps behind it and the target run at the latency's end,
so they see the state then.

### Learned answers
- A place serves every later access of its range in its table key and direction: a kept reply without a call, the
  target with a kept forward, or a call of the acting steps.
- A step that reads `req.attrs()` keeps a separate answer for each attribute value it decided on, and one shared
  answer where it read none.
- A place holds until a cell its walk read changes, or until the next change of a timeline value a step or a rule
  read. An access at or past that expiry drops the place and walks again.
- A chain keeps at most 32 places per table (`PLACES`), the least recently used evicted for a new one; a place's
  id names its slot and the slot's generation, so the id of a place that went drops nothing.
- No place stays where a walk read a cell without a place in the tracking, which can't list its readers.

### Three views of the one cache

| View | What it holds | Who uses it |
|---|---|---|
| CPU page tables (load and store) | a page is fast where a place taught it guest memory for the whole page, at no cycles, reading no attribute; otherwise its machine bit holds 1 (`PAGE_SLOW_ACCESS`, or `PAGE_SLOW_STORE` with slow stores only) | the JIT, the interpreter, and the core's own bus (stacking, vectors) |
| CPU place index (256 entries, direct-mapped) | for a key: the place that serves it, with its resolved target, a register access in a window (the core's own window included) | the CPU's slow path ([MMIO path](mmio.md#the-routed-path)) |
| per-master page entries (`MASTERED_ENTRIES`, 64, direct-mapped by master and page) | for a whole page of one master other than the CPU: its guest memory, with the host delta and whether stores may use it, or that the page takes the generic path | every other bus master, and `Bus::copy` |

- The page view starts slow, except for the pages of a memory output that a port of the CPU reaches through a list
  with no step, where the memory's framework steps (the deferred writers' catch-up and the Watch) pass. A place
  that serves a CPU access to guest memory teaches the page in that access's direction.
- The place index is a derived view of the places: an entry names a live place, and a place that goes clears its
  entries. A place's first access keeps it, its second leaves a candidate entry, and its third arms the entry. An
  entry of a place whose walk read an attribute compares the attribute bits its place keeps; a hit is one masked
  compare of the key.
- An entry fills only where the place serves every access of its range alike: no hidden bit, no expiry, no change of
  size, no acting step, and no latency, with the window's own steps passing. A key without such a place (a store to
  `STIR`, a refused unprivileged access) walks or takes its place each time.
- A tap's arming empties the place index, and no entry fills while the Watch holds an armed tap, so a hit tests no
  Watch. A port's new table key empties it too.
- The page view and the image kinds are per view of the CPU's table key, as the engine's page tables and kind bytes
  are: the cache holds the engine's current view and parks the others.
- Another master never uses the CPU's page bits or index; each master has its own entries. A per-master entry keeps
  what a walk of the whole page through the master's lists learned, if every answer holds for more than one access:
  the guest memory where the walk answered from host bytes and read no attribute, otherwise the generic path. A
  master's access to a page with a generic-path entry takes the places of its chain and learns nothing again; the
  entry goes, like any other, when a cell its walk read changes. A generic-path entry never replaces a guest-memory
  entry at its index.

### Invalidation
- A place, a page run, a per-master entry, and an image entry are readers of every cell of their walk's read set:
  the cell table of the part's slot lists them for a model's cell, and the machine's cell table (`MachineCells`) for
  a machine cell. The cells they read join their row watch
  ([cells and tracking](peripheral-model.md#cells-and-tracking)).
- A write of such a cell in an operation of its slot (a handler of a middleware, an input commit, the framework's
  own writes) is in the operation's take, and the drain hands its readers to the cache (`Cache::flip`). A change of
  a machine cell (a deferred writer's grants, a tap that comes or goes) flips its readers at once
  (`MachineCells::set`). There are no manual flips.
- A flip costs O(readers of the changed cells), through a per-word index of the readers of a word: it marks the
  places stale (`PlaceMarks`), and the system drops the marked places, with their index entries, before the next
  access; the pages turn slow at once, the per-master entries go, and the image kinds clear. The engine sets the page
  bits (`Engine::set_page_bits` between runs, `BusCx::set_page_bits` from a slow path, which also ends the block); a
  page that turns slow invalidates only the blocks with loads baked on it ([JIT view](machine-description.md#jit-view)).
- A page lists no read of the Watch's cell, so a tap change flips only the places and per-master entries that read
  it. The pages take the one ranged step: a tap change makes the CPU pages under the tap's bytes slow at once
  (`System::watch_changed`) for the accesses the tap wants and keeps their view for the others; every other page
  keeps its answer.
- A cell a selector read lists the selector, so its change makes the selector stale; the machine computes the stale
  selectors again before the CPU's next access, and a port's new key takes a table of its own.
- On the CPU's slow path, the access to a slow page takes its place, and the place teaches the page again. A page
  whose answer lasts again, for example after a grant ended, becomes fast again there.
- A counting recorder counts the flips (one per changed cell whose readers went to the cache), the page learns, and
  the pages made slow (the `cache_*` counters, [Profiling](profiling.md#concepts)) in the dynamic form
  (`Counts::count`, one branch on whether the recorder counts).

## Details and edge cases

### The core's private part
- The core's port rule (`Cpu::port_of`, a function of the address alone) names the master port of every CPU and
  debugger access. An address on no port of the core, the internal PPB `0xE000_0000..=0xE004_3FFF`, takes the
  core's private port, whose one list leads to the core's own register window with no step.
- The external PPB `0xE004_4000..=0xE00F_FFFF` leaves the core on `CorePort::Eppb`, which a board attaches to a bus
  of its own (the STM32U585 board's DBGMCU). An unattached `Eppb` answers `BusError::Unmapped`, and
  `Machine::unconnected()` lists it.
- The private part's places enter the CPU's place index beside the ports', so one lookup serves both. An entry whose
  place's access rule read the privilege (the core's `privileged_only`) compares the privilege bit, so an
  unprivileged access misses it and walks, and the rule refuses it there.

### The element derive
- Stable Rust can't ask in generic code whether a type implements a trait. For a concrete type it can: an
  inherent associated item of `Probe<E>` bounded by `E: Guard` wins over the item of the blanket trait
  `Fallback` (the technique of the `impls` crate). `#[derive(Element)]` generates the capability set `Caps` and
  one shim per question and handler with it; the framework skips a missing capability with `if E::CAPS.guard`,
  which the compiler folds.
- `Probe<E>` can't probe a generic element, so the element lists its capabilities, `#[element(guard, timing)]`, and the listed
  traits become bounds; the macro refuses the list on a concrete type.
- An element without any capability is a build error.

### Chains and dispatch
- The build makes one chain per list. Each step is on the part index of its middleware's part and reaches the
  middleware through an instance typed by its model at build, so the walk finds the model without a lookup by name;
  the target is an index the machine answers itself (`MachineParts`).
- A place's id names its chain by the chain's index in the list order, a `u16`; more lists than that fail the build
  (`BuildError::TooManyChains`).
- The window's register-policy layer refuses an access to a step or a window whose slot is out of the table (its
  own handler runs): it answers `BusError::Denied`.

### Aliases
- A part at a second output is an alias: the same target, reached through another list. Both answer the same,
  with unchanged attributes.
- Memories refuse aliases (`BuildError::MemoryAlias`). A memory alias needs JIT page entries that point two
  guest pages at the same host bytes and code-write detection on both.

### Restore
The cache, the places, the read sets of their entries, and the page bits aren't snapshot state. A restore goes
through one funnel, `System::tables_changed`: the cache forgets every entry and every image kind, every chain drops
its places, every selector is stale, and every page of guest memory takes its starting page view again at once. A
kept entry, place, or fast page would otherwise outlive the state its walk learned it from, and a place whose walk
read no cell has no flip that drops it. The cells keep their readers, so a later change of one of them costs at
most one extra flip.

### JIT and interpreter
- The inline page test is `entry & mask == 0`, `host = addr + entry`. The JIT and the interpreter
  read the same tables, so the execution modes stay equivalent.
- No code holds anything middleware-specific: host deltas and cycles are entry data. A baked constant-address
  load bakes the host delta and goes into the page's index.
- The time of an access (`Request::at`) comes from the run clock ([MMIO path](mmio.md#time-of-an-access)).

### The debugger
The debugger's accesses take the core's port rule on the core's ports, with `Attrs::debug` set; middleware and access
rules read its attributes like any master's. A debug access keeps no place and takes none: it calls every step of
the chain, since a place isn't kept per master. `Machine::read_memory` stays for tooling.

## Guarantees
- A place serves only where every step of its walk gives the same answer for the cells it read, so the cache changes
  only the path, never the answer. Free-running and lockstep runs give identical traces.
- The `sim-machine` tests in `src/path_tests.rs` (`the_read_set_of_a_place`, `a_stale_mark_drops_no_other_place`)
  and `src/cache_tests.rs` (`a_flip_marks_the_places_it_names`) check what a place reads and what drops it;
  `src/core_places_tests.rs` checks the page view and the taps on the CPU's ports, and `src/private_part_tests.rs`
  the private part's places in the index.
- The compile tests in `crates/sim-periph/tests/compile/element` cover the element probe and the capability
  list; those in `crates/sim-machine/tests/compile/module` cover the order of the interconnect handles.
- Nested accesses stay impossible: a catch-up masters the bus only for the writer's own beats.

## Performance
- A fast load or store costs one inline page test (`entry & mask == 0`) and a host access at `addr + entry`; the
  engine cache adds nothing to it.
- A hit of the place index is one masked compare of the key; a flip drops entries, not checked per hit.
- Learning is the cost: the first access per range and table key walks its chain, and an entry arms at the place's
  third access. Writes of the cells that places read (RCC and GPDMA registers, grants) cost O(readers of them); a
  write of a cell no reader and no memo reads lists nothing. `machine/s3_dma`, `machine/s3_timdma`, and
  `machine/s4_startup` are the perf rows that show these costs.
- A flip costs 40 (`s2_const_mmio`) to 211 (`p2_timebase`) host instructions per call, measured at c0c24de3 in the
  gate profile.

## Limits
- No board middleware has a latency; the timed slow path of generated code (stall cycles returned to the
  trampoline, fetch cycles added to the block cost) isn't built.
- No machine target returns host storage through a path element's `Lease`; register words reach generated code
  through image mappings ([JIT memory](jit-memory.md#register-image)).
- Memories aren't clock-gated.
- Forwarding into a second bus behind a memory controller (a memory-mapped external memory) isn't built.
- Board files aren't built; descriptions are Rust code.
- Bus contention isn't modeled, and caches never hold stale data.

## Decisions
- The interconnects' graph flattens at build into one fixed list per pair of master port and target. Why: an access
  decodes once at its port and runs one chain, and the graph costs nothing at run time.
- Middleware are models in slots with ports, not a separate kind of object. Why: one state, snapshot, and effect
  model for everything on a path.
- One trait per capability, walked by the framework in a fixed order. Why: no element can skip or reorder the
  others, and a missing capability costs nothing.
- The framework records a step's read of the attributes; authors write no list of what an answer varies with.
  Why: a place can't miss an attribute the answer read.
- Places and entries flip by the tracking only: every cell a walk read lists its reader, and its change flips it.
  Why: a missing manual flip would give a stale answer silently, and no author writes a list of what an answer
  reads.
- `Timing` answers `Delay::Add` or `Delay::Total`. Why: a cache hit hides the delays behind it.
- Middleware for one master sits on that master's interconnect input. Why: other masters never pay for it or see
  it.
- The core's private part is a chain of its own, reached by the core's port rule. Why: its places enter the CPU's
  place index like the ports', so one lookup serves both.
- A tap's arming empties the place index, and no entry fills while the Watch holds an armed tap. Why: a hit then
  tests no Watch.
- The register words that generated code loads and stores live in one register image per register block, which
  the engine maps at each window site, add-only like the guest-memory regions. Why: storage reads at memory cost
  need code that reaches the words, and the engine's mapping holds its own share of the image, so the `runtime`
  `SAFETY` argument relies only on items private to it.
- The JIT and the interpreter learn nothing middleware-specific. Why: the code stays valid across every state
  change of a middleware; only entries go stale.
- A per-master entry also keeps that a page takes the generic path. Why: it changes no answer, and a master's
  beats into a window page don't learn the page again after every beat.
