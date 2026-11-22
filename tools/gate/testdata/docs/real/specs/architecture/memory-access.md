# Unified memory access: static element stacks and a learned engine cache

Status: built (sim-types `mem.rs`; sim-periph `element.rs`, `front.rs`; sim-machine `stack.rs`, `cache.rs`,
`route.rs`, `watch.rs`, `grants.rs`). Decisions marked **[D]** are the human's, not reopened; the answers to
Q1-Q8 are in §9. This design replaces the layer chain, dynamic layers, observer taps, the separate MMIO route cache
and the direct memory path with the own-grant rule. The old-to-new mapping and the build plan are in
specs/archive/reviews/2026-10-30-memory-access-migration.md.

## 1. Summary
- **Path = a static stack per placement [D].** Structure is fixed at build; element state changes at run time.
  No attach/detach at run time. DWT watchpoints and profiling are elements present from build.
- **Elements are components [D]:** models in slots with ports, timers, register windows and handlers. They act
  outward only through their declared output ports. Pure path elements (`ApbBridge`) are models without registers.
- **Capabilities, one trait each [D]:** `Translate` (rewrite the request), `Guard` (may end the access),
  `Timing` (delay), `Reconcile` (make lazy target state exact), `Target` (answers; the end of every stack),
  `Shape` (change the response), `Observe` (sees the final access, changes nothing it reads).
- **Walk order [D]:** Translate -> Guard -> Timing -> Reconcile -> Target -> Shape (reverse) -> Observe. The
  framework drives the walk; no element owns a `next` [D].
- **Key [D]** `{ range, width, kind, attrs }`, `Kind = Load | Store | Fetch`. `Request.at` is `SimTime` [D].
  `Attrs` has neutral kinds only: privilege level, security domain, debug, master, access kind [D Q1].
- **Recorded dependencies [D Q1]:** capability methods see the request through `Req`. Its attribute accessors record
  which kinds the answer read. The framework keys the cache entry on that set. Authors write no `varies` field.
- **Learned answers [D]:** every capability method returns its answer and how long the engine may keep it:
  `Cacheable<T> { value, until, within }`; `Target` returns `Lease<T> { cacheable, storage }`.
  `Until { Once, Change, Forever }`. `within: None` = the whole placement. No `fixed_*` methods, no speculative
  accesses [D]. `Timing` answers `Delay { Add, Total }` [D Q4].
- **Generations [D]:** handlers and input commits bump the element's generation (kept by the framework).
  Bumps are automatic only; no manual or ranged bumps [D Q2]. Invalidation is lazy: dependent entries become slow,
  the next access learns again.
- **Master-side elements [D Q3]** (ICACHE, DCACHE, CPU-only aliases) sit on the master's bus connection.
- **One engine cache [D]:** the engine learns entries on the slow path. JIT page bits, the MMIO route cache and the
  DMA direct path become three views of it. The JIT bakes nothing element-specific into code.
- **Debugger probe = a bus master with `Attrs.debug` [D].** `read_memory` stays for tooling only.

## 2. Types, traits, derive, stacks

### 2.1 Key, request, answers (sim-types / sim-periph)
```rust
pub enum Kind { Load, Store, Fetch }                     // direction; Attrs.kind keeps Data/Fetch/Stack/Vector
pub struct Key { pub range: Range<u32>, pub width: Size, pub kind: Kind, pub attrs: Attrs }  // element coords
pub struct Attrs { pub privilege: u8, pub security: Domain, pub debug: bool, pub master: MasterId, pub kind: AccessKind }
pub struct Domain(pub u8);                               // security domain; neutral, no Cortex-M names [D Q1]
pub struct Request { pub key: Key, pub data: Option<u32>, pub at: SimTime }
pub struct Req<'a> { req: &'a Request, read: Cell<AttrSet> }   // what answering methods see [D Q1]
impl Req<'_> {
    pub fn addr(&self) -> u32; pub fn dir(&self) -> Kind;          // always in the key, mark nothing
    pub fn privilege(&self) -> u8; pub fn security(&self) -> Domain; pub fn width(&self) -> Size;
    pub fn master(&self) -> MasterId; pub fn debug(&self) -> bool; pub fn kind(&self) -> AccessKind;
    pub fn data(&self) -> Option<u32>; pub fn at(&self) -> SimTime;  // see the rule below
}
pub struct AttrSet(u8);   // one bit per kind: privilege, security, width, debug, master, kind
pub enum Delay { Add(SimDuration), Total(SimDuration) }  // [D Q4]
pub enum Until { Once, Change, Forever }
pub struct Cacheable<T> { pub value: T, pub until: Until, pub within: Option<Range<u32>> }
pub struct Lease<T> { cacheable: Cacheable<T>, storage: Option<HostSpan> }   // composition, no Deref [D]
impl<T> From<Cacheable<T>> for Lease<T> { /* storage: None */ }
impl<T> Lease<T> {
    pub fn stored(value: T, until: Lasting, within: Option<Range<u32>>, span: HostSpan) -> Self;
    pub fn cacheable(&self) -> &Cacheable<T>;
    pub fn storage(&self) -> Option<&HostSpan>;
}
pub enum Lasting { Change, Forever }   // storage cannot be built with Once: "Once + storage" is unrepresentable
pub struct HostSpan { region: RegionId, offset: u32, len: u32 }   // bytes of a guest-memory region, no pointer
```
- `Attrs` kinds are neutral [D Q1]. `privilege` is a level, 0 = most privileged. Cortex-M uses 2 levels
  (privileged 0, unprivileged 1) and 2 domains (Secure, Non-secure); RISC-V M/S/U would use 3 levels. `width`
  stays in the `Key` [D] but is recorded like an attribute.
- Each attribute accessor ORs its kind into `read` (one OR per read, slow path only). The framework takes the union
  over the whole walk and stores it in the entry (§3.1). Address and direction are always part of the key; reading
  them marks nothing.
- Rule for every answer with `until != Once`: it depends only on the `Key` and the element's state, not on
  `data` or `at`. `within` is in the element's own coordinates; the framework maps it back through the Translates
  in front (aliases, bank swap) and intersects all answers of the walk.
- `HostSpan` names bytes of a machine-owned memory region (RAM, flash array, an external memory buffer). The engine
  resolves it to a host pointer inside its existing unsafe module (runtime/memory.rs). No raw pointer crosses the
  crate border, so no new unsafe [D Q7].

### 2.2 Capability traits
```rust
pub trait Translate { fn translate(&self, req: &Req) -> Cacheable<Rewrite>; }
pub enum Rewrite { Same, To { addr: u32, width: Size, data: DataOp } }   // alias, remap, bank swap, widening
pub enum DataOp { Same, Replicate }                                      // ApbBridge: byte/half into every lane

pub trait Guard {
    fn check(&self, req: &Req) -> Cacheable<Verdict>;
    fn refused(&mut self, _req: &Request, _v: Verdict) {}   // a handler: raise an event via output ports [D]
}
pub enum Verdict { Pass, Fault(BusError), Silent }         // Silent = read 0, write ignored (STM32 off-rule)

pub trait Timing { fn delay(&self, req: &Req) -> Cacheable<Delay>; }   // signature [D Q4]

pub trait Reconcile {
    fn pending(&self, req: &Req) -> Cacheable<bool>;
    fn reconcile(&mut self, req: &Request, bus: &mut dyn Bus);   // a handler: catch up, go exact
}
pub trait Target { fn access(&mut self, req: &Req) -> Lease<Response>; }
pub trait Shape { fn shape(&self, req: &Req) -> Cacheable<Reshape>; }
pub enum Reshape { Same, Lanes { shift: u8, mask: u32 } }   // ApbBridge: the addressed lanes of the word

pub trait Observe {
    fn interest(&self, req: &Req) -> Cacheable<bool>;
    fn observe(&mut self, seen: &Seen);    // a handler in the access instant; Seen = issued request + response
}
```
- Each cacheable question is a `&self` method. Each effect is a separate `&mut self` handler that the framework
  runs with the normal after-handler work (outputs, timers; host.rs:353-374). So a cached `Fault` still raises its
  IAC event every time (`refused`), and a cached "interested" still calls `observe`.
- Answers are data (`Rewrite`, `Verdict`, `Reshape`, `Delay`), so the engine can store and compose them.
- Answering methods take `&Req` [D Q1]; the handlers (`refused`, `reconcile`, `observe`) see the plain request.

### 2.3 `#[derive(Element)]`
- Stable Rust cannot ask "does `X` implement `Guard`?" in generic code (no specialization). The derive runs for a
  concrete type, where the inherent-impl probe works (the technique of the `impls` crate): an inherent associated
  item with a `where X: Guard` bound wins over a blanket trait fallback.
```rust
#[derive(Debug, Serialize, Deserialize, Peripheral, Element)]
pub struct Gtzc1Tzsc { /* .. */ }
impl Guard for Gtzc1Tzsc { /* .. */ }
// generated:
impl __private::Element for Gtzc1Tzsc {
    const CAPS: Caps = Caps { guard: <Probe<Self>>::GUARD, translate: <Probe<Self>>::TRANSLATE, /* .. */ };
    fn __guard(&self, r: &Req) -> Option<Cacheable<Verdict>> { <Probe<Self>>::guard(self, r) }
    fn __guard_refused(&mut self, r: &Request, v: Verdict) { <Probe<Self>>::guard_refused(self, r, v) }
    // .. one shim pair per capability; the fallback returns None / does nothing
}
```
- Implementers write only the traits [D]. The framework skips a capability with `if E::CAPS.guard` (const-folded).
- Limits: a generic element type (`X<T>`) resolves the probe without knowing `T` and gets `false`. So the derive
  refuses generics unless the struct lists its capabilities (`#[element(guard, timing)]`; the listed traits are
  then required by a bound). Compile tests (`crates/sim-machine/tests/compile`) cover the probe for consts and for associated functions;
  fallback if functions do not resolve: the attribute list for all elements.
- An element with no capability is a build error.

### 2.4 Stacks: segments, targets, placement
- **Topology elements sit on spaces and segments [D]:**
```rust
let cpu_bus = BusMaster::of(&cpu).segment(u585::CODE).with(&icache).only(PPB); // master-side elements [D Q3]
let sysbus = AddressSpace::new().observe(&dwt).master(cpu_bus);                // observe and master before segments
let apb2 = sysbus.segment(u585::APB2).with(&apb2_bridge);                      // Segment<With<ApbBridge, With<Dwt>>>
let sram = sysbus.segment(u585::SRAM1_3).with(&gpdma1).with(&lpdma1);          // DMA Reconcile on every RAM it can write [D]
usart1.at(apb2.window(u585::USART1));                                          // Placement<.., Window<Usart>>
sram1_3.at(sram.addr(0x2000_0000));
```
- Builder API (human 2026-10-29 m2b-master-stacks): `.with(&element)` appends one element on spaces, segments,
  `BusMaster` and the harness; no tuples, no closures, no end step. `observe` takes only `Observe` elements.
  `only(range)` makes a range reachable by that master only (the PPB for the CPU); memory never lies in an `only`
  range (`BuildError::Segment`). Observe and master come before segments and placements: a wrong order is a compile
  error (typestate). The framework puts its `Watch` behind every stack (a framework-built Observe step, not an element).
- **Master-side elements [D Q3]:** ICACHE, DCACHE, the ICACHE remap and the CPU-only SRAM C-bus alias attach to
  the master's bus connection. Each master has its own stacks (master elements ++ space elements ++ segment
  elements ++ target) in its own per-master table (table.rs, system.rs). Other masters never see them.
- **Target elements come from the model's derive [D]:** a model with registers yields the `Window<M>` target (sim-machine
  `stack.rs`). The window holds a `Gate { line, off }` (sim-periph `gate.rs`, a plain struct: the model's bus-clock
  line from `#[bus_clock(off)]` and its `GateOff` rule) and answers by the register-policy decoding of
  `PolicyLayer::of::<M>()` (bus_policy.rs), the access check, `RazWi`, the policy warnings and the model's register
  functions. While the clock is off, the learned answer is `Answer::Fault` or `Answer::Silent` by the off-rule, and
  the entry depends on the gate's slot. A `MemoryBlock` yields the `Ram`/`Rom` targets (`Answer::Host` with a delta).
  Targets implement the crate-private `End` trait of `stack.rs`. The public `Target` trait, `Lease` and `HostSpan`
  (sim-types `mem.rs`, sim-periph `element.rs`) are defined for elements, and no machine target returns a `Lease`
  yet. Memories are not gated in v1.1 (SRAMxEN, BKPSRAMEN; §4, [D Q6]).
- **Type assembly:** handles carry their element list as a named type-level list (`With<E, R = Bare>`). `with`
  and `at` append (`Appended<F, E>`), so a placement's type is `Stack<Front, T>` with `Front` = space elements ++
  segment elements ++ the model's front elements. Each list entry is an `ElemRef<E>` (a slot index, typed). Elements do not
  own each other; the stack only names slots [D].
- **Forwarding into another space (designed, not built)** (OCTOSPI/HSPI/FMC memory-mapped, §4): the placement's target is the framework
  target `Forward(space)`. After Reconcile the framework looks the translated address up in that space and walks
  its placement's stack; the outer Shape and Observe unwind after it. One extra table lookup per space hop.
- **One dispatch per table entry [D]:** the builder boxes each placement once as `Box<dyn Path>` in the flattened
  per-master table (`Table`, table.rs). `Stack<F, T>: Path` is monomorphized; inside it every element call
  is static. The walk borrows each element from the slot table with a `TypeId` check (no unsafe; ~3 Ir per element,
  paid only while learning, not on a cached hit). The slot rule stays: an element out of its slot answers `Denied`.
- **Board files (v2) [D]:** a registry of pre-built stack types for the common shapes, plus a generic fallback
  `DynStack` (a `Vec` of boxed element shims, one dispatch per element). Not built.

### 2.5 The walk (framework, `Path::access`)
1. Translate phase, front to back: compose `Rewrite`s; track the composed `within`, the dependency list and the
   recorded `AttrSet` (every later phase adds to them too).
2. Guard phase: the first non-`Pass` verdict ends the walk (run `refused`, then Shape/Observe of the elements already
   passed). `Silent` answers 0 / ignores the store.
3. Timing phase [D Q4]: the delay is the `Total` closest to the master plus the sum of the `Add`s between it and
   the master; with no `Total`, the sum of all `Add`s. Elements behind that `Total` add nothing.
4. Reconcile phase: for each element with `pending == true`, run `reconcile` (a handler, may master the bus: a
   catch-up). Its own beats are not pending for the writer itself (machine-description.md §4a).
5. Target: `access`, or `Forward`. Then Shape in reverse; then Observe (`interest`, `observe`).
6. Result: the response plus a `Learned { answer, cycles, within, deps, attrs, until }` that the caller may keep (§3).
- Nested accesses stay impossible (machine-description.md §4 type rule): `reconcile` masters the bus only for the
  writer's own catch-up, as `catch_up` does (host.rs, instance.rs).

### 2.6 Generations
- `System` keeps `gens: Vec<u32>` per slot. A bump happens after a non-pure handler of an element and on an input
  commit (a clock change included) [D] that changes the element. Bumps are automatic only [D Q2]: no manual and
  no ranged bumps. GPDMA1/LPDMA1 bump on every grant change like any element, so a grant change
  invalidates every entry that depends on the writer. Manual bumps come back only if a measurement shows too much
  penalty, and then as a question for the human.
- The harness (`PeripheralHarness`) does not gate on the bus clock: gating is a machine concern (`Gate<M>`, §2.4), so an
  L3 test of a model alone sees no off-rule answer (human 2026-10-29 harness-gate (b)).
- A bump costs O(entries that depend on it): a reverse index slot -> (entry ids, ranges) marks them slow (§3.3).

### 2.7 Rust constraints
- Stable only, no specialization: capability detection by the derive probe (§2.3), dispatch via `CAPS` consts.
- No new unsafe: `HostSpan` is an id, resolved in sim-engine's existing unsafe runtime; elements are borrowed from
  the slot table with `downcast_mut` (TypeId compare). Register storage leases would need pointers into model
  state, so they are out [D Q7]: `storage` only for guest-memory regions; plain registers use `Call` entries.
- Type-level lists make long type names and some compile time per board; one `Path` instance per distinct
  (front, target) type, not per placement (100 Stub windows behind one bridge share one type).

## 3. The engine cache

### 3.1 Entry
| field | content |
|---|---|
| range | master addresses the answer holds for: placement ∩ every `within`, mapped back through the Translates |
| key class | address and direction always; plus the values of the kinds in the recorded `AttrSet` [D Q1] |
| answer | `Host { region, delta }` (storage) \| `Call { path, offset, access, reshape }` (a learned route) \| `Fault(e)` \| `Silent` |
| cycles | master cycles, `ceil(delay / master period)`, delay by the rule of §2.5 [D Q4], computed once at fill [D] |
| deps | up to `MAX_DEPS` (8) `(slot, gen)` of the elements that answered `Change`, plus the master clock's generation if cycles > 0 |
- Any `Once` answer in the walk: nothing is kept. More than 4 deps: nothing is kept (counted, `Counters`).
- Recorded `AttrSet` [D Q1]: empty -> the entry may go into the page-table view. Not empty -> a keyed entry per
  value of the recorded kinds, or nothing is kept if the keyed view cannot key on a recorded kind (counted).
- `Forever` answers add no dependency; `Change` answers add one.

### 3.2 Three views of the one cache
| view | what it holds | replaces |
|---|---|---|
| CPU page tables (load and store table, memory.rs) | entries with a `Host` answer, cycles 0, an empty `AttrSet`, covering the whole 4 KiB page: page fast. Otherwise the page's machine bit (`SLOW_ACCESS`; `SLOW_STORE` in the store table) is set | page bits from the former observer state's page-bit rule, `refresh` (host.rs:163) |
| CPU keyed entries (256, direct-mapped by word address and direction) | `Call`, `Fault`, `Silent` and sub-page `Host` answers, key = (addr, direction, values of the recorded kinds) | MMIO route cache (`RouteCache`, `System::route_of`, system.rs:757) |
| per-master page entries (non-CPU masters; e.g. 64 direct-mapped by page and kind) | `Host` answers for that master | direct memory path (`MachineHost::fast`, host.rs:480) and own-grant rule (host.rs:496-529) |
- The CPU's core bus (stacking, vectors, `CoreBus`) keeps using the CPU page tables.
- Per-master entries mean another master never uses the CPU's page bits. There is no "identical memory maps"
  assert and no non-CPU tap counter.

### 3.3 Invalidation
- On a bump of slot `s` (automatic, whole element [D Q2]): the reverse index gives the dependent page entries and master
  entries; the engine sets their pages slow (`Engine::set_page_bits`, `BusCx::set_page_bits`, which also ends the
  block, jit-memory.md §7) and clears the master entries. Keyed entries are swept the same way (built and judged equivalent to a check on each hit): every kept
  entry is registered in the reverse index (§2.6) under each of its deps, a bump moves the dependent entries to the stale list,
  and a hit compares nothing. `Route.cycles` is 0 until the first Timing element of the walk.
- Baked loads keep their mechanism: a page that turns slow invalidates exactly the blocks indexed on it and joins
  the sticky set (jit-memory.md §7).
- The next access to a slow page misses, walks the stack and learns again. A page whose answer is lasting again
  (e.g. a grant ended) becomes fast again at that learn.
- Snapshot: the cache, the generations and the page bits are not part of it, and there are no layers to save (the
  stacks are fixed at build). A restore goes through the one funnel `System::tables_changed` (also the cache's
  switch): the cache forgets every entry and dependency (`RouteCache::clear`, `Cache::clear`) and every page of
  guest memory learns its page view again at once. A kept entry or fast page would outlive the state it was
  learned from. The restore itself is A-machine-2 S2; it calls the funnel after replacing the slots.

### 3.4 JIT and interpreter
- The inline page test is unchanged (`entry & mask == 0`, `host = addr + entry`). The JIT and the interpreter read
  the same tables, so `interpreted`, `jit` and `hybrid` stay equivalent.
- Nothing element-specific is baked [D]: host deltas and cycles are entry data. Baked constant-address loads bake
  the host delta, registered in the per-page index.
- Timed pages (cycles > 0): data accesses: the page is slow; the slow path applies the entry's cycles and returns
  them to the trampoline, which adds them to the block's cycle position (new: a stall-cycle return of the slow-path
  call). Fetch: translation reads the fetch entry (`Env::translate`), adds its cycles per fetched line to the block
  cost, and registers the block on the page like a baked load. No element returns cycles > 0 in v1.1
  (crates/sim-periph-stm32/spec/flash/spec.md:14), so this path is built only with the first timed element.
- `Request.at` comes from the run clock (`System::access_time`, mmio-fuse.md §3.1).

### 3.5 Determinism
- The cache changes only the path, never the answer: an entry is used only where every element promised the same
  answer. Free-running and lockstep give identical traces; hybrid background translation can change only the path.
- Switches: `Machine::set_access_cache(false)`: every access walks its stack. `set_route_cache` and `set_direct_mem`
  are the switches of their views.
- Differential tests: S1-S4, `tim_dma`, `deferred_writers`, the route-cache and direct-mem props with the cache on
  and off: identical output, memory, interrupts and tier-independent counters.
- Audit: `Machine::learned_entries` shows every live entry (`LearnedEntry`). A test compares each with a fresh walk
  for every access that agrees with the entry on its recorded kinds (route_tests.rs
  `every_live_entry_is_what_a_fresh_walk_gives`). A difference is a missing bump or an attribute read outside
  `Req` (a model bug). There is no run-time audit switch.

## 4. Full-SoC check against RM0456 (r7; page = printed = PDF page)
| feature (RM fact) | element: capability | until / within |
|---|---|---|
| FLASH read latency: LATENCY wait states by HCLK and VCORE [§7.3.3 p.295-296 Table 54] | FLASH model on the flash segment: Timing (LATENCY x HCLK period) | Change (ACR write, HCLK commit) |
| PRFTEN prefetch, only with wait states [§7.3.3 p.296] | FLASH Timing (refines the fetch delay) | Change |
| Read of a bank during program/erase stalls the bus [§7.3.5 p.298] | FLASH Timing: delay until BSY clears | Once while BSY |
| Flash programming: quad-word via write buffer, PG, PGSERR if PG = 0, SIZERR, PGAERR [§7.3.7 p.300, §7.3.9 p.302] | flash array Target: loads -> storage (Change); stores -> FLASH programming logic; the array is written through a declared memory output port (`GuestMem::write`, code-write detection, jit-memory.md §3) | loads Change, stores Once |
| WRP: two areas per bank, WI + WRPERR [§7.6.1 p.315, §7.7 Table 69 p.326] | part of the programming Target (stores are Once anyway) | Once |
| HDP: HDPx_ACCDIS denies fetch/read/write/erase; TZEN = 1 only [§7.5.3 p.310; §3.5 p.162 deactivated with TZEN = 0] | FLASH Guard (TZEN = 1: RAZ + illegal access event, fetch bus error, Table 68 p.325) | Change, within = HDP pages |
| RDP level 1 with intrusion (debug detected): flash read bus error [§7.7 Table 69 p.326] | FLASH Guard on its intrusion state | Change |
| Bank swap: SWAP_BANK moves the banks; attributes follow the bank [§7.5.8 p.313]; applied at option-byte load [§7.4.2 p.308] | FLASH Translate on the flash segment | Change, within = bank |
| ICACHE on the C-bus only, code region 0x0-0x1FFF_FFFF [§2.1.1-2.1.2 p.131-132, §8.4.6 p.370] | ICACHE, master-side [D Q3]: Timing only [D]; hit = `Total`, miss or disabled = `Add` [D Q4]; no ports to FLASH | Change (CR) |
| ICACHE remap: up to 4 regions, code alias -> external memory 0x6000_0000-0xAFFF_FFFF, also with the cache disabled [§8.4.6-8.4.7 p.370-371] | ICACHE: **Translate** on the CPU's code region (a master-side segment [D Q3]) | Change, within = 2 MB region |
| DCACHE1 on the CPU S-bus for external memories [§2.1.4 p.132] | DCACHE: Timing only (`Total`/`Add` as ICACHE), master-side [D Q3] | Change |
| GTZC TZSC: secure/privileged per peripheral; unprivileged access to a privileged resource RAZ/WI, no bus error; unprivileged fetch bus error [§5.4.2-5.4.3 p.201] | TZSC Guard on the peripheral segments (`Verdict::Silent` / `Fault`); reads `req.privilege()`, `req.security()` | Change, within = window; keyed [D Q1] |
| MPCBB: 512-byte blocks, 32-block super-blocks; reset 0 = nonsecure unprivileged with TZEN = 0 [§5.4.4 p.203, §5.4.6 p.203-204] | MPCBB Guard on SRAM placements; reads privilege/security only for blocks that need it | Change, within = run of equal blocks |
| MPCWM: watermark sub-regions A/B for FSMC, OCTOSPI1/2, HSPI1, BKPSRAM; not accessible, nonsecure unprivileged with TZEN = 0 [§5.4.3 p.201-202, §5.4.6 p.204] | MPCWM Guard on those placements | Forever with TZEN = 0 |
| Illegal access events -> TZIC -> GTZC_IRQn, TZEN = 1 only [§5.4.5 p.203, §5.5 p.204] | `Guard::refused` raises the event through an output port to TZIC [D] | effect, every refusal |
| OCTOSPI memory-mapped: FMODE = 11; the device is seen as memory with latency [§28.4.15 p.1073]; AHB slave error when not memory-mapped, address beyond the device, abort [§28.4.17 p.1075]; regions 0x9000_0000 / 0x7000_0000 [§2.3.2 p.141-144] | OCTOSPI element: Guard (FMODE, size; a wrap burst reads `req.width()`), Timing, Translate (offset); Target `Forward(octospi.device_space())` | Change (CR) |
| HSPI1, FSMC memory-mapped (same pattern) [§2.1.2 p.131, §2.1.5 p.132] | as OCTOSPI | Change |
| SRAMxEN / BKPSRAMEN / FLASHEN clock enables [§11.8.29-11.8.30 p.553-556]; FLASHEN only in power-down | not modeled in v1.1 [D Q6]; the off-rule is decided when a firmware needs it | - |
| BKPSRAM write protection until DBP is set [§10.4.7 p.409] | PWR Guard on the BKPSRAM placement (stores) | Change |
| AHB/APB bridge: 8/16-bit access becomes 32-bit, data duplicated [§2.1.12 p.133] | `ApbBridge`: Translate (`To { Word, Replicate }`) + Shape (`Lanes`) | Forever |
| Peripheral bus clock off: access not supported [§11.4.24 p.503] (model: RAZ/WI, RCC-054-board-clock-wiring) | the window's `Gate` and `GateOff`: `Answer::Silent` or `Fault` | Change (commit) |
| Debug AP: AP_CSWR PROT[3:0] privilege, PROT[6] secure transfer [§75.4.1 p.3515]; secure debug needs secure transactions [§75.2.6 p.3502] | probe master: `Attrs { debug: true, privilege: from PROT[1], security: from PROT[6], .. }`; Guards read them via `Req` like any master | per access |
| PPB 0xE000_0000-0xE00F_FFFF inside the core (core-machine.md:21); fetch gives IACCVIOL (system-registers.md:195) | the core's private space: one placement, target `Window<CortexM>`; CPU and probe reach it, DMA does not | as any window |
| MPU / SAU: checked in the core before the bus (machine-description.md §4); SAU RAZ/WI with TZEN = 0 (tzen0.md §2) | not elements: core state, before `CoreBus` and the slow path | - |
- Settled by §9: CPU-only paths and aliases (ICACHE/DCACHE, SRAM C-bus alias 0x0A00_0000, memory-map.md §1) ->
  master-side segments (Q3); caches hiding downstream wait states -> `Delay::Total` (Q4); answers that vary with
  privilege or width (MPCBB, TZSC, OCTOSPI wrap-burst HSIZE) -> the recorded `AttrSet` (Q1); gated memory -> not
  in v1.1 (Q6).
- Bus contention is out of scope [D]; caches never hold stale data [D].
- The security domain matters only with TZEN = 1 (deferred.md "TrustZone"); with TZEN = 0 every access is
  nonsecure (tzen0.md §1).

### 4.1 Secure aliases with TZEN = 0
- RM fact: "Based on IDAU security attribution, the flash memory, system SRAMs, and peripherals memory space are
  aliased twice for secure and nonsecure states. The external memories space is not aliased" [§2.2 p.134]. This is
  stated for TrustZone enabled; the IDAU has no effect with TZEN = 0 [tzen0.md §2]. With TZEN = 0 the RM says the
  secure registers are RAZ/WI [§3.5 p.162, §3.5.7 p.169] but not what an access to 0x0C00_0000, 0x3000_0000 or
  0x5000_0000 does (tzen0.md §4 item 10: HW capture pending). Accepted specs assume the aliases exist
  (USART-001-register-windows, gpdma spec.md:59, tim spec.md:61, gpio spec.md:28, rcc spec.md:35, flash spec.md:22, icache spec.md:24).
- Built: every window of the board (RCC, GPIOA, USART1, TIM2-4, GPDMA1) is also placed at its secure alias,
  through the secure range of its bus (`board lib.rs`, `tests/secure_alias.rs`); memories refuse aliases
  (`BuildError::MemoryAlias`) until a firmware needs them. The probe reaches registers through the debug master
  (`Attrs.debug`, `DCRSR`/`DCRDR`, sim-gdb `target.rs`); the acceptance-boot stubs are placed with one
  `apbN.window(svd)` each when that branch lands.
- **Rule [D Q5] (one for all windows and memories):** each IDAU-aliased range (flash 0x0C.., SRAM 0x3..,
  peripherals 0x5..) is a second placement of the same stack: `sysbus.alias_segment(0x5000_0000.., &periph)`.
  With TZEN = 0 both aliases answer the same, attributes unchanged, no trace warning. External memories get no
  alias. Windows are aliased; memory aliases when a firmware needs them (they need JIT page entries that point two guest
  pages at the same host bytes and code-write detection on both). The TZEN = 0 HW capture (tzen0.md §4 item 10)
  settles it later.

## 5. Mapping from the old code
- The table that maps the old code (layers, `AccessPolicy`, dynamic layers, the own-grant rule, taps, the route
  cache, the direct path) onto this design, and the list of removed tests, are in
  specs/archive/reviews/2026-10-30-memory-access-migration.md.

## 6. Performance
| path (measured before the cache) | with the cache, budget | why |
|---|---|---|
| JIT/interpreter fast load/store (inline page test) | 0 | the test and tables are unchanged |
| S2-const MMIO: 648.5 Ir/access gate, after route cache -15.24 % (step 4) and inlining -13.5 % (mmio-fuse.md §12) | ±2 % | keyed entry hit + ≤ 2 dep compares (~4-6 Ir) replace the per-access tap/deferral/gate checks; one dyn call stays |
| IRQ stacking via `CoreBus`: direct path ~-4.6 k Ir/IRQ (est., machine-description.md §4) | 0 | same CPU page tables |
| DMA beat into memory: 50-80 Ir (est.) on the direct path; own beats in granted spans 150-170 Ir (dma-batch.md §8) | ~40-80 Ir both | per-master entry lookup (~10-15 Ir) + host access; own beats no longer take the own-grant detour |
| `machine/s3_dma`: 52.4 M -> 20.99 M Ir/iter after dma-batch step 1 (ops/archive/2026-10-30-dma-batch-1-reviewer.md) | ≤ +2 %, likely a few % less | own beats cheaper; a grant bumps the whole element (automatic only [D Q2]): a row to watch |
| learning (new cost): first access per page and key class walks the stack | ~0.5-2 k Ir per learn | `s4_startup` (14.76 M Ir/iter) touches a few hundred pages: up to ~+0.5 M (+3 %), the main risk |
| bumps (new cost) | O(dependent entries) | automatic bumps of chatty models (RCC, GPDMA registers, grants) on entries that depend on them; watch `s3_dma`, `s3_timdma` |

## 7. Build record
- Built in steps M1 to M7. The plan, the per-step status and the performance go criteria are in
  specs/archive/reviews/2026-10-30-memory-access-migration.md.

## 8. Risks
1. **Learning and invalidation cost.** First-touch learns (s4_startup) and bumps of chatty elements (RCC, GPDMA,
   clock commits) can cost more than build-time page bits. With automatic bumps only, a DMA grant
   invalidates every entry of the element. Mitigation: deps only on `Change` answers, counters (`CacheCounters`: learns,
   bumps), the go criteria of §6; `s3_dma` and `s3_timdma` are the rows to watch. Too much penalty: back to the
   human (manual bumps are not built [D Q2]).
2. **A missing bump gives a stale answer silently.** Mitigation: automatic bumps only [D Q2], the audit by structure (§3.5),
   cache-off differential runs. Known gap: an input commit on a path element other than a bus-clock gate bumps
   nothing; no such element exists in v1.1; the first one must bump in the input-commit path. The audit also catches an answer that reads an attribute outside `Req`.
3. **Type-level stacks on stable Rust.** The derive probe, long type names, compile time and runner text growth with
   many stack types; generic elements need the attribute list. Mitigation: the compile tests cover the probe; shared
   `Path` types per (front, target); runner text in the perf gate.
4. **Attribute-keyed answers leave the page table.** An element that reads `req.privilege()` on every access (TZSC,
   MPCBB) makes its pages keyed or uncached. Mitigation: read attributes only where the answer needs them; a
   dropped-by-attrs counter. v1.1 has no such element.

## 9. Decisions 2026-10-30 (human)
Also recorded in ops/archive/2026-10-30-memory-access-decisions.md. Marked **[D Qn]** in the text above.
- **Q1 (changed from the draft).** No `varies` field written by authors. Capability methods get the request through
  `Req`; its accessors (`privilege`, `security`, `width`, `master`, `debug`, `kind`) record which attribute kinds
  the answer read (one OR per read, slow path only). The framework puts the union into the entry: empty -> page
  table; otherwise keyed per attribute value, or not cached. Address and direction are always in the key and mark
  nothing. `Attrs` has neutral kinds: privilege `u8` level (0 = most privileged), security domain, width, debug,
  master, kind; nothing Cortex-M specific. (§2.1, §3.1-3.2)
- **Q2 (changed).** Automatic generation bumps only, after every handler or input commit that changes the element.
  No manual or ranged bumps for now. Manual bumps only if a later measurement shows too much penalty, and then back
  to the human. Rows to watch: `s3_dma`, `s3_timdma`. (§2.6, §6, §8)
- **Q3.** Master-only elements (ICACHE, DCACHE, ICACHE remap, CPU-only SRAM C-bus alias) attach to the master's bus
  connection: `BusMaster::of(&cpu).segment(range).with(&icache)`, then `space.master(..)`. Per-master stacks.
  `with` takes one element; no tuples (human 2026-10-29 m2b-master-stacks). (§2.4)
- **Q4 (changed).** `Timing::delay(&self, req: &Req) -> Cacheable<Delay>`, `enum Delay { Add(SimDuration),
  Total(SimDuration) }`. Access delay = the `Total` closest to the master + the `Add`s between it and the master;
  no `Total`: the sum of all `Add`s. ICACHE hit = `Total`; miss or disabled cache = `Add`. No ports between ICACHE
  and FLASH. (§2.5, §4)
- **Q5.** Every IDAU-aliased range is placed at both addresses as the same stack: windows are aliased, memory aliases
  when a firmware needs them. No trace warning. The TZEN = 0 HW capture (tzen0.md §4 item 10) settles it. (§4.1)
- **Q6.** No memory clock gating (SRAMxEN, BKPSRAMEN) in v1.1; the off-rule is decided when a firmware needs it.
- **Q7.** `Lease::storage` only for guest-memory regions; plain registers use the direct-call (route) entry; no new
  unsafe. (§2.1, §2.7)
- **Q8.** The Removed-test list of §5 is approved, each with a replacement on the new API in the same step where
  the behavior still exists; implementers confirm by grep. (§5)
