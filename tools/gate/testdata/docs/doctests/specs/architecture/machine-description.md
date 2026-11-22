# Machine description

Crates: `sim-machine`, `sim-machine-macro`, `sim-periph`, `sim-board`, `sim-board-stm32u585`,
`sim-board-armcm33`, `sim-svd`
Read first: [Core and machine](core-machine.md), [memory access](memory-access.md)

A machine is a Rust library. A description says what a machine is made of and how the parts are connected;
`Machine::build` flattens it, checks it, and creates the instances, and then drops it. The instances are what
runs: models in slots, memories as machine-owned buffers, and the core as the executor. The description is
plain Rust: a composite struct whose fields are its parts, wired in its constructor.

```text
 description (Rc handles, setup only)               machine (what runs)
 ┌──────────────────────────────────┐               ┌──────────────────────────────────────┐
 │ composite (#[derive(Composite)]) │               │ slot 0: core  ◄── Box<dyn Executor>  │
 │   Part<M>, Core<C>, MemoryBlock  │  Machine::    │ slots 1..n: Box<dyn Instance<..>>    │
 │   AddressSpace, segments         ├─────────────► │ guest memory (owned by the JIT)      │
 │   out.to(in), part.at(addr)      │  build        │ access tables: CPU, other masters    │
 │   PinPort, PinNet, HostPin       │               │ nets, clock lines, event queue       │
 └──────────────────────────────────┘               └──────────────────────────────────────┘
```

## Concepts
- **Description**: what exists and how it is connected, used once by `Machine::build`. Components are cheap
  handles (`Rc` inside), so locals can be wired and then moved into a composite; the cost is setup-only.
- **Instance**: what runs. Models are plain structs in a slot table, memories are machine-owned buffers, and the
  core runs in its executor; connections are compiled into tables. Instances hold no reference counts and no
  references to each other.
- **Component** (`Component`): a part or a composite. A part is a model (`Part<M>`), the core (`Core<C>`: its
  model plus the executor that runs it), a memory (`MemoryBlock`), or an address space (`AddressSpace`).
- **Composite**: a struct whose private fields are its parts (`#[derive(Composite)]`, from `sim-machine-macro`).
  Its constructor creates the parts as locals, wires them, and returns `Self { .. }`. Its public methods that
  return an inner part's port are its outer ports, such as a chip's pins.
- **Port**: a connection point of a part, selected from the model's generated port handles:
  `part.output(|p| p.irq)`, `part.input(|p| p.rx)`.
- **Address space** (`AddressSpace`): a description value for one bus, with its master, its segments, and the
  placements on it.
- **Segment**: a range of an address space with path elements in front of everything placed through it, such
  as the STM32 `ApbBridge` on an APB range.
- **Pin net**: the multi-party state net of pin ports (`PinPort`, `PinNet`, `HostPin`), resolved by the kind's
  `Resolve` implementation.
- **Executor**: what runs guest code; the machine holds one `Box<dyn Executor>`.
- **`BuildOptions`**: what a machine is built with besides its description: JIT options, debug probes, and the
  warning limit (`Machine::build_with`).

## How it works

### Describe
- Names are hierarchical, from the field names (`soc.usart1`). Each component has exactly one parent.
- Slot order follows the field order, depth-first; the core is slot 0. `Machine::find::<M>(name)` looks a model
  up by name at run time, and `Machine::model(handle)` gives it.
- Signals and bus: `out.to(input)` for every connection; the port types make a bus and signal mix-up a compile
  error.
- The CPU masters the system bus: `AddressSpace::new().master(BusMaster::of(&cpu).only(PPB))`. `.only(range)`
  keeps a range reachable by that master only (the PPB for the CPU). DMA masters such as GPDMA reach the space
  through the bus their timer handlers get (`bus: &mut dyn Bus`), from the table of the masters other than the
  CPU; they need no port.
- Placement is explicit: `part.at(space.addr(base))` or, for a register block, `part.at(space.window(w))`, where
  the window's size comes from the SVD. A further `.at(..)` is an alias; a memory cannot have one.
- `space.segment(range).with(element)` puts an element in front of everything placed through the segment;
  `space.with(element)` and `space.observe(element)` put one in front of every placement of the space;
  `BusMaster::of(&cpu).segment(range).with(element)` puts one on the master's own connection. Space elements and
  the master come first, then segments, then placements: a wrong order does not compile.
- The core sets up its own private view: the PPB at `0xE000_0000` inside the core, everything else out through
  its bus. DMA does not reach the PPB.

### Pin nets
- `a.to(&b)` between two pin ports joins both into one net; the builder forms nets as connected components.
- An explicit `PinNet::new(name)` is used when the net itself carries something: a name, a pull
  (`net.pull(drive)`, for example `Drive::Weak(Level::High)`), or an observer. Ports join it with
  `port.join(&net)`.
- A pin port is `PinPort::new(drive_output, level_input)`, `PinPort::driver(out)` for a drive output alone, or
  `PinPort::reader(in)` for a level input alone.
- A host pin (`HostPin<K>`) is a leaf component with no model and no slot, named like a part and driven through
  the machine by its name.
- The machine is generic over the kind's resolution (`sim_periph::Resolve`, implemented by `sim-iface` for
  `Drive`) and knows no pin types. Run-time semantics: [instants and nets](instants.md#pin-nets).

### Build
`Machine::build(&desc)` and `Machine::build_with(&desc, options)`:
1. flatten the description depth-first and name each part by its field path;
2. check it: every part has exactly one parent, everything connected is part of the description, placements do
   not overlap, and the wiring is consistent (`BuildError`);
3. drive the crate-private machine builder, which creates the instances and compiles the tables;
4. start the machine: every model's first instant at time zero, then the probes get `Attached`.

A description is built once: its models move into the machine. An input no wire drives keeps its kind's default
and is listed by `Machine::unconnected()`.

### Run
- The machine is not generic over the core. It holds one `Box<dyn Executor>`, and one call (`Executor::slices`)
  runs the slices of one stop granule (at most 1 ms of a run call), each the stretch of the run loop between two
  machine interventions, until one ends the run or reaches the granule's end. The one dynamic call per stop granule
  is the only one on that level.
- `EngineExecutor<C: Cpu>` is written once and monomorphized per core type. It holds the core instance and its
  JIT, which owns guest memory, and contains the hot loop: JIT dispatch, chaining, and static calls of
  `C::on_event`. Slow paths into the machine are dynamic.
- The core crate implements `Cpu` (in `sim-periph`), so `sim-machine` depends on no concrete core. The core model
  stays a normal model in its slot: reset, snapshots, and IRQ inputs.
- `Machine::core::<C>()` gives the typed core back. `Machine` is `Send`.
- `Machine::run_for` calls `slices` with `end` cut at stop granules of 1 ms (crates/sim-machine/README.md
  "Stopping a run"); the executor sees only the shorter `end`.
- The recorder (`BuildOptions::profiler`, [Profiling](profiling.md#choosing-the-instantiation)) is a build option and
  never changes: each call of `slices` branches once on it and runs the run code of its instantiation (`NoopHooks` off,
  `CountingHooks`, or `RecordingHooks`), and the engine is built with its code hooks.

### Part listing
- `Machine::parts()` lists every part of a built machine, read-only, in slot order (the description's order, the core
  first): cores, clocks, glue parts, path elements the address spaces create, and every model instance, with or
  without a register window. It is ordinary public API and borrows from the machine; no second registry exists.
- A `PartInfo` gives `name` (the string `Machine::find` takes), `model` (`std::any::type_name` of the model, the
  full path) and `windows()`, an iterator of `WindowInfo { base, size }`: the register windows of the part as the
  core sees them, in ascending order of base, every alias placement included. A part may have none or several.
- A path element of an address space (an element added with `with`) is a part named `<space>.element<i>`, `<space>`
  being the space's name and `i` counting every element of the space in the order described. It is listed like any
  part, and `Machine::find` takes that name: `Machine::find::<ApbBridge>("sysbus.element0")` finds the first element
  of the space `sysbus` when it is an `ApbBridge`.
- The windows are read from the CPU's flattened address table (see "Access path"); a range only another master
  reaches is not listed. A hardware page needs a part's name, model type and window bases: all three are there.

### Example
From the `Bench` board of `sim-board-stm32u585`, shortened (the full code is
[`crates/sim-board-stm32u585/src/lib.rs`](../../crates/sim-board-stm32u585/src/lib.rs)):

```rust
# use sim_board_stm32u585::{APB, USART1_IRQ};
# use sim_cortex_m::{CortexM, CortexMSpec};
# use sim_machine::{AddressSpace, BusMaster, Composite, Core, Machine, Out, Part};
# use sim_periph::{Clock, Peripheral};
# use sim_periph_generic::{ResetController, Supply};
# use sim_periph_stm32::{bus::ApbBridge, rcc::Rcc, regs::usart_v4::UsartInstance, u585};
# use sim_periph_stm32::usart::{Usart, UsartErrata};
# const PPB: std::ops::Range<u32> = 0xE000_0000..0xE010_0000;
# const APB2: usize = 1;
# fn core<H: Peripheral, R: Peripheral>(hclk: Out<H, Clock>, systick_ref: Out<R, Clock>)
# -> (Core<CortexM>, Part<Supply>, Part<ResetController>) {
#     sim_board::core_of(CortexMSpec::CORTEX_M33, hclk, systick_ref)
# }
// core(), PPB, APB, APB2: board-local helpers and consts
#[derive(Composite, Debug)]
pub struct Bench {
    rcc: Part<Rcc>,
    cpu: Core<CortexM>,
    vdd: Part<Supply>,
    reset: Part<ResetController>,
    usart1: Part<Usart>,
    sysbus: AddressSpace,
    // more parts
}

impl Bench {
    pub fn new() -> Self {
        let rcc = Part::new(Rcc::new());
        let (cpu, vdd, reset) = core(rcc.output(|p| p.hclk), rcc.output(|p| p.systick_ref_ck));
        let sysbus = AddressSpace::new().master(BusMaster::of(&cpu).only(PPB));
        let apb = APB.map(|range| sysbus.segment(range).with(ApbBridge::new()));
        rcc.at(sysbus.window(u585::RCC));
        let usart1 = Part::new(Usart::new(UsartInstance::Usart1, UsartErrata::default()));
        usart1.at(apb[APB2].addr(UsartInstance::Usart1.base()));
        rcc.output(|p| p.usart1_pclk).to(usart1.input(|p| p.bus_clock));
        usart1.output(|p| p.irq).to(cpu.input(|p| p.irq[USART1_IRQ]));
        Self { rcc, cpu, vdd, reset, usart1, sysbus /* more parts */ }
    }
}

let machine = Machine::build(&Bench::new())?;
# Ok::<(), sim_machine::BuildError>(())
```

## Details and edge cases

### Access path
The access path of every placement is described in [memory access](memory-access.md); how the machine uses it:
- At build, every space is flattened into one table for the CPU and one for the other masters: range to target
  and the elements in front of it. One lookup per access; each entry is a `Box<dyn Path>` whose type is fixed by
  the elements named at build, so inside it every element call is static.
- The parts by trait: a model (`Model`, generated by `#[derive(Peripheral)]` and `#[handlers]`) lives in a slot;
  a memory (`MemoryBlock`) is a machine-owned buffer; the core's `Executor` runs the run loop and the JIT; a path
  element (`#[derive(Element)]`) is a slot model with capabilities. A bus access is a `Request` (key, store
  data, time); its answer is a `Response`, `Result<u32, BusError>`.
- An access to an address where nothing is placed answers `BusError::Unmapped`.
- A bus master's id (`MasterId`) is its slot index; the CPU is master 0. Every access of the CPU, the debugger,
  or another master goes through `MachineHost::access` on the generic path.
- A net hands the receiver a copy of the value, because the receiver's handler may reach the sender's window
  as a bus master and change the sender's buffers.
- Translation fetches from a page the machine must see go through the machine (`fetch_through`, a cold
  function): a halfword read of the CPU made for `AccessKind::Fetch`, so taps observe it and elements answer it.
- Targets are guest memory and a model's register window. A window is the bus-clock gate, then the
  register-policy layer, then the model's register functions. The layer's rules (the `RazWi` answer, sub-word
  decoding, the access check, the `SubWordAccess` and `Unmapped` warnings) are in
  [MMIO path](mmio.md#the-generic-path).
- `ApbBridge` (`sim-periph-stm32`) is the Translate, Shape, and Observe element of every STM32 APB segment: an 8-
  or 16-bit access becomes a word access with the data in every byte lane, and the addressed lanes are returned
  (RM0456 r7 §2.1.12 p.133); it raises one `SubWordAccess` warning per such access.
- Clock gating is a property of the window: a model declares its bus-clock input and the chip's off-rule
  (`#[bus_clock(..)]`, `Peripheral::BUS_CLOCK`, `GateOff`). While the clock is off, the window answers by the
  off-rule. Memories are not gated.
- No nested accesses, by type: register functions have no bus port; only timer handlers and input reactions may
  master the bus, and those never run inside an access. A slot that is out (its own handler runs, for example
  the core stacking an exception) answers `Denied`.
- The engine cache learns what a walk answered and keeps it, with three views: the CPU's page tables, the CPU's
  keyed entries ([MMIO route cache](mmio.md#the-route-cache)), and per-master page entries for the other masters.
- Direct memory path: every bus-master access to plain memory, and the core's exception stacking, unstacking,
  and vector reads, first try the page test of the master's view and take the generic path only on a miss.
  It is always on (human 2026-10-30 "d4-switches" (c)).
- Bulk copy: `Bus::copy(src, dst, len, at)` lets a master that is a deferred writer move a run of plain bytes in one
  call. `MachineBusHost` offers it under the master's entries: it cuts the span at JIT page boundaries and refuses
  (`false`, nothing done) on overlap, a tap, bytes another writer covers, a flash destination, or the CPU slot;
  the caller then makes the accesses one by one. A bus whose memory records time (the test harness) does not offer it.

### Deferred writers
- A DMA model with a `Deferral` field may defer its beats into memory. It is the Reconcile step of every memory
  stack it covers: a read or fetch of those bytes makes it catch up first, and a store of another master makes
  it materialize the overdue beats first.
- Deferral is decided per beat by its target. Beats into memory may be deferred; beats into peripheral
  registers, acknowledges, interrupts, and flags with enabled interrupts are exact events. The writer arms its
  timer only for the next beat with an outside effect and catches up the beats in between.
- A writer is never pending for its own beats, so its own entries stay fast: its beats into its granted bytes
  hit its per-master page entries and answer from the host bytes (`MachineBusHost::access`).
- Deferral is refused for bytes another writer already covers; the first one keeps them.
- Grants exclude flash, pages with translated code, bytes a tap covers, and memory behind path elements. A grant
  change bumps the writer, so the entries that depend on it are learned again.
- Every run end catches all writers up to `now`, so `Machine::read_memory`, `Machine::model`, and
  `Machine::write_memory` see exact state. Snapshots need no catch-up: memory and the writer's pending state are
  consistent.
- A catch-up may make a run of beats in one step ([DMA batching](dma-batch.md); always on); the
  result is the same as beat by beat. A run of own beats of a plain byte copy (equal widths,
  both addresses incremented) is made as one bulk copy under the master's entries for the span (see "Access path");
  every other shape makes its items one by one at their instants.

### Taps
- The Watch is the framework's Observe step behind every stack and sees every access there.
  `Machine::add_tap(Tap { range, interest, master })` registers a tap on a range of the system bus (aliases are
  reached), for `Interest::Stores` or `Interest::Accesses`, of every master or of one. A tap sees the request as
  the master issued it and the final response, also for an access the register-policy layer answered or refused.
  `Machine::take_tap_hits` returns the recorded hits, and `Machine::remove_tap(id)` removes a tap.
- Taps only observe. A tap change bumps the Watch: the entries that depend on it are dropped, the CPU pages its
  bytes reach turn slow for what the tap wants, and only the blocks with loads baked on those pages are
  invalidated. Taps are not snapshot state.
- Pin taps: `Machine::add_pin_tap(name, observer)` adds a `PinObserver<K>` to the net named by an explicit net's
  name, a host pin's name, or the path of a port in it (`soc.gpioa.pin_drive[3]`). It is called in the commit
  phase of each change of the net's level or drives, with a `PinChange { at, level, edge, drives }`.
  `PinRecorder<K>` records the edges.
- Host pins drive the kind's `Default` until `Machine::pin_set_at(name, t, drive)`, with `t` later than `now`, or
  `Machine::pin_set(name, drive)`, taken at the next step. Both are logged (the host-input log of
  [snapshots and replay](snapshots.md#replay)). The machine keeps the pending inputs in time and call order behind one event-queue source, ordered after every
  other source of the same time; the net resolves them in the instant's commit phase.

### JIT view
- The JIT knows no address spaces or elements. A page's bits are the machine's (`PAGE_SLOW_STORE`,
  `PAGE_SLOW_ACCESS`) or the JIT's own (`PAGE_CODE`, `PAGE_READONLY`).
- The machine derives its bits from the engine cache: a page is fast when a learned entry says guest memory
  answers the whole page at no cycles. A bump of an element a page depends on makes the page slow at once; the
  next access learns it again. The engine sets the bits: `Engine::set_page_bits` between runs,
  `BusCx::set_page_bits` from a slow path, which also ends the block.
- Between slices, `Executor::core()` and `Executor::parts()` hand out the core as `dyn Instance<MachineHosts>`,
  with guest memory; the slot table is `Vec<Option<Box<dyn Instance<MachineHosts>>>>`.
- Setting `PAGE_SLOW_ACCESS` invalidates exactly the blocks with baked loads on that page, with no whole-cache
  flush. Code invalidation stays a property of guest memory ([code-write detection](execution.md#code-write-detection)).

### Build errors
`BuildError` has, among others: `MissingCore`, `DuplicateCore`, `RequiredInput` (a required input is
unconnected, e.g. the core's processor clock), `Unreachable` (a connected component that is not a field of any composite), `SharedPart`,
`AlreadyBuilt`, `BusFanOut`, `MemoryAlias`, `Overlap`, `Placement` (an empty window, or one that leaves the
space), `Extent` (a register list larger than its mapping), `FanIn`, `PinParts`, `PinTwoNets`,
`SegmentOverlap`, `LateElement`, `Segment` (a placement across a segment border), `Region` (a memory region the
JIT refuses), `Start` (a failure of the first instant), and `Engine` (an invalid JIT configuration).

## Guarantees
- A description builds one machine, or the first `BuildError`; it never builds a partly wired machine.
- The access tables are fixed once built; only a restore replaces the slots.

## Limits
- One executor: guest memory belongs to the one core's JIT, and the system has one CPU master. Several cores,
  or a machine without a core, need a design step first.
- A machine is described in Rust only; there is no board-file format.
- Memory wait states are not modeled: no path element returns cycles above 0. They would be a `Timing`
  element in the memory's stack; that timed slow path is not built.
- Bus contention is not modeled. A model of it must define how it interacts with deferred writers, because a
  deferred beat is made at its own instant.
- A second bus behind OCTOSPI (memory-mapped mode) is not built.
- GDB watchpoints through DWT comparators are not built.
- Pin taps cannot be added in a description; a tap added right after `build` sees every change after the start
  instant.

## Decisions
- A machine is a Rust library, described by typed Rust; the builder is crate-private, and `Machine::build`
  drives it. Why: one path, checked by the compiler, deterministic.
- Register blocks and peripheral windows are generated from the SVD (`sim-svd`, `./x regs`). Why: no
  hand-typed register layouts.
- Descriptions and instances are separate. Why: wiring needs shared handles, running needs plain owned state.
- Names and slot order follow the field order. Why: stable and visible in code.
- The machine is not generic over the core. Why: one `dyn` call per stop granule (at most 1 ms of a run call) is cheap
  against a granule's work, and everything else stays non-generic.
- A bus master reaches memory and windows at the access time through the machine's host. Rejected: queuing
  transfers after the handler (reads impossible, writes late); nets (they carry the handshake, not the data).
- No raw RAM pointer in the exception frame code; the MPU check stays in the core before the bus. Why: a raw
  pointer would bypass the Watch, deferred writers, and code-write detection.
