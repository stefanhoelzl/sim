# Machine description

Crates: `sim-machine`, `sim-machine-macro`, `sim-periph`, `sim-board`, `sim-board-stm32u585`,
`sim-board-armcm33`, `sim-svd`
Read first: [core and machine](core-machine.md), [memory access](memory-access.md)

A machine is a Rust library. A description says what a machine holds and how the parts connect;
`Machine::build` flattens it, checks it, and creates the instances, and then drops it. The instances are what
runs: models in slots, memories as machine-owned buffers, and the core as the executor. The description is
plain Rust: a composite struct whose fields are its parts, wired in its constructor.

```text
 description (Rc handles, setup only)               machine (what runs)
 ┌──────────────────────────────────┐               ┌──────────────────────────────────────┐
 │ composite (#[derive(Composite)]) │               │ slot 0: core  ◄── Box<dyn Executor>  │
 │   descriptions, MemoryBlock      │  Machine::    │ slots 1..n: Box<dyn Instance<..>>    │
 │   BusMatrix, Bus                 ├─────────────► │ guest memory (owned by the JIT)      │
 │   out.to(in), output(r).to(part) │  build        │ chains: one per master-target list   │
 │   pin.to(&net), PinNet, HostPin  │               │ wires, clock wires, event queue      │
 └──────────────────────────────────┘               └──────────────────────────────────────┘
```

The picture shows the two sides: a composite holds the descriptions of its models (the core's among them), its
memories, and its interconnects, wired with `.to` and placed at interconnect outputs; `Machine::build` turns it into
the slots, the guest memory, the chains, and the wires the machine runs.

## Concepts
- **Description**: what exists and how it's connected, used once by `Machine::build`. Components are cheap
  handles (`Rc` inside), so a description can wire locals and then move them into a composite; the cost is setup-only.
- **Instance**: what runs. Models are plain structs in a slot table, memories are machine-owned buffers, and the
  core runs in its executor; connections become tables. Instances hold no reference counts and no
  references to each other.
- **Component** (`Component`): a composite, what `Machine::build` builds. Only the framework and
  `#[derive(Composite)]` implement `Component`, a sealed trait. A composite's field is a part: the description of a
  `#[model]` model, whose instance the build creates, monomorphized with the machine's host family; the core's
  description (`#[model(core)]`), which the build puts in slot 0 with its executor; a memory (`MemoryBlock`); an
  interconnect (`BusMatrix`, `Bus`); or another composite. A description alone is no machine.
- **Composite**: a struct whose private fields are its parts (`#[derive(Composite)]`, from `sim-machine-macro`).
  Its constructor creates the parts as locals, wires them, and returns `Self { .. }`. Its public methods that
  return an inner part's port are its outer ports, such as a chip's pins. A core variant is a composite too:
  `CortexM33` holds the core, its supply, and its reset controller.
- **Port handle**: a connection point of a part, a method of the description that the macro generates per port:
  `usart1.irq()`, `gpdma.req(25)`, typed by the description and the value type.
- **Interconnect** (`BusMatrix`, `Bus`): a description value that connects master ports to targets: its inputs,
  its outputs, and the middleware on each ([memory access](memory-access.md#interconnects)).
- **Master port**: a port of a model that masters the bus (`x.port(p)`, declared through `MasterPorts`), such as
  the core's `CorePort::SAhb`.
- **Pin net**: the wire of the pin pairs joined to one pin (`.to` between pins, `PinNet`, `HostPin`), resolved by
  the value type's `Resolve` implementation ([ports](ports.md#concepts)).
- **Executor**: what runs guest code; the machine holds one `Box<dyn Executor>`.
- **`BuildOptions`**: what the build of a machine takes besides its description: the JIT options, debug probes, and the
  warning limit (`Machine::build_with`).

## How it works

### Describe
- Names are hierarchical, from the field names (`soc.usart1`). Each component has exactly one parent.
- Slot order follows the field order, depth-first; the core is slot 0. A test or a tool reads a model's state
  through the hidden inspection seam, `Machine::find` and `Machine::model`; a harness test through `Harness::inspect`.
- Signals and bus: `out.to(input)` for every connection, between two port handles of the same value type; the
  handle types make a mix-up a compile error. Several outputs wired to one input form one wire, resolved by the
  value type, else `BuildError::MultipleDrivers`; fan-out is several `.to` calls ([ports](ports.md#wiring)).
- Masters reach the bus through their master ports: `matrix.input(core.cpu.port(CorePort::SAhb))` attaches the
  core's system bus, `matrix.input(gpdma.port(p))` a DMA port. A DMA master such as GPDMA issues its accesses
  through the bus its actions take (`bus: &mut dyn Bus`) on one of its ports. A master port no interconnect
  attaches answers every access with `BusError::Unmapped`, and `Machine::unconnected()` lists it.
- Placement is explicit: `matrix.output(range).to(&part)` puts a memory or a register block at an interconnect
  output, where a window's size comes from the SVD. A part at a further output is an alias; a memory can't have
  one.
- `.with(handle)` on an output puts middleware in front of its target; on an input, on that input's paths only.
  `.from([inputs])` names the inputs that reach an output ([memory access](memory-access.md#interconnects)).
- The core has its own private part: the internal PPB at `0xE000_0000..=0xE004_3FFF` answers inside the core, on
  no port; the external PPB leaves the core on `CorePort::Eppb`, and everything else on `CorePort::CAhb` or
  `CorePort::SAhb` by the core's port rule ([the core's private part](memory-access.md#the-cores-private-part)).
  DMA doesn't reach the internal PPB.

### Pin nets
- `a.to(b)` between two pin pairs joins both into one net; the builder forms nets as connected components. A pin
  to a plain level input adds that input as an observer.
- An explicit `PinNet::new(name)` serves when the net itself carries something: a name, a pull
  (`net.pull(drive)`, for example `Drive::Weak(Level::High)`), or an observer. A pin joins it with `pin.to(&net)`.
- A host pin (`HostPin<K>`) is a leaf component with no model and no slot, named like a part and driven through
  the machine by its name; a pin joins it with `pin.to(&host)`.
- A pin in no net, a lone pin, resolves its own drive, its pull or its output, like a net with one party. A lone pin
  with a polled input half and no tap resolves only at a read of its level, a tap added to it, the start, and
  a reset of its model.
- The machine is generic over the value type's resolution (`sim_periph::Resolve`, implemented by `sim-iface` for
  `Drive`) and knows no pin types. Run-time semantics: [instants and nets](instants.md#pin-nets).

### Build
`Machine::build(&desc)` and `Machine::build_with(&desc, options)`:
1. flatten the description depth-first and name each part by its field path;
2. check it: every part has exactly one parent, everything connected is part of the description, placements don't
   overlap, and the wiring is consistent (`BuildError`);
3. drive the crate-private machine builder, which creates the instances, the chains, and the wire tables;
4. start the machine at time zero: the clocks commit until quiet, every wired input joins its source with no
   reaction, the clocks that moved rejoin what reads them, and the cycle check runs
   ([ports](ports.md#the-start)); then the probes get `Attached`.

A description builds once: its models move into the machine. An input no wire drives reads its value type's
default, and `Machine::unconnected()` lists it, as it lists a master port no interconnect attaches.

### Run
- The machine isn't generic over the core. It holds one `Box<dyn Executor>`, and one call (`Executor::slices`)
  runs the slices of one stop granule (at most 1 ms of a run call), each the stretch of the run loop between two
  machine interventions, until one ends the run or reaches the granule's end. The one dynamic call per stop granule
  is the only one on that level.
- `EngineExecutor<C: Cpu>` has one definition, monomorphized per core type. It holds the core instance and its
  JIT, which owns guest memory, and contains the hot loop: the JIT dispatch, chaining, and static calls of
  `C::on_event`. Slow paths into the machine are dynamic.
- The core crate implements `Cpu` (in `sim-periph`), so `sim-machine` depends on no concrete core. The core model
  stays a normal model in its slot: reset, snapshots, and IRQ inputs.
- `Machine::core::<C>()` gives the typed core back. `Machine` is `Send`.
- `Machine::run_for` calls `slices` with `end` cut at stop granules of 1 ms (crates/sim-machine/README.md
  "Stopping a run"); the executor sees only the shorter `end`.
- The recorder (`BuildOptions::profiler`, [Profiling](profiling.md#choosing-the-instantiation)) is a build option and
  never changes: each call of `slices` branches once on it and runs the run code of its instantiation (`NoopHooks` off,
  `CountingHooks`, or `RecordingHooks`), and the engine has its code hooks.

### Part listing
- `Machine::parts()` lists every part of a built machine, read-only, in slot order (the description's order, the core
  first): cores, clocks, glue parts, and every model instance, whether with or without a register window. It's
  ordinary public API and borrows from the machine; no second registry exists.
- A `PartInfo` gives `name` (the part's path), `model` (`std::any::type_name` of the model, the
  full path) and `windows()`, an iterator of `WindowInfo { base, size }`: the register windows of the part as the
  core sees them, in ascending order of base, every alias placement included. A part may have none or several.
- The windows come from where the core's master ports, its private port among them, lead through the
  interconnects, each once; a range only another master reaches isn't listed. A hardware page needs a part's name,
  model type and window bases: all three are there.

### Example
From the `Bench` board of `sim-board-stm32u585`, shortened (the full code is
[`crates/sim-board-stm32u585/src/lib.rs`](../../crates/sim-board-stm32u585/src/lib.rs)):

```rust
# use sim_board::CortexM33;
# use sim_board_stm32u585::{APB, USART1_IRQ};
# use sim_cortex_m::{CorePort, IrqLines, PriorityBits, VectorTable};
# use sim_machine::{Bus, BusMatrix, Composite, Machine};
# use sim_periph_stm32::{bus::ApbBridge, rcc::Rcc, u585};
# use sim_periph_stm32::usart::Usart;
# use sim_types::Window;
# const APB2: usize = 1;
# fn range(w: Window) -> std::ops::Range<u32> { w.base.get()..w.base.get() + w.size }
// APB, APB2: the chip's bus ranges; range: a window's addresses
#[derive(Composite, Debug)]
pub struct Bench {
    rcc: Rcc,
    core: CortexM33,
    usart1: Usart,
    matrix: BusMatrix,
    apb2: Bus,
    apb2_bridge: ApbBridge,
    // more parts
}

impl Bench {
    pub fn new() -> Self {
        let rcc = Rcc::default();
        let core = CortexM33::builder()
            .irq_lines(IrqLines::of::<126>())
            .priority_bits(PriorityBits::of::<4>())
            .boot(VectorTable::of::<0x0800_0000>())
            .build();
        rcc.hclk().to(core.cpu.processor_clock());
        rcc.systick_ref_ck().to(core.cpu.reference_clock());
        let (matrix, apb2, apb2_bridge) = (BusMatrix::new(), Bus::new(), ApbBridge::default());
        let s_ahb = matrix.input(core.cpu.port(CorePort::SAhb));
        matrix.output(range(u585::RCC)).to(&rcc).from([s_ahb]);
        (matrix.output(APB[APB2].clone()).with(apb2_bridge.middleware()))
            .to(&apb2)
            .from([s_ahb]);
        let usart1 = Usart::usart().build();
        apb2.output(range(u585::USART1)).with(rcc.usart1_bus()).to(&usart1);
        rcc.usart1_ker_ck().to(usart1.kernel_clock());
        usart1.irq().to(core.cpu.irq(USART1_IRQ));
        Self { rcc, core, usart1, matrix, apb2, apb2_bridge /* more parts */ }
    }
}

let machine = Machine::build(&Bench::new())?;
# Ok::<(), sim_machine::BuildError>(())
```

## Details and edge cases

### Access path
[Memory access](memory-access.md) describes the access path of every master port; how the machine uses it:
- At build, the interconnects flatten into one list per pair of master port and target, which runs as a chain,
  and each master port decodes its ranges to its lists. One decode per access; each step of a chain reaches its
  middleware through an instance typed by its model at build.
- The parts by trait: a model (the `Model` of a `#[model]` module) lives in a slot; a memory (`MemoryBlock`) is
  a machine-owned buffer; the core's `Executor` runs the run loop and the JIT; a middleware (a `#[model]` that
  implements a middleware trait) is a slot model at its positions. A bus access is a `Request` (key, store
  data, time); its answer is a `Response`, `Result<u32, BusError>`.
- An access to an address no output of its port decodes, or on a port no interconnect attaches, answers
  `BusError::Unmapped`.
- A bus master's id (`MasterId`) is its slot index; the CPU is master 0. Every access of the CPU and the debugger
  takes the port the core's port rule names, and every access of another master takes its own port, through that
  port's chains.
- A wire hands the receiver a copy of the value, because the receiver's action may reach the sender's window
  as a bus master and change the sender's cells.
- Translation fetches from a page the machine must see go through the machine (`fetch_through`, a cold
  function): a halfword read of the CPU made for `AccessKind::Fetch`, so taps observe it and middleware answers it.
- Targets are guest memory and a model's register window. A window is the register-policy layer, then the model's
  register functions. The layer's rules (the `RazWi` answer, sub-word decoding, the access check, the `Unmapped`
  warning) are in [MMIO path](mmio.md#the-generic-path).
- `ApbBridge` (`sim-periph-stm32`) is the middleware of every STM32 APB bus's input: an 8- or 16-bit access
  becomes a word access with the data in every byte lane, and the addressed lanes come back (RM0456 r7 §2.1.12
  p.133), without a warning.
- Clock gating is the STM32 RCC's middleware in front of each peripheral its enable bits gate
  (`rcc.usart1_bus()`, [MMIO path](mmio.md#the-generic-path)): while the enable bit's line is off, it answers by
  the chip's off-rule and the peripheral sees nothing. A model's own clock inputs don't gate its window.
- No nested accesses, by type: register methods have no bus port; only the trigger actions, reactions, and
  catch-ups of a bus master may master the bus, and those never run inside an access. A slot that's out (its own
  handler runs, for example the core stacking an exception) answers `Denied`.
- The engine cache learns what places and walks answered and keeps it, with three views: the CPU's page tables,
  the CPU's place index ([MMIO routed path](mmio.md#the-routed-path)), and per-master page entries for the other
  masters.
- Direct memory path: every bus-master access to plain memory, and the core's exception stacking, unstacking,
  and vector reads, first try the page test of the master's view and take the generic path only on a miss.
  It's always on. When a miss teaches the page again: [Invalidation](memory-access.md#invalidation) and
  [Three views of the one cache](memory-access.md#three-views-of-the-one-cache).
- Bulk copy: `Bus::copy(src, dst, len, at)` lets a master that's a deferred writer move a run of plain bytes in one
  call. `MachineBusHost` offers it under the master's entries: it cuts the span at JIT page boundaries and refuses
  (`false`, nothing done) on overlap, a tap, bytes another writer covers, a flash destination, or the CPU slot;
  the caller then makes the accesses one by one. A bus whose memory records time (the test harness) doesn't offer it.

### Deferred writers
- A DMA model with a `Deferral` field may defer its beats into memory. It's the Reconcile step of every target
  whose bytes it covers: a read or fetch of those bytes makes it catch up first, and a store of another master
  makes it materialize the overdue beats first.
- A beat's target decides whether the writer may defer it. A writer may defer beats into memory; beats into peripheral
  registers, acknowledges, interrupts, and flags with enabled interrupts are exact events. The writer arms its
  timer only for the next beat with an outside effect and catches up the beats in between.
- A writer is never pending for its own beats, so its own entries stay fast: its beats into its granted bytes
  hit its per-master page entries and answer from the host bytes (`MachineBusHost::access`); where no page entry
  holds them (a routed test memory), they answer at the target, with no walk of the chains. So a catch-up inside
  another master's access makes its own beats. A catch-up accesses only its granted bytes: an access to bytes no
  grant covers is a bug of the model, and the machine stops there
  ([core and machine](core-machine.md#invariants-not-enforced-by-types)).
- A writer asks for deferral; the machine refuses it for bytes another writer already covers, and the first keeps them.
- Grants exclude flash, pages with translated code, bytes a tap covers, memory that a port of the writer reaches
  through middleware (every attached port must reach the bytes with no step, at one target), and every `#[model]`
  window: the machine grants only a part whose description accepts deferred writes (the routed test memory). The
  grants of each writer are a machine cell: a grant change flips the places and entries whose walk read them, so
  the next access walks again.
- Every run end catches all writers up to `now`, so `Machine::read_memory`, `Machine::model`, and
  `Machine::write_memory` see exact state. Snapshots need no catch-up: memory and the writer's pending state are
  consistent.
- A catch-up may make a run of beats in one step ([DMA batching](dma-batch.md); always on); the
  result is the same as beat by beat. A run of own beats of a plain byte copy (equal widths,
  both addresses incremented) happens as one bulk copy under the master's entries for the span (see "Access path");
  every other shape makes its items one by one at their instants.

### Taps
- The Watch is the framework's observer behind every place and every walk of the chains and sees every access
  there; it sees an access a place serves as one that walks.
  `Machine::add_tap(Tap { range, interest, master })` registers a tap on a range of the system bus (the tap
  reaches aliases), for `Interest::Stores` or `Interest::Accesses`, of every master or of one. A tap sees the request as
  the master issued it and the final response, also for an access the register-policy layer answered or refused.
  `Machine::take_tap_hits` returns the recorded hits, and `Machine::remove_tap(id)` removes a tap.
- Taps only observe. The taps are a machine cell: a tap change flips the places and per-master entries whose walk
  read it, and a tap's arming empties the CPU's place index. No page lists that cell; the CPU pages the tap's bytes
  reach turn slow at once for what the tap wants (`System::watch_changed`), and only the blocks with loads baked on
  those pages get an invalidation. Taps aren't snapshot state.
- Pin taps: `Machine::add_pin_tap(name, observer)` adds a `PinObserver<K>` to the net named by an explicit net's
  name, a host pin's name, or the path of a pin in it, `<part path>.<field>[n]` (`soc.gpioa.pin[3]`), one path per
  pin; a lone pin takes a tap too. It's called at the commit of each change of the net's level or drives, with a
  `PinChange { at, level, edge, drives }`. `PinRecorder<K>` records the edges.
- Host pins drive the value type's `Default` until `Machine::pin_set_at(name, t, drive)`, with `t` later than
  `now`, or `Machine::pin_set(name, drive)`, taken at the next step. Both go into the log (the host-input log of
  [snapshots and replay](snapshots.md#replay)). The machine keeps the pending inputs in time and call order behind
  one event-queue source, ordered after every other source of the same time; the net resolves them at the
  instant's commit.

### JIT view
- The JIT knows no interconnects or middleware. A page's bits are the machine's (`PAGE_SLOW_STORE`,
  `PAGE_SLOW_ACCESS`) or the JIT's own (`PAGE_CODE`, `PAGE_READONLY`).
- The machine derives its bits from the engine cache: a page is fast when a place taught that guest memory answers
  the whole page at no cycles, or when a memory output a port of the CPU reaches through a list with no step holds
  it. A change of a cell the page's walk read makes the page slow at once; the place of the next access teaches it
  again. The engine sets the bits: `Engine::set_page_bits` between runs,
  `BusCx::set_page_bits` from a slow path, which also ends the block.
- Between slices, `Executor::core()` and `Executor::parts()` hand out the core as `dyn Instance<MachineHosts>`,
  with guest memory; the slot table is `Vec<Option<Box<dyn Instance<MachineHosts>>>>`.
- Setting `PAGE_SLOW_ACCESS` invalidates exactly the blocks with baked loads on that page, with no whole-cache
  flush. Code invalidation stays a property of guest memory ([code-write detection](jit-memory.md#code-write-detection)).

### Build errors
`BuildError` has: `MissingCore`, `DuplicateCore`, `TooManyPeripherals` (more peripherals than the cell ids have
slots for), `TooManyChains` (more access chains than a place's id can name), `Unmapped` (an interconnect output to
a part that answers no access at all, such as a model without registers), `Unreachable` (a connected component
that isn't a field of any composite), `AlreadyBuilt`, `MemoryAlias`, `Overlap` (two placements that
overlap), `Placement` (an empty window, one that leaves the address range, an interconnect output of another size
than the part's other outputs or the memory, or a core at an output), `Extent` (a register list larger than its
mapping), `DerivationCycle` (a cycle the wiring and the reset values close, [ports](ports.md#cycles)),
`PortOutOfRange` (a port number outside the range the parameters give), `MultipleDrivers` (two outputs on an input
whose value type has no resolution), `PinTwoNets`, `OutputOverlap` (two outputs one master port reaches that share
addresses), `ForeignInput`, `DuplicateInput`, `OrphanInput`, `InterconnectCycle` (wrong inputs and outputs of the
interconnects), `SelectorOnItsOwnList`, and `Region` (a memory region the JIT refuses).

## Guarantees
- A description builds one machine, or the first `BuildError`; it never builds a partly wired machine.
- The chains and the decodes of the master ports stay constant once built; only a restore replaces the slots.

## Limits
- One executor: guest memory belongs to the one core's JIT, and the system has one CPU master. Several cores,
  or a machine without a core, need a design step first.
- Only Rust describes a machine; there is no board-file format.
- A machine has at most 4094 peripherals: a cell id has 12 slot bits, the core is slot 0, and slot 4095 is the
  slot of a cell without a place; more fail the build with `TooManyPeripherals`.
- Memory wait states aren't modeled: no board middleware has a latency. They would be a latency of a middleware
  in front of the memory; the timed slow path of generated code isn't built.
- Bus contention isn't modeled. A model of it must define how it interacts with deferred writers, because a
  deferred beat happens at its own instant.
- A second bus behind OCTOSPI (memory-mapped mode) isn't built.
- GDB watchpoints through DWT comparators aren't built.
- A description can't add pin taps; a tap added right after `build` sees every change after the start
  instant.

## Decisions
- A machine is a Rust library, described by typed Rust; the builder is crate-private, and `Machine::build`
  drives it. Why: one path, checked by the compiler, deterministic.
- `sim-svd` and `./x regs` generate register blocks and peripheral windows from the SVD. Why: no
  hand-typed register layouts.
- Descriptions and instances are separate. Why: wiring needs shared handles, running needs plain owned state.
- Names and slot order follow the field order. Why: stable and visible in code.
- The machine isn't generic over the core. Why: one `dyn` call per stop granule (at most 1 ms of a run call) is cheap
  against a granule's work, and everything else stays non-generic.
- A bus master reaches memory and windows at the access time through the machine's host. Rejected: queuing
  transfers after the handler (reads impossible, writes late); nets (they carry the handshake, not the data).
- No raw RAM pointer in the exception frame code; the MPU check stays in the core before the bus. Why: a raw
  pointer would bypass the Watch, deferred writers, and code-write detection.
