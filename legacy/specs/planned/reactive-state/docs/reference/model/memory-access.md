# Memory access: middleware, interconnects, and caches

Planned: published to `docs/reference/model/` by phase 4 of the planned design `A-reactive-state`. The
publishing phase rewrites the links that leave `docs/reference/model/` to their published location and drops this
line.

Every memory access of a master, such as a core fetch, a direct memory access (DMA) beat, or a debugger read, runs
from the master's port through an interconnect and a chain of memory access middleware to its target. This page is
for authors of models that sit on that path, and for authors of machine descriptions that build it. The examples
come from the security attribution unit (SAU), the global TrustZone controller (GTZC), the flash memory interface
(FLASH), the data watchpoint and trace unit (DWT), the public key accelerator (PKA), and the instruction cache
(ICACHE).

## Before you start
- [Model](model.md): cells, views, actions, `#[read]` and `#[write]` methods, and the `#[access]` rules for
  register fields.
- [Time](time.md): clocks, `Seek` timelines, and `Instant`.
- [Transfers](transfers.md): how DMA, cache refills, and the core's own sequences issue accesses.

## The memory system
The memory system is a core architecture together with its bus protocol. It fixes the types every access
carries:

```rust
pub trait MemorySystem {
    type Attrs: Clone + PartialEq + Hash;   // the attributes an access carries
    type Error: Clone + PartialEq;          // every error an access can answer
}
```

The STM32U585 uses `Armv8mAhb5`, which it shares with STM32U5, STM32L5, STM32H5, nRF5340, and LPC55. Its `Error`
unites the core's faults before the bus (SAU, memory protection unit MPU) and the bus error response. The master
that issued an access isn't an attribute: the framework value `MasterPort` names it.

## Requests
`Request<M>` is one access as the path sees it. The framework reads its kind, size, and lanes itself; every
other field is the memory system's.

| Method | Returns |
|---|---|
| `req.kind()` | `Read`, `Write`, or `Fetch` |
| `req.addr()`, `req.size()`, `req.lanes()` | the address, the size, and the byte lanes |
| `req.data()` | the written data, in its low bytes (a byte write to offset 1: data `0x5A`, lanes `0x0000_FF00`) |
| `req.attrs()` | the memory system's attributes; the read is recorded |
| `req.with_addr(a)`, `req.with_attrs(x)` | a copy with another address or other attributes |
| `req.with_size(s, lanes)`, `req.with_data(d)` | a copy with another size and lanes, or other data |

Reading `req.attrs()` is recorded like a cell read: the framework keeps a separate answer for each attribute value
the step decided on, and one shared answer where it read none.

## Replies and latency
`Reply<V, E>` is the answer to an access, with `E` the memory system's error:

- `Reply::ok(v)`: the value, complete when it reaches the master.
- `Reply::err(e)`: the error answer `e`, complete when it reaches the master.
- `.after(latency)`: the access completes after `latency`.
- `Reply::stall_until(timeline, value)`: the access is held until `timeline` has `value`, repeated against the
  committed state then, and completes after its latency counted from there.

A `Latency` is a chain of (clock, edges):

- `Latency::edges(&clock, n)`: the `n`-th edge of `clock` after the access reaches the step. The clock is any
  `Seek` counting timeline, such as a `Clock` or a `Counter`.
- `a.then(b)`: `b` starts where `a` ends.

There is no zero latency: an access without latency has no `.after`. Latencies only add along the path; a posted
write answers and starts an asynchronous transfer. A flash read with wait states, `hclk` a `Polled<Clock>` input:

```rust
Route::pass().after(Latency::edges(&*self.hclk, u32::from(*self.acr.latency) + 1))
```

A stall holds the master; other masters and models run meanwhile. Each attempt that stalls commits its writes, so
an attempt writes only what starts the event it waits for. A timeline with no known next change repeats the
attempt when its view changes. The framework owns completion: the master receives each access's completion with
its latency, every access with an action occupies its interconnect output until the next edge of the output's
clock (so colliding actions of different master ports through one output land in different instants,
[Interconnects](#interconnects)), a store with an action of an instruction after its first access is posted to
the following edge ([model](model.md#the-order-of-actions-in-one-instant)), and a reset of a master drops its
held accesses and its posted stores.

## Routes
The request step of a middleware returns a `Route<M>`:

| Route | Effect |
|---|---|
| `Route::pass()` | the request goes on unchanged, without a copy; a pass without latency costs nothing |
| `Route::forward(req)` | a changed request goes on: remap, attribution, widening |
| `Route::answer(reply)` | the middleware answers; the path behind it doesn't run |

Each route takes `.after(latency)` and `.within(range)`. A cache has one more route, the bypass ([Caches](#caches)).

## Places and `within`
A place is an address range with one answer per table key, position, and direction. The framework memoizes the
answer of the whole chain for a place and serves later accesses from it without calling the models, until a cell
or attribute the chain read changes, or the next change of a timeline value the chain read.

`.within(range)` states the range around the accessed address in which a step gives the same answer; without it,
the range is the accessed bytes. For `Route::forward`, the same answer is the same changed request, its address
moved as far as the accessed address moves; the forward keeps the access's own master and data, and its attributes
unless the step replaced them. A write whose data a step replaces is a call. The framework intersects the ranges
along the chain into the place. PKA's random access memory (RAM) reads 0 and ignores writes while PKA is busy; one
route covers the whole RAM:

```rust
impl MemoryAccessMiddleware<Armv8mAhb5> for Model {        // PKA: one position, in front of its RAM
    type Position = ();

    fn request(&self, _pos: (), _req: &Request<Armv8mAhb5>) -> Route<Armv8mAhb5> {
        let route = if *self.sr.busy { Route::answer(Reply::ok(0)) } else { Route::pass() };
        route.within(self.ram_range())          // BUSY changes: the framework recomputes the place
    }
}
```

## The middleware traits
A model becomes memory access middleware by implementing one of four traits:

| Trait | Methods | Called | Examples |
|---|---|---|---|
| `MemoryAccessMiddleware<M>` | `request(&self, pos, req)`, `response(&self, pos, req, reply)` | once per place and position, memoized | SAU, Implementation Defined Attribution Unit (IDAU), APB widening, OTFDEC, bank swap, PKA RAM |
| `MemoryAccessMiddlewareMut<M>` | the same with `&mut self, fx` | per access where it acts | GTZC with TZIC, FLASH with WRPERR, DWT |
| `MemoryTransferMiddlewareMut<M>` | adds `transfer_range(&mut self, fx, pos, range)` | once per transfer range | GTZC on DMA transfers |
| `MemoryCacheMiddlewareMut<M>` | `request` returning `CacheRoute<M>`, `response`, and `block_latency(&self, pos, known)` | per access; `block_latency` once per JIT block, memoized | ICACHE, DCACHE1 |

```rust
pub trait MemoryAccessMiddleware<M: MemorySystem> {
    type Position: PortIndex;
    fn request(&self, pos: Self::Position, req: &Request<M>) -> Route<M> { Route::pass() }
    fn response(&self, pos: Self::Position, req: &Request<M>, reply: Reply<u32, M::Error>)
        -> Reply<u32, M::Error> { reply }
}
```

The framework calls `MemoryAccessMiddlewareMut` and `MemoryCacheMiddlewareMut`. A blanket implementation covers
every `MemoryAccessMiddleware` with `MemoryAccessMiddlewareMut`, in the convention of `Index` and `IndexMut`, and
`MemoryTransferMiddlewareMut` extends `MemoryAccessMiddlewareMut`. The request and response steps default to passing
the access unchanged, so a middleware implements only the step it needs. A data transform, such as the decryption
of the on-the-fly decryption engine (OTFDEC), is a pure response step, and the framework serves it as a derived
memory page.

### Positions
One model may sit at several places on the access path: ICACHE on the core's code bus (C-AHB) input and as an
observer in front of FLASH, GTZC1 in front of each of its buses, the RAM configuration controller (RAMCFG) in front
of each static RAM (SRAM). `type Position: PortIndex` names the places: an enum for several places, because the
hardware names them, declared in the model's module, and `()` for one. Every step receives it as `pos`, and the
framework memoizes per position.

The model declares one handle per position, as it declares a value output: a `pub fn` marked `#[position]` that
returns the position, and the description calls it by its name: `icache.code()`, `icache.flash_observer()`,
`ramcfg.s1()`, `gtzc1.apb2()`, `rcc.usart1_bus()`.

```rust
#[position]
pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }   // in `mod rcc`: the gate in front of USART1
```

Each variant has exactly one handle; a variant without one, or with two, doesn't compile. A model at one position
has no enum: it sets `type Position = ()`, and its handle is `x.middleware()`. A position handle named like one of
its ports doesn't compile.

### Pure middleware
A pure step reads cells and the request and returns a route or a reply. The framework records what it read, so
the answer stays valid until one of those cells or attributes changes. PKA's RAM in
[Places and `within`](#places-and-within) is pure middleware; so are SAU and IDAU, which forward the request with
the attribution of its address, and the advanced peripheral bus (APB) widening, which forwards an 8-bit or 16-bit
access as a 32-bit one.

### Acting middleware
An acting step takes `&mut self` and `fx`. Where it writes no cell, the framework memoizes its answer as for a pure
step; where it writes, the place stays a call. A call runs only the acting steps, the forwarding steps, and the
target: it keeps the answer of a pure step that answered, runs the steps behind an answer the walk never reached,
and checks the access rules again; behind a forward whose request changed, it walks the chain afresh. So acting
middleware is slow only where it acts. GTZC refuses an access silently: the read returns 0, the write is ignored,
and GTZC sets its illegal-access flag in the TrustZone illegal access controller (TZIC):

```rust
#[derive(PortIndex)]
pub enum GtzcBus { Apb1, Apb2, Ahb1, Ahb2 }               // one #[position] fn each: gtzc1.apb1(), ..

impl MemoryAccessMiddlewareMut<Armv8mAhb5> for Model {     // GTZC1 TZSC and TZIC
    type Position = GtzcBus;

    fn request(&mut self, fx: &mut Effects, pos: GtzcBus, req: &Request<Armv8mAhb5>) -> Route<Armv8mAhb5> {
        let window = self.window_of(pos, req.addr());
        if self.allows(window, req.attrs()) {
            return Route::pass().within(window.range());           // no write: memoized
        }
        self.flag_illegal_access(window);                          // a write: this place stays a call
        Route::answer(Reply::ok(0)).within(window.range())
    }
}
```

### Observers
An observer is plain acting middleware: it forwards every access unchanged and acts only on the places it
watches. DWT's data comparators, the flash patch and breakpoint unit (FPB), and a cache that watches other masters'
writes are observers. An observer sits on a master's input (DWT and FPB on the core's ports) or on an output (a
cache observer in front of FLASH).

```rust
impl MemoryAccessMiddlewareMut<Armv8mAhb5> for Model {     // DWT, data address comparators
    type Position = ();
    // BusError = <Armv8mAhb5 as MemorySystem>::Error
    fn response(&mut self, fx: &mut Effects, _pos: (), req: &Request<Armv8mAhb5>, reply: Reply<u32, BusError>)
        -> Reply<u32, BusError>
    {
        if let Some(n) = self.matching_comparator(req) {
            self.record_match(fx, n);                              // MATCHED, debug event
        }
        reply
    }
}
```

### Transfers past acting middleware
Acting middleware without a range method runs once per access, so a DMA transfer through it runs beat by beat.
`MemoryTransferMiddlewareMut` keeps the transfer in bulk:

```rust
pub trait MemoryTransferMiddlewareMut<M: MemorySystem>: MemoryAccessMiddlewareMut<M> {
    fn transfer_range(&mut self, fx: &mut Effects, pos: Self::Position, range: &AccessRange<M>);
}
```

`AccessRange` holds the address range, the kind, the size, the count, and the attributes of a transfer's accesses
through the middleware. The framework calls `transfer_range` at the transfer's start and each time the transfer is
formed again. Pure middleware needs nothing: the framework memoizes it per place.

## Selectors
A selector is a view of its owner's cells whose value selects the table an access uses. It's for state that
switches often between a few recurring values, such as the core's security state and privilege, or a real-time
operating system that switches between known MPU configurations:

```rust
pub trait Selector {
    type Key: Clone + Eq + Send + 'static;
    fn key(&self) -> Self::Key;
}

impl Selector for Model {                                  // MPU
    type Key = MpuKey;
    fn key(&self) -> MpuKey {
        if *self.ctrl.enable { MpuKey::Regions(self.regions()) } else { MpuKey::Off }
    }
}
```

A middleware or the core implements `Selector`; the `#[model]` macro sees the implementation and wires it. Its
value is part of the table key of every path its owner is on. The steps under the owner don't record the cells
the selector reads, so a switch back to a known value invalidates nothing. The owner's spec gives the selector's reason.
A selector's owner is either a step or the target of a path, not both on one path: the build refuses that.

## Interconnects
An interconnect connects master ports to targets. `BusMatrix` and `Bus` are the two kinds; both are generic, and
the STM32U585 content lives in `sim-board-stm32u585`.

- **Inputs**: master ports or other interconnects. `.with(middleware)` on an input puts the middleware on that
  master's path only, for example a remap that depends on the master.
- **Outputs**: an address range that leads to a target, to a middleware chain and a target, or to another
  interconnect. `.with(middleware)` adds middleware in front of the target, `.to(target)` names the target, and
  `.clocked_by(clock)` names the output's clock, the bus clock of its target.
- **Reach**: `.from([inputs])` on an output lists the inputs that reach it.
- **Error answer**: an address that no output decodes, or that the input doesn't reach, gets the interconnect's
  error answer, the default slave.
- **Arbitration**: each interconnect has an arbitration policy, a trait; round-robin and fixed priority come
  with the framework. The policy orders colliding actions on one output. Accesses that reach one model through
  different outputs in the same instant aren't arbitrated: they run in the order of their master ports in the
  machine description ([model](model.md#the-order-of-actions-in-one-instant)).

Every master declares its master ports through the trait `MasterPorts { type Port: PortIndex; }`: the core
(`CorePort { CAhb, SAhb, Eppb }`), the debugger, GPDMA (`GpdmaPort`), and ICACHE (`IcachePort`); a transfer master
reuses it ([transfers](transfers.md#transfermaster)). The description gets the handle `x.port(p)` of every
implementor, such as `cpu.port(CorePort::CAhb)` or `gpdma.port(GpdmaPort::P0)`. The core model declares its
private part itself: SAU, IDAU, and MPU on its ports, and the private peripheral bus (PPB). The internal PPB
(NVIC, SCB, SysTick) answers inside the core; the external PPB leaves the core on `CorePort::Eppb`, the M33's
external PPB interface, which a board wires like any other master port. At build, the framework
walks the graph into one middleware list per pair of master port and target. Overlapping outputs are a
`BuildError`; a target at two outputs is an alias; an unattached master port is listed as unconnected.

An excerpt of the STM32U585 machine description, simplified:

```rust
let matrix = BusMatrix::new();                      // round-robin (RM0456 r7 §2.1)
let c_ahb = matrix.input(cpu.port(CorePort::CAhb)).with(icache.code());
let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
let dma0 = matrix.input(gpdma.port(GpdmaPort::P0));
let dma1 = matrix.input(gpdma.port(GpdmaPort::P1));
let refill = matrix.input(icache.port(IcachePort::Refill));

matrix.output(FLASH).with(icache.flash_observer()).to(&flash).clocked_by(rcc.hclk())
    .from([c_ahb, refill, dma0, dma1]);             // S-AHB never reaches FLASH
matrix.output(SRAM1).with(ramcfg.s1()).to(&sram1).clocked_by(rcc.hclk())
    .from([c_ahb, s_ahb, refill, dma0, dma1]);
let apb1 = Bus::new();
matrix.output(APB1).to(&apb1).from([s_ahb, dma0, dma1]);  // C-AHB doesn't reach APB1: error answer
apb1.output(USART2).with(gtzc1.apb1()).to(&usart2).clocked_by(rcc.pclk1());
let eppb = Bus::new();                              // the core's external PPB, outside the matrix
eppb.input(cpu.port(CorePort::Eppb));
eppb.output(DBGMCU).to(&dbgmcu);
```

```text
 cpu C-AHB ────► [ICACHE code] ──┐
 cpu S-AHB ──────────────────────┤                ┌─► FLASH ─► [ICACHE flash_observer] ─► flash
 GPDMA port 0 ───────────────────┼─► BusMatrix ───┼─► SRAM1 ─► [RAMCFG s1] ─────────────► sram1
 GPDMA port 1 ───────────────────┤                └─► APB1 ──► Bus apb1 ─► [GTZC1 apb1] ► usart2
 ICACHE refill port ─────────────┘
```

Boxes in brackets are memory access middleware at a position. ICACHE sits on the C-AHB input, so only the core's
fetch path passes it, and as an observer in front of FLASH; RAMCFG and GTZC1 sit on outputs, in front of their
targets, for every master that reaches them. The core's system bus (S-AHB) doesn't reach FLASH, and C-AHB doesn't
reach APB1. The build turns this graph into lists such as C-AHB to flash: ICACHE at `code`, ICACHE at
`flash_observer`, then flash; GPDMA port 0 to USART2: GTZC1 at `apb1`, then USART2. Limits: contention between
masters on one target isn't modeled, only colliding actions; interconnects are in order; caches aren't coherent.

## Caches
A cache, such as ICACHE or DCACHE1, is one model with three roles: memory access middleware on its master input,
a transfer master whose transfers are the line refills on its own refill port, and a register target. As
middleware it implements `MemoryCacheMiddlewareMut`, the only trait whose request step returns a `CacheRoute<M>`:
every `Route<M>` (through `From`: `Route::pass().into()`), or `CacheRoute::bypass()`. `Route<M>` itself has no
bypass.

`CacheRoute::bypass()` on a read answers with the target's content passed through the pure data transforms behind
the cache, the response steps of `MemoryAccessMiddleware` (behind OTFDEC, the decrypted word; an interleave). It
skips everything else behind the cache: acting middleware (flash security with its hide protection area HDP, the
watermark and block-based memory protection controllers MPCWM and MPCBB, the RAMCFG erase stall), latencies, and
refusals. Those apply to the refill, which runs the whole path. A latency of a hit comes only from
`.after(latency)`. A refusal that changes after a fill doesn't reach the hits on the filled line, as on the chip;
the cache model warns ([Cache contents](#cache-contents)).

`CacheRoute::bypass()` on a write, a write hit of a write-back cache such as DCACHE1, stores the data into the
target directly, without the middleware behind the cache, which it skips as a read does. Memory is therefore
always current; where the chip's memory would still hold the old data (a DMA read under a dirty line), the cache
model warns ([Cache contents](#cache-contents)).

The machine build checks every position of a cache middleware statically, else it fails with a `BuildError`: every
target behind it must be a memory component or a derived memory page (middleware between may act), and behind a
write-back cache position no pure middleware may transform data, because a bypassed write can't pass a transform
backwards.

Its request step:

| State of the line | Route |
|---|---|
| hit | `CacheRoute::bypass().within(line)`; the framework records the use, the model writes nothing |
| miss | an action that starts the refill, then `Route::answer(Reply::stall_until(word_ready, true))` |
| filling (hit under miss), the word arrived | `CacheRoute::bypass()`, or `Route::answer(Reply::err(e))` for a refused word |
| filling (hit under miss), the word not yet arrived | `Route::answer(Reply::stall_until(word_ready, true))` |

A miss writes the cell that makes `transfer()` form the refill ([Transfers](transfers.md)). The refill reads the
line's words, critical word first, with `writes() = None`. The refill's `on_error` answers a refused word with
`OnError::Continue`: the cache keeps the error per line word, and the rest of the line continues. The stalled access
repeats when its word arrives and bypasses, or answers the kept error of a refused word (RM0456 r7 §8.6). With
ICACHE in dual master mode the refill is an ordinary transfer that runs in parallel.

```rust
impl MemoryCacheMiddlewareMut<Armv8mAhb5> for Model {    // ICACHE
    const LINE_BYTES: u32 = 16;                         // the framework records uses per line
    type Position = IcachePosition;                     // Code, FlashObserver

    fn request(&mut self, fx: &mut Effects, pos: IcachePosition, req: &Request<Armv8mAhb5>)
        -> CacheRoute<Armv8mAhb5>
    {
        if pos == IcachePosition::FlashObserver {
            self.observe_write(fx, req);                // a write under a valid line: a warning
            return Route::pass().into();
        }
        let line = self.line_of(req.addr());
        match self.line_state(line) {
            LineState::Valid => CacheRoute::bypass().within(self.line_range(req.addr())),   // no model write
            // the repeat after the stall; only a filling line reads the refill's progress, so a hit's place
            // stays memoized per line
            LineState::Filling if fx.value(&self.word_ready(req.addr())) => match self.refused(req.addr()) {
                Some(e) => Route::answer(Reply::err(e)).into(),                 // the error the refill kept
                None => CacheRoute::bypass(),
            },
            LineState::Filling => Route::answer(Reply::stall_until(self.word_ready(req.addr()), true)).into(),
            LineState::Invalid => {
                self.start_refill(fx, line, req.addr());
                Route::answer(Reply::stall_until(self.word_ready(req.addr()), true)).into()
            }
        }
    }

    fn block_latency(&self, pos: IcachePosition, known: &KnownAccesses<Armv8mAhb5>) -> BlockAnswer { /* .. */ }
}
```

### Per-block checks
A cache checked per access would make every fetch a call. `block_latency` answers for a whole block of the
just-in-time compiler (JIT) instead:

```rust
pub enum BlockAnswer {
    Miss,                       // the execution's accesses go through the request step
    Hit,                        // a hit: no wait states, no model call
    HitCounted,                 // a hit the framework also counts, while the cache's monitors are on
    Uncached,                   // the cache takes no part: the block carries no check and no record
}
```

`KnownAccesses` holds a block's fetch ranges and its constant-address loads, with their attributes. The framework
memoizes `block_latency` like any view. For `Uncached` the block carries no check and no record, and a change of the
answer translates the blocks of the cache's range again; otherwise, per execution of the block it checks the memo
and, for `Hit` or `HitCounted`, answers without a model call. `Miss`, and every access with an address known only
at run time,
goes through the request step. The framework records the block executions (their instants, and with the cache's
monitors on, their count) per line of `LINE_BYTES`, and every per-access hit, in the snapshot; the model never
writes them and never sees a block. A `MemoryCacheMiddlewareMut` implementer gets two generated, tracked methods,
both taking `&mut self`, so only actions read them:

- `self.last_used(addr) -> Option<LastUse>`: the last use of the line holding `addr`. `LastUse` is opaque and
  ordered (`Copy + Ord`); a miss chooses its victim by comparing uses.
- `self.recorded_hits() -> u64`: the hits of `HitCounted` blocks and every per-access hit. A monitor register
  that reports them is a read action (`#[read(HMONR)] fn hmonr(&mut self) -> u32`).

### Cache contents
Cache contents aren't modeled. A hit returns the current content of the place behind the cache, so correct
firmware sees the same result as on the chip. Holding data would need an observer on every write of every master,
break the JIT's direct memory reads, and grow snapshots. The cases where the chip would return stale data are
warnings of the cache model (`fx.warn`), listed in its spec: a read under a line another master wrote without an
invalidate, a DMA read under a dirty line without a clean, code from programmed flash without `CACHEINV`, and a hit
on a line whose place behind the cache refuses the access since the fill.
