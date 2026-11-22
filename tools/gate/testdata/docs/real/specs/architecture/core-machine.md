# Core and machine (consolidated design, 2026-10-20)

One coherent picture of the CPU core, its processor-internal blocks, the JIT and the machine run loop. It replaces
the decision bullets of 2026-10-18/19 (history in git and ops/journal.jsonl). Status tags:
**[human]** decided by the human; **[orch]** decided by the orchestrator under the decision rights
(specs/process/roles-and-flow.md), human veto possible; **[open]** needs a human decision (list in §12).
Inputs: the three coarse design reviews in specs/archive/reviews/2026-10-19-*.md.

## 1. Overview
```
             ┌──────────────── Machine<C: Cpu> (sim-machine) ─────────────────┐
             │ run loop: budget → JIT run → stop → deliver → on_event(event|Ran) │
             └──┬──────────────┬──────────────────┬──────────────────┬────────┘
                │ InstructionSet│ JIT (sim-engine)     │ CoreInstance<C>   │ Instances of peripherals
                │ (sim-isa)     │ generated code    │ the core: state + │ (sim-periph)
                │ Thumb         │ on C::Registers   │ processor-internal│
                │               │                   │ region 0xE000_xxxx│
```
- The **core is one regular memory-mapped peripheral** that owns everything silicon couples synchronously to the
  processor: registers and JIT-visible state, exception state, and the processor-internal region
  0xE000_0000–0xE000_EFFF (ITM, DWT, FPB, SCS: ICB, SysTick, NVIC, SCB, MPU, DCB, STIR, FP). **[human 2026-10-20]**
  Rejected (2026-10-19 design, superseded): the SCS split into separate peripherals connected by signals; every
  multi-step sequence (tail chain, fault escalation, DCRSR→DCRDR, reset reading VTOR) then saw stale signal
  values, and the blocks degenerated into front ends mirroring core state.
- **Signals only where silicon has external signals**: interrupt lines, RXEV/TXEV, LOCKUP, SYSRESETREQ, clocks.
- Machine, JIT and IR are architecture-neutral; Cortex-M knowledge lives in `sim-cortex-m` and `sim-isa-thumb`.

## 2. Crates and seams
| Crate | Contents | Neutral? |
|---|---|---|
| `sim-types` | `CoreModel`, `CoreBus`, `CoreEvent` (was `ExecExit`), `BusFault`, `StateLayout` | yes |
| `sim-ir` | blocks, `TrapId`, `HelperId`, `Translation` | yes |
| `sim-isa` | `InstructionSet`, `TranslateError` **[human]** | yes |
| `sim-engine` | Cranelift lowering, runtime, code cache | yes |
| `sim-periph` | `Peripheral`, `MappedMemory`, `Instance`, `CoreInstance`, `Cpu` (A-machdesc-4) | yes |
| `sim-machine` | `Machine` (non-generic, the core as `Box<dyn Executor>`, `EngineExecutor<C: Cpu>`), descriptions, builder, run loop | yes |
| `sim-isa-thumb` | Thumb decoder, `Trap`, `Helper`, `Config`/`Entry`, cost classes and the class → cycles table per core | Arm |
| `sim-cortex-m` | `CortexM`, `CortexMRegisters` (was `CortexMState`), `CortexMSpec`, internal modules; `cpu.rs` = the `Cpu` impl for `CortexM` | Arm |

```rust
// sim-types
pub trait CoreModel: Send + 'static {
    type Registers: bytemuck::Pod;             // JIT-visible register block (was `State`), integer fields only
    type Trap: Copy;
    const LAYOUT: &'static StateLayout;        // offsets within `Registers`
    // no register accessor: the block sits next to the core in `CoreInstance` (sim-periph), not inside it
    // (CS-1 (a), human 2026-10-30, A-core-state-split); only on_event, the helpers (`Cpu::helper(&mut self,
    // regs, ..)`) and a debugger transfer (`Cpu::debug_transfer(&mut self, Halted<'_, Self::Registers>)`) get it
    fn on_event(&mut self, regs: &mut Self::Registers, ev: CoreEvent<Self::Trap>, bus: &mut dyn CoreBus) -> Cycles;   // consumed cycles (entry/return/tail chain, TRM) [human 2026-10-20]
    fn run_mode(&self) -> RunMode;             // replaces Step/Halt and the machine's Run copy
}
pub enum RunMode { Off, Running, Stepping, Sleeping(WaitFor), Halted, LockedUp }   // Off: held in reset or unpowered
pub enum CoreEvent<T> {
    Pending,                                   // nothing ran: a handler ran on the core, check your own state
    Ran,                                       // the JIT stopped after instructions ran, no instruction event
    Trap(T), BusFault(BusFault), IndirectBranch { target: u32, stop_cycles: u64 }, Wait(WaitFor), Breakpoint(u32),
    // IndirectBranch: the run did not count the branch as retired; the core adds its `stop_cycles` when it takes
    // the branch as a plain one (not an exception return), so the retired count only goes up.
}
// contract v2 decided 2026-10-20 [human]; on_exit(ExecExit) → on_event(CoreEvent), irq_check removed
// (human 2026-10-26/27, A-core-boundary)

// sim-isa  [human]
pub trait InstructionSet {
    type Trap: Copy; type Helper: Copy; type Config: Copy + Eq; type Entry: Copy + Eq + Hash + Default;   // §9
    fn translate(&self, fetch: &mut dyn FnMut(u32) -> Option<u16>, start: BlockStart<Self::Entry>, cfg: Self::Config,
        max: u32) -> Result<Translation, TranslateError>;   // BlockStart { pc, entry } (sim-ir): ≤5-argument lint
    fn trap(&self, id: TrapId) -> Self::Trap;
    fn helper(&self, id: HelperId) -> Self::Helper;
}

// sim-machine
pub trait Cpu: CoreModel + Peripheral {
    type Isa: InstructionSet<Trap = Self::Trap>;
    fn instruction_set(&self) -> &Self::Isa;
    fn translation_config(&self) -> <Self::Isa as InstructionSet>::Config;   // §9
    fn entry_state(&self) -> <Self::Isa as InstructionSet>::Entry;          // §9 (Thumb: ITSTATE)
    fn helper(&mut self, h: <Self::Isa as InstructionSet>::Helper, args: &[u64], bus: &mut dyn CoreBus)
        -> Result<u64, Self::Trap>;            // a core method; sees its registers directly; non-pure: ends the block
    fn breakpoints(&self) -> (u32 /*generation*/, &[u32]);   // enabled FPB addresses [human]
    fn debug_restarts(&self) -> u32;           // Debug-state exits: the resume token of §6 (fpb-mid-block)
}
```
- **The core as an instance (A-mmio-fuse steps 2b/5):** `Cpu: CoreModel + Peripheral`; `CoreInstance<C>` wraps the
  private `InstanceOf<C>` and hands it out as `instance()`/`instance_mut()` (`&dyn Instance<H>`, a coercion without a
  type test) for the rule-preserving operations of the machine (the executor's `core()`/`parts()`, the routed core
  window); `borrow_mut()` lends the core itself through a guard (`CoreMut`) for `on_event` and helper calls, and the
  guard's drop collects the core's effects and books them through the lent host (`RegisterHost::after`), so none is
  forgotten. The core window is routed like a peripheral's (machine-description.md §4); the core is never taken out
  for it.
- **The core boundary (human 2026-10-26/27, A-core-boundary):** the core decides itself what is due; the machine
  never asks (`irq_check`, any `pending()`/attention query: removed). The machine calls `on_event` exactly
  - after every JIT stop, once the events up to the CPU position are processed: the stop's event, or `Ran` for a
    used-up budget, a single step or a JIT-internal exit request (`Stop::Budget`/`Stepped`/`Requested`,
    executor.rs:129-130); `Budget` and `ExitRequested` no longer reach the core;
  - before a run or a step, with `Pending`, if a handler other than the core's own call ran on the core since its
    last `on_event` (`Book.changed`, set for slot 0 by host.rs:206; `core_call`, executor.rs:207-224, does not set
    it): an input or IRQ line delivery, a core timer or clock timer, a debugger access, `start()`. This covers the
    cases without a JIT stop (review F1): reset release and power-on (the reset sequence), an IRQ delivered in the
    instant after an exception entry's cycles, a debugger `C_HALT` or resume, SysTick reaching zero. Not while the
    core is `Off` or `Halted` after the handler (nothing can be due; the core returns at once there anyway).
  - One call per plan step: a pending stop and `Book.changed` together give one call with the stop's event; the
    call clears `Book.changed`.
- `Pending` and `Ran` stay apart (review F2): `Ran` means instructions ran (a single step completes, TopLevel
  `monitorSteppingAllowed` may hold), `Pending` that none did (a step does not complete, MON_STEP does not re-pend
  before a thread instruction ran). Today an `ExitRequested` in Stepping mode with nothing taken already completes a
  step with 0 instructions (`take_stepping_allowed`, debug.rs:91-96; SysTick `book.exit` with `C_MASKINTS`): fixed
  by the split.
- A core helper that may make work due (`CPSIE`, `MSR` to `PRIMASK`/`BASEPRI`/`FAULTMASK`: the value is a register,
  unknown at translation; `SEV`, …) ends the block (§4 step 3); helpers that cannot do not: pure ones (e.g. `MRS`)
  and `CPSID`, which only masks (masking never makes an exception, reset or debug event due). The instruction set
  marks them per `HelperId` in a const table (human 2026-10-27, cpsid refinement: replaces "non-pure", which made
  the `cpsid i` before `wfi` a stop, +7 % S3-timer).
- Rejected: a machine-side query (`irq_check` after every slow path and before every run, an attention flag): it
  duplicates the core's exception logic in the loop and needed `ExitRequest` for every case it missed; an
  unconditional block end after pure core-window reads and pure helpers (`MRS` in every CMSIS-RTOS2 API call,
  DWT `CYCCNT` / SysTick `VAL` polling, `ICSR`, `CPUID` would each pay a stop, ~2.0 k Ir).
- **[orch]** `CoreSpec` is renamed `CortexMSpec` (it is Arm-specific); stale `CoreSpec` mentions in neutral crates
  (sim-ir types.rs, sim-isa-thumb ids.rs) are fixed. RISC-V brings its own spec type.
- **[orch]** `Translation` lives in `sim-ir` (re-exported by `sim-isa`) because `sim-engine` must not depend on
  `sim-isa`.

## 3. The Cortex-M core model
```rust
pub struct CortexM {
    registers: CortexMRegisters,         // JIT-visible: r0–r15, flags, s0–s31, FPSCR, masks, CONTROL, SP banks,
                                         // excl_valid
    ppb: PpbRegs,                        // the window's register storage (one register_block!)
    exceptions: Exceptions, systick: SysTick, mpu: Mpu, dwt: Dwt,    // state structs only where state exists
    fpb: Fpb, dcb: Dcb,                                              // beyond storage; framework fields stay direct
    spec: CortexMSpec,
    // ports only for external signals:
    irq: [Input<Level>; MAX_IRQS],  rxev: Input<Strobe>,  txev: Output<Strobe>,
    processor_clock: Input<Clock>,  reference_clock: Input<Clock>,   // SysTick CLKSOURCE, DWT CYCCNT, JIT budget
    // outputs: sysresetreq (Strobe), lockup (Level)
}
```
- One window 0xE000_0000, size 0xF000, served by one `register_block!` (≈200 registers) and one hooks impl that
  delegates to the modules; counts (IRQs, comparators, regions) are data, registers beyond the configured count
  are RAZ/WI through hooks; variants (MPU v7/v8, FPB v1/v2) through per-instance descriptor tables. Unmodeled
  parts (ITM, PIDR/CIDR, DWT comparators) follow the unmapped policy with a warning; the ROM table (0xE00F_F000)
  is outside the window. **[orch]**
- Internal modules call each other synchronously; no signals inside the core. SysTick and DWT use `Trigger`s (formerly `ClockTimer`) /
  `Linear` on the core's clock inputs as before.
- Variants M3/M4/M33 (and v6-M later) through `CortexMSpec` (`Arch`, FPU, DSP, MPU PMSAv7/v8, FPB v1/v2,
  comparator counts, IRQ count, priority bits); one shared implementation, per-module variant enums where the
  architecture differs; per-architecture validation in `CortexMSpec::new`. **[human 2026-10-20]**
- Exclusive monitor: `excl_valid` only (M33 reservation granule = whole address space [100230 r1p0-08 §2.5
  p.26]); cleared on exception entry and return. **[orch: source]** PPB exclusives bypass the monitor (translate/mem.rs, 100230 §C.9).
- MPU: registers only in v1 (core-model.md); enforcement is backlog `A-mpu-enforce`.
- Exception logic (entry, return, tail chain, late arrival, derived faults, escalation, lockup) is transcribed
  from the Arm pseudocode and works on the core's own state, so every multi-step sequence is synchronous.
  `on_event` starts with a fast path (human 2026-10-26/27, A-core-boundary): nothing due (no reset sequence
  pending, the precomputed "highest pending preempting priority" does not beat the execution priority with
  C_MASKINTS folded in, no halt request, no step, `Running`, no event latched) → only the event's own effect, ~30 Ir
  (review estimate; the `core_call` booking around it stays ~450-500 Ir). The `SEVONPEND` latch (core.rs:443-447,
  today taken in every `on_exit`) may move to the NVIC pend path (optional, review F7).

## 4. Run loop (one slice)
1. Budget: cycles of the processor clock up to the next event (`ClockIn::ticks_until`); clock off = no execution.
   A processor-clock change starts its epoch at the change instant: an instruction whose store switches the clock
   (e.g. the RCC SW mux) takes its remaining cycles at the new clock, so the next instruction starts at
   t_write + n x T_new (human 2026-10-27, A-clock-machine-tests finding 2; tested in tests/machine/hclk_switch.rs).
2. In place **[human 2026-10-20]**: the JIT gets `&mut core`; generated code reads and writes the register block
   directly in memory (`CoreInstance::registers_mut()`, the block next to the core, CS-1 (a), human 2026-10-30;
   offsets from `LAYOUT`; helpers per register access would cost a factor of 20–80). On every call back into Rust
   (helper, MMIO slow path, also to the core's own window) generated code is suspended; a helper gets the core and
   its registers (`Cpu::helper(&mut self, regs, ..)` through `CoreMut::split`), an MMIO slow path the core's window
   without them; afterwards the runtime takes the register reference again from `registers_mut()` (never held
   across a call; one base-pointer reload in generated code). No copying; `unsafe` only in the sim-engine runtime as today.
   Rejected: `split_mut`/`Rest` (not implementable with the derive/DSL), copy per run, closure with a copy.
3. **Block-end rule [human 2026-10-20; revised human 2026-10-26/27, A-core-boundary]:** after every slow-path
   call, one generic check ends the block if
   - a consumed output of the accessed instance emitted or changed its net state since the run started
     (`Book.outputs`, lazy-reconcile.md §2): this is how a peripheral's IRQ line change ends the block;
   - a non-pure handler of the core ran (a core-window access with side effects, i.e. not `read_pure`), or a
     core helper that may make work due (`CPSIE`, `MSR`, `SEV`, …); pure core-window reads and helpers that cannot
     (`MRS`, `CPSID`; marked per `HelperId` in a const table of the instruction set, §2) do not end it;
   - or the agenda now has an entry (timer, clock timer, line) before the run's deadline.
   **Evaluated per path (A-mmio-fuse step 4/5, mmio-fuse.md §3.3):** the generic path evaluates the rule as above
   after every access, pure reads included. On the routed path (peripheral windows) the first and third bullets
   reduce to one compare, `Agenda::wake < deadline` (`wake`: `MAX` at run start, lowered by every `Agenda::set`
   to its key, `ZERO` when a handler produced consumed outputs; A-wake-in-agenda), evaluated only after an access that
   was not a pure read: a peripheral slow path cannot change what the core has due, and a pure read runs only its
   own handler and books nothing, so the previous slow path's answer (`false`, else the run had ended) stands. On the
   core's window (`slot == 0`, a property of the route) a non-pure access ends the block without a compare and sets
   `Book::changed` (the next plan gives the core its `on_event`); a pure read (`ICSR`, `CPUID`, `CVR`, `CYCCNT`) ends
   nothing. Outputs produced mid-run carry the access time. Nothing else: no exit request from models (`ExitRequest`
   removed, below) and no `irq_check` (§2). A peripheral slow path cannot change what the core has due (the core
   changes only through its own handlers and helpers; deliveries to it happen at the block end), and a line held
   high is already pending in the core. JIT-internal exits stay (`BusCx::request_exit`: page bits, code writes,
   jit-memory.md). Resolves time-model.md:17 vs engine.md:55.
   **`ExitRequest` removed from the framework (human 2026-10-26/27, A-core-boundary):** the type
   (sim-periph effects.rs), `Effects.exit`, `Book.exit`, `take_exit_request` (slot, instance, harness), the derive's
   `Exit` role and every `Output<ExitRequest>` field (core: SEV, ArmStateBranch, NVIC/SCB/DCB/FPB/SysTick writes;
   peripherals: USART and TIM `pend_check`, GPDMA). The instant after a core call that changed nothing is skipped by
   A-skip-empty-instants (whose `on_exit` part this supersedes).
4. Stop → `on_event(event)` after the instant of the run's slow paths (step 5) has delivered every event up to the
   CPU position; `Ran` where no instruction event stopped the run (§2). PC convention unchanged: the next
   instruction for `Ran`/`Wait`/SVC (and `Pending`: no instruction ran), the faulting instruction otherwise.
5. Guard drop collects the core's effects; event rounds and commit phases until quiet, plus the clock lines'
   quiet-point step (own lines set, machine lines adopt, consumers delivered; the instant may go on,
   clock-one-source.md §1; builder-and-ports.md
   "Instant semantics and nets"). **Clean instants are skipped (A-skip-empty-instants part 1, human 2026-10-26;
   lazy-reconcile.md §1):** if nothing is due and every touched slot is clean, the instant only advances the time
   and ends the touched slots. Not clean (`System::is_quiet`, tested at the instant on the touched slots; no cost per
   handler): output values listed (a state output that went back is not), warnings to stamp, an event output that
   emitted (consumed or not: its buffer is emptied at the end), a touched slot with own clocks (its quiet point
   sets the lines from the model state); the slots of an instant dropped at the round limit keep pending changes
   listed. A timer a handler armed due now needs no test: the agenda has it due.
   `Machine::set_skip_clean(false)` turns it off (differential tests: results, warnings with their instants,
   counters, time and cycles are the same either way).
6. `run_mode()` (re-queried after every delivery to the core): Running → `on_event(Pending)` first if a handler ran
   on the core since its last call (§2), then the next slice; Stepping → likewise, then `Engine::step` (one
   instruction, then `on_event(Ran)`); Sleeping → jump to the next event or input to the core (an input to the core
   gives `on_event(Pending)`, which wakes it if due); Halted → time frozen, probes get `Halted` (no probe and no host
   input: `run_for` returns `Exit::Halted`); LockedUp → §7.
   Cost (review, irq-path-analysis rows): per stop unchanged (~1.15 k Ir; ~0.9 k with the fast path); each non-pure
   core handler or helper that did not end the block before costs a stop, ~2.0 k Ir with A-skip-empty-instants
   (~3.3 k without; S3 IRQ +5.6 % for `cpsid i` before `wfi`); S2 −1.3..−2.5 % (`pend_check` and `irq_check` removed).
- **Guest state during a run (human 2026-10-29, joint JIT design Q2):** only the compiled code and helpers read or
  write the guest registers r0-r15, xPSR and the flags during a run; MMIO slow paths, including the core's own
  register window (NVIC, SCB, SysTick, DWT, FPB, DCB hooks), never do. Exception entry/return happen in `on_event`,
  between runs; DCRSR acts only while Halted; the core's own `#[on(..)]` reactions (e.g. SysTick expiry)
  never see them either. Enforced by types (A-core-state-split, CS-1 (a), human 2026-10-30): the guest registers
  are not a field of the core model; they sit next to it in `CoreInstance`, and only `on_event` (exception
  entry/return, between runs), reset, the JIT helpers and the debugger (through a `Halted` token) get
  `&mut Registers`. For the machine internals the same: `RunEnv::access` gives `cpu_access` only `instance_mut()`
  (the core model), so no MMIO slow call can reach the register block: enforced by types (A-core-state-split);
  the former debug check "the block is unchanged across every slow call" is removed. Region steps of the joint JIT design keep
  guest state in host registers on this basis.

## 5. Exceptions and interrupts
- Interrupt lines are `Level` inputs of the core (`cpu.ports().irq[n]`); pending latching, priorities, masks and
  the NVIC/SCB registers are core state. A write to an NVIC/SCB register is a plain register write of the core.
- When an interrupt is taken (human 2026-10-26/27, A-core-boundary): a line change during a run ends the block
  (consumed output, §4 step 3), the instant delivers it to the core, and the core takes it in the `on_event` of that
  stop; a line change in an instant outside a run (a timer, after an exception entry's cycles) is a handler on the
  core, so the next run starts with `on_event(Pending)`; a core write that enables or pends one (NVIC, `CPSIE`,
  `MSR BASEPRI`) ends the block as a non-pure core handler or helper. In every case the interrupt is taken before
  the next instruction after its event, as before.
- Fault sources: ISA traps (`sim_isa_thumb::Trap { Undefined, Svc, Bkpt, Usage(..) }`) and architecture-neutral
  bus faults (`CoreEvent::BusFault`); the core maps them to CFSR/HFSR/BFAR/MMFAR. **[human]**

## 6. Debug
- Probes (`Probe` trait, `DebugAccess` = bus access through the access port, `Semihosting`, `Gdb`) as decided in
  builder-and-ports.md "Debug probe" **[human]**. Because the DCB is part of the core, a debugger's DCRSR write
  completes synchronously: S_REGRDY is set at once (allowed, debug.md §1) and DCRDR is valid on the next read in
  the same `on_event`. No probe state machines for register access; no extra delivery mechanism.
- Access attributes **[human 2026-10-20, revised]**: every access carries neutral bus attributes (AMBA HPROT-like)
  `Mmio::attrs: Attrs { privileged, debug, master: MasterId, kind: AccessKind }` (later `secure`; `kind`:
  A-attrs-kind, `CoreAccess` carries it in its `attrs`); the framework only carries them.
  The CPU's privilege comes from the core (mode, CONTROL.nPRIV), the debugger sets `debug`, bus masters pass
  `privileged` per access (`Bus::read/write(.., privileged)`; GPDMA per channel), the machine fills `master`.
  Checks are model behavior where silicon checks: the core decides privilege of its window in its `check` method
  (STIR with CCR.USERSETMPEND, DHCSR.C_DEBUGEN ignoring software writes as plain `if`s); peripherals with own rules
  (GPDMA privileged channels, RCC_PRIVCFGR) likewise; SoC bus filters (U585 GTZC; Arm MPC/PPC) are models in the
  bus path in front of windows (mechanism: separate decision). Replaces `Initiator`, `#[privileged]`,
  `#[debug_only]` (built in A-model-v3; replaced in A-core-ppb).
- Run control: halt, step and resume are DHCSR writes handled by the core; the machine reads `run_mode()`.
  Stepping per TopLevel/SteppingDebug (fixed in A-core-scs-split attempt 3). Vector catch moves after stepping
  (TopLevel order) **[orch: source]**.
- Breakpoints: FPB comparators are translate-time hooks (QEMU precedent CF_BP_PAGE): the machine ends blocks
  before breakpoint addresses by re-translating with a smaller `max` (no change to `InstructionSet`); reaching a
  breakpoint exits with `CoreEvent::Breakpoint(addr)` and the core handles the debug event. The entry check is
  skipped only for the first instruction after leaving Debug state. A breakpoint generation counter tells the
  machine to invalidate the covering blocks. **[orch]** (the exit variant: §12.2) DWT watchpoints: later, same
  mechanism on the data side.
  - Built (fpb-mid-block, A-machine-1b S1): no block the dispatcher arrives at starts at a breakpoint (the JIT
    never translates one), so reaching one is a cache miss whose cold path exits `Breakpoint` (at a used-up budget
    `Budget` first): in the middle of a block, of an IT block (the cut block keeps ITSTATE and, cut like the block
    cap cuts, never chains its fall-through), and at the first block of every run (after a WFI wake, an exception
    return, a slice boundary) and step. The cache hit pays nothing (the per-dispatch lookup is gone). Resume
    token: `Cpu::debug_restarts`, a count of Debug-state exits (DHCSR `C_HALT` cleared); a run or step starting at
    a count the executor has not seen run instructions after begins at a breakpoint with the one-instruction
    prefix of the block there (cached by length like the exact budget's prefixes), so the instruction runs once;
    the executor takes the count once the run consumed cycles. A count instead of a flag the core clears, because
    the core learns that an instruction ran only in the deferred `on_event` of the stop, and machine state must not
    depend on where a run is split. Warm and Cold resets keep the count (not architected state; back at 0 it
    would make the first run after a reset a resume, missing a breakpoint at the reset handler), and a power-on,
    which clears the comparators, gives the set a new generation. On a generation change the executor hands the changed addresses to the JIT
    (`Engine::set_breakpoint`), which invalidates through the code-write path the blocks covering the address and
    those ending at it (cut before it), so they are formed again for the new set. Same in JIT, interpreter and
    hybrid, chaining on and off.
- Step mode: `RunMode::Stepping` → the machine uses `Engine::step`; no cache flush. **[orch]**
- Halted freezes simulated time. Host requests while halted are ordered by a sequence key in the host-input log.
  **[orch: determinism]**

## 7. Reset and lockup
- Power and reset are plain ports **[human 2026-10-20]** (builder-and-ports.md "Power and reset"): models declare
  `Input<Power>` (one per supply they hang on) and `Input<Reset>`; behavior is the model's. The core: reset
  asserted or power off → `RunMode::Off` (time advances, nothing executes; also from `Halted`, as a system reset
  ends Debug state); power off/on → initial state (cold), otherwise debug registers survive (warm). Both are a
  `reinit` of the core (human 2026-10-26/27, A-model-reinit; builder-and-ports.md "Power and reset"): cold
  `self.sys.reinit()`, warm `self.sys.reinit_keeping(|new, old| ..)` copying what survives from `old` (a power-on
  register initialization still due from a Cold reset, debug and FPB state: `CortexM::keep_over_warm_reset`,
  core.rs:233-238, with `keep_debug_over_warm_reset`, dcb.rs:135, and `keep_fpb_over_warm_reset`, fpb.rs:97). The
  register block is not part of the core (CS-1 (a), human 2026-10-30, A-core-state-split): it sits next to it in
  `CoreInstance`, and neither reinit touches it, so R0-R12, PSP and S0-S31 keep their values over a Warm reset
  (UNKNOWN architecturally [DDI0553 rB.z §E2.1.402 p.2080-2081]; simulator choice) and `TakeReset` sets the
  architected ones. The JIT's register-block pointer (taken again from `CoreInstance::registers_mut()` after every
  call, sim-engine runtime/frame.rs:218) therefore stays valid over both. On
  release the core notes "reset sequence pending"; the release is a handler on the core, so the machine calls
  `on_event(Pending)` with its CPU bus before the next run (human 2026-10-26/27, A-core-boundary; was
  `on_exit(ExitRequested)` after `irq_check`), which first performs TakeReset (vectors through its own VTOR; vector
  catch VC_CORERESET). A freshly constructed core starts with the reset sequence pending (`start()` counts as a
  handler on the core). `CoreModel::reset` removed **[human 2026-10-20]**. No JIT cache flush for the reset itself
  (code unchanged); a reset that changes the translation `Config` (CCR trap bits, EPSR.T, `stack_limits`) flushes once via §9
  (orchestrator wording 2026-10-20).
- System reset: the reset controller (v1 `ResetController`: SYSRESETREQ pulse → reset line asserted for a
  duration; later the RCC with reset flags, watchdogs, NRST) holds the reset line asserted for a duration; all
  models on the line go into reset and leave it at release, so no machine-side order is needed. Rejected:
  `ResetKind`, reset domains, `b.system_reset(output)` (decided earlier the same day, replaced by wiring), a
  framework-managed power state.
- Lockup: the core enters LockedUp per the pseudocode; like sleep, time advances and the core leaves lockup on
  NMI preemption or debugger halt (debug.md:341); the machine reports it (trace, `Exit::Lockup` only if nothing can
  wake it). Whether the U585 resets on LOCKUP follows RM0456 (to be cited). **[orch: source]**

## 8. Time and clocks
- Core clock seam: `b.core(CortexM::new(..)).clock(rcc.ports().hclk)` — the machine owns the line, budgets from
  it and connects it to the core's `processor_clock` **[human]**. SysTick reference clock: a second line to
  `reference_clock` (U5: selectable in RCC_CCIPR1.SYSTICKSEL — HCLK/8, LSI, LSE — to be verified in RM0456).
- Bus masters during a run: guest memory lent into slow paths; bus-master accesses to plain memory (exception
  stacking, unstacking, vector reads, DMA beats) take the direct memory path, the page test of the interpreter's
  fast path, and the generic bus path only on a miss; debugger accesses always the generic path; the MPU check
  stays in the core before `CoreBus` (human 2026-10-27, A-direct-mem; machine-description.md §4 "Direct memory
  path"); DMA writes to code invalidate blocks (the fast store misses on `CODE` pages); a run never
  passes the next event, it ends at the first instruction boundary at or after it (engine.md "Exact budget")
  **[human]**.

## 9. Translation cache (revised 2026-10-20, human)
- Two kinds of translation dependencies, declared by the instruction set:
  ```rust
  type Config: Copy + Eq;                    // rarely changing (Thumb: CCR trap bits, EPSR.T, `stack_limits`) → JIT flushes on change
  type Entry: Copy + Eq + Hash + Default;    // state at block entry beyond the PC (Thumb: ITSTATE) → part of the block key
  ```
  One table: blocks are keyed by (PC, `Entry`); `Entry::default()` (ITSTATE = 0) uses the fast direct arrays,
  other entries a small hash map; everything is cached. A `Config` change flushes the cache (about once per boot).
  Thumb `Config` bits: `thumb` (EPSR.T), `unalign_trp` and `div_0_trp` (CCR), and `stack_limits`: sticky, set by the
  first non-zero MSPLIM/PSPLIM write (MSR or the debugger's DCRSR), cleared only by a reset (TakeReset), part of the
  core's snapshot; while 0 no stack limit check is emitted (fp-and-stack-limit.md §7.3).
  Replaces the per-context tables and the "uncacheable" workaround (ITSTATE changes with interrupts inside IT
  blocks, so flushing on it would retranslate hot code hundreds of times per second). RISC-V: `Entry = ()`.
- Invalidation: code writes (CPU or DMA), FPB changes (covering blocks), `Config` changes and snapshot restore
  (whole cache and CODE page flags) **[orch]**.

## 10. Snapshots
- Core (registers + the rest of the model), all instances, machine fields (the run mode is the core's) and the
  host-input log position are snapshot data; the JIT cache is not. Probes are not snapshotted: after a restore
  they get `Attached` again and re-initialize (as a debugger unplugged and plugged in; semihosting answers
  unknown file handles with an error) **[human 2026-10-20]**; probe state in snapshots: later if needed.
- Built (A-machine-2 S2): `Machine::snapshot() -> Result<Snapshot, SnapshotError>` and
  `Machine::restore(&Snapshot)`. Format postcard (`sim_periph::state`; human 2026-10-30 Q2), also for the build-time
  copy of every model; `Snapshot::to_bytes` / `from_bytes`. Contents: the description's fingerprint (slot names and
  model types, guest memory regions, numbers of clock lines and pin nets), the end of the last run, the system's own
  fields (time, machine-wide order counter, CPU position, `Book::changed`), the core with its guest registers, every
  guest memory region, the last run's pending stop (`Stop` and its program counter, not the core's event, so the
  core's trap type needs no serde) and the Debug-state exits, every model, every pin net (`NetState`, pending host
  inputs included). Not in it: the JIT cache, probes, taps, pin taps, queued host requests, warnings and counters
  (host attachments; human 2026-10-30 Q5), the host-input log position (A-machine-2 S3).
- Quiet points only: `snapshot` refuses (`NotQuiet`) while a slot is touched (an instant dropped by an
  oscillation, clock-one-source.md §5) or an agenda entry is due at or before now (an input reaction a register
  access deferred, human 2026-10-30 d2-deferred-event (a)). Debug builds run every model's staleness check first.
- Restore in place (human 2026-10-30 Q1): into a machine built from the same description (fingerprint, else
  `Mismatch`); every part is decoded before the first is restored, so a refused snapshot changes nothing. Order:
  the executor (core and registers, memory, pending stop; JIT cache and CODE flags flushed, breakpoints handed to
  the JIT again), the system's fields, every model (`Instance::restore_state`), the pin nets, then the clock lines
  (no timers, `ClockLine::disarm_all`; each takes its first consumer's restored clock input through
  `Timing::adopt_line`, a line without one is off), the own clocks (`Instance::restore_own_clocks`), every model's
  triggers on clock lines and a deferred writer's ranges (`Instance::relink`), the agenda, the engine cache and page
  view (`System::tables_changed`), deferred writers under a tap go exact at the next step, and the probes get
  `Attached` (their instant may set `Book::changed`: the next step calls `on_event`).
- Derived model state is not serialized and no framework hook restores it: a model recomputes it on its next
  access after a restore (human 2026-10-30 s2-rederive; the model API does not change). Built: the Cortex-M
  `ExceptionBits` count is not serialized (decoding recomputes it from the words);
  `Exceptions` marks `top` and the pending/raw/execution priorities as not serialized plus a `fresh` flag,
  recomputed by `Exceptions::ensure_fresh` at the start of `on_event` and of every method that updates them; the GPDMA channel sets (`Masks`) likewise with `synced`, `Gpdma::ensure_masks` at
  the entry points that read them (slot, request, catch-up, `CxCR` write). A quiet point has nothing due, so the
  first `on_event` after a restore may come late without effect.

## 11. RISC-V fit
- `RvCore` implements `CoreModel` + `Cpu`; CLINT/PLIC are external peripherals driving `mip` through `Level`
  inputs (silicon has those as separate blocks); no change to machine, JIT or IR.

## 12. Open for the human
1. ~~Instant semantics~~ decided 2026-10-20 (builder-and-ports.md "Instant semantics and nets").
2. ~~`CoreModel`/`Cpu` contract v2~~ decided 2026-10-20 (§2, §4 step 2).
3. ~~Block-end rule~~ decided 2026-10-20 (§4 step 3).
4. ~~Initiator on MMIO accesses~~ decided 2026-10-20 (§6).
5. ~~Probes after restore~~ decided 2026-10-20 (§10).
6. ~~`b.system_reset`~~ decided 2026-10-20 (§7).
7. ~~Core boundary (`on_event`, `Pending`/`Ran`, `irq_check` and `ExitRequest` removed)~~ decided 2026-10-26/27,
   A-core-boundary (§2, §4 steps 3, 4, 6).

All §12 points are decided.

## 13. Implementation status (2026-10-20)
- Built: A-core-scs-split (exception/debug/stepping logic, monitor, `sim-isa`, trap types, `CoreInstance`),
  A-model-v3 (no framework reset, reconciliation, event-round API, `CoreMut::read/write/at`, removed again in
  A-machine-1a-β: the machine lends the core per call and reaches its window like any window), A-core-ppb (the core
  as one memory-mapped peripheral with `ppb: PpbRegs` + state structs, contract v2, `RunMode::Off` and the reset
  sequence in `on_exit`, power/reset inputs, `Attrs` + `check` replacing `Initiator`/`#[privileged]`/
  `#[debug_only]`, `Bus` with `MasterAccess { addr, size, now, privileged }` (≤5 argument lint; `attrs: Attrs`
  since A-machdesc-2), synchronous
  DCRSR, breakpoints with generation, vector catch after stepping, `CortexMSpec(CortexMConfig)`).
- Built (A-machine-1a-α/α2/α3): the JIT seam (`Engine::run(pc, env, budget)` with registers in place, `Env::config`
  / `Env::entry`, `Engine::step`, exact budget with shortened blocks).
- Built (A-machine-1a-β, crate `sim-machine`): `Cpu` (§2; plus the neutral accessors the loop needs: `pc` /
  `set_pc` on the register block, `privileged`, the processor clock port, `is_exit_target`, the ISA's exit
  conventions `trap_resume` / `wait_exit`, `WINDOW`) and its `CortexM` impl (`cortex_m.rs`; since A-machdesc-4 the trait is in
  `sim-periph` and the impl in `sim-cortex-m/src/cpu.rs`); `on_exit -> Cycles`
  with the `approx:m4` exception cycles (crates/sim-cortex-m/spec/ref/timing-notes.md §5); the builder (`b.core(..).clock(..)`,
  `b.memory`, `b.memory_mapped(m).name().at().size()[.bus_clock()]`, `b.peripheral(m).name()`, `b.connect`,
  `b.probe`, `build()` checks); the run loop as `System::plan` (non-generic) driving the thin `Machine<C>` (non-generic since
  A-machdesc-4, machine-description.md §6a): the
  CPU position is an absolute cycle count on the processor line (`Machine::cpu_cycles` reports it caught up to
  `now` for a core that did not execute, e.g. asleep: never behind `now`, the same for every split; a query,
  so later execution is unchanged; A-cpu-cycles-sleep), a run's budget reaches the first cycle at or
  after the next event or the end of `run_for` (absolute ends), the core acts at its position only after every
  event up to it is processed and only before the end, so any split of a run gives the same result; every exit,
  `Budget` included, goes through `on_exit` once the events up to the CPU position are processed (§4 step 4; e.g.
  the SEVONPEND event latch); the block-end rule plus `irq_check` after every slow path; instants (event rounds
  slot by slot; a commit phase takes all pending state changes at once, commits them, then delivers them, a
  slot's own inputs included, so reactions belong to the next rounds and the result does not depend on the
  registration order; then the clock lines' quiet point: own lines set, machine lines adopt, consumers delivered,
  the instant may go on, clock-one-source.md §1; round limit → `MachineError::Oscillation`); one agenda entry per
  slot, clock line and
  probe; MMIO dispatch (1 KiB page index, `Attrs` from the core / debugger, the access policy of the window's address
  range, which also decides the bus-clock gating consequence: A-access-width); probes
  (`sim_types::Probe`, `Semihosting` in `sim-semihost`); `sim-periph-generic` (`Supply`, `ResetController`,
  `FixedClock`).
- Built (A-machine-1a-γ): generated SVD windows (`sim_periph_stm32::u585`, `sim_types::Window`) and the
  builder's `.name(..).window(w)`; `sim-board-stm32u585`: `CpuOnly` (replaced by `Board` with
  `Assembly::CpuOnly` in A-u585-board-bench, since A-machdesc-5 the composite `CpuOnly`; the M33 core, flash 0x0800_0000 2 MiB, SRAM1-3
  0x2000_0000 768 KiB, SRAM4 0x2800_0000 16 KiB, a `FixedClock` HCLK at the 4 MHz reset clock, the semihosting
  probe; crates/sim-board-stm32u585/spec/ref/memory-map.md), its ELF loader adapter (`sim_loader::LoadTarget` over
  `Machine::write_memory`; the core boots from the vector table at reset release) and the `u585-cpu-only` runner
  (benchmark S1, `./x bench` simulator `ours`). Fixed: the core's `LAYOUT` puts the Thumb front-end's registers
  at their ids (`StateReg::id`); before, blocks wrote ITSTATE into `s3` and the flags into `sp_inactive`..`s2`,
  so a run ending inside an IT block lost ITSTATE and the core never saw the flags.
- Built (A-bus-host): bus-master (DMA) and core stacking accesses reach other slots' windows at the access time
  through the one host object (engine.md "Bus masters reaching peripheral windows").
- Built (A-u585-board-bench): `sim_board_stm32u585::Board` in two assemblies sharing core, memories, bus policies,
  probe, a `Supply` on the core's power input and a `ResetController` (20 µs, RM0456 r7 §11.3.2 p.484) between the
  core's `sysresetreq` and the reset input of the core and (Bench) the RCC, whose peripheral reset outputs reset the other models (A-rcc-periph-reset); since A-machdesc-5 the assemblies are the composites `CpuOnly` and `Bench` (the enum `Assembly` is the trait `Assembly`: program name and `describe(clocks)`): `CpuOnly` (fixed HCLK and HCLK/8 `SysTick`
  reference clocks; runner `u585-cpu-only`, benchmark S1) and `Bench` (RCC, GPIOA, USART1 at their
  nonsecure SVD windows, bus clocks, kernel clock and NVIC lines 61 / 9 per their specs, the core clocked by the
  RCC's `hclk`; runner `u585-bench`, benchmark S2). Secure aliases and GPIOB..GPIOI are not mapped (the RCC
  model gates GPIOA only).
- Built (A-jit-flags part 2, decided 2026-10-21, human: "measure first", S1 −4.9 % host Ir): `CortexMRegisters`
  keeps `APSR.N` and `APSR.Z` as the words `nf` and `zf` in the encoding of `sim_isa_thumb::flags` (QEMU's: the
  last flag-setting result, N = bit 31, Z = word is 0; two words, because MSR, exception return and the debugger
  can set N = Z = 1); C, V, Q stay bytes. `xpsr()` and `set_xpsr_flags()` are the only conversions (MRS, MSR,
  exception stacking and return, DCRDR); the power-on block has the flags clear (`zf` = 1, so not all-zero).
  Layout: the words after `excl_valid`, two reserved bytes, then the byte fields (`Pod`: no implicit padding).
- Not yet (A-machine-1b and later): SVD defaults from a model's own instance; host-input log replay;
  nets, GDB, board files; snapshots (A-machine-2).
- Built (fpb-mid-block, A-machine-1b S1): translate-time breakpoints with the resume token (§6); replaces the
  per-dispatch breakpoint lookup that skipped the first block of every run and missed breakpoints inside blocks.
- Designed, not built (v1.1, human 2026-10-26/27, A-core-boundary): `on_exit(ExecExit)` → `on_event(CoreEvent)`
  with `Pending`/`Ran` (§2), `irq_check` removed (`CoreModel`, executor.rs:168 and `block_end` :270-274,
  system.rs:776), `Pending` before a run on `Book.changed` (§2, §4 step 6), block end after non-pure core
  handlers and helpers only (§4 step 3), `ExitRequest` removed. Supersedes in the A-machine-1a-β bullet above:
  "`Budget` included, goes through `on_exit`" (now `Ran` through `on_event`) and "the block-end rule plus
  `irq_check` after every slow path". Ordered before A-skip-empty-instants part 2, A-model-reinit and
  A-output-deps. Migration (review grep): `irq_check` 31 references, `on_exit`/`ExecExit` 237, `ExitRequest`
  emitters in the core (core.rs, hooks.rs, scb.rs, dcb.rs, fpb.rs, systick.rs) and peripherals (USART/TIM
  `pend_check`, gpdma.rs:252-254); accepted tests changed: sim-machine tests/machine/core.rs:118, 535, 558,
  cortex-m unit tests, usart/tests.rs:207-209, ui pass_ports.rs; protected skills review-merge/SKILL.md:52 and
  implement-peripheral/SKILL.md:32, 43 (edits approved in principle, diff shown before commit).
- Built (A-core-boundary step 1): `CoreEvent` and `CoreModel::on_event` (`irq_check` gone from the trait and the
  machine), the
  `CortexM` fast path and `Pending` completing no step (`take_stepping_allowed(ran)`), a reset sequence followed in
  the same call by what is then due, `Book.changed` set only by handlers that can change the core (not pure reads)
  and read by `plan_core` and the block-end rule, `InstructionSet::helper_may_make_work_due` (Thumb: not `MRS`,
  `CPSID`, `Trap`; `CPS` by its disable bit, an immediate), the machine no longer reads exit requests
  (`Book.exit`, `Effects.exit`, `Slot::take_exit_request` removed).
- Built (A-core-boundary step 2): `ExitRequest` removed from the framework (the type, `Model::exit`, the derive's
  `Exit` role, `take_exit_request` of instance and harness) with every emitter (core: SEV, Arm-state branch,
  NVIC/SCB/DCB/FPB/SysTick writes, the `VTOR`/`SCR`/`CCR`/`CPACR` write hooks, now plain storage; USART and TIM
  `pend_check`, GPDMA); `CortexM::irq_check` removed (human 2026-10-27, option 1: tests check the effect of an
  `on_event` instead). `sys.exit` was never built (A-model-reinit), so nothing to remove there.
