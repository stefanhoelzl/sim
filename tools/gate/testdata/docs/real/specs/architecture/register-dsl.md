# Register DSL

Crates: `sim-periph`, `sim-regs-macro`, `sim-svd`, `sim-periph-stm32`, `sim-cortex-m`
Read first: [peripheral model](peripheral-model.md)

A peripheral model hand-writes only its behavior. Register storage, field access, field modes, byte lanes,
reserved bits, and the decoding of register accesses are generated: from an SVD file and an override file for
STM32 peripherals, and from a hand-written register list for the core's registers. A model then names the
registers that need code with one `#[read]` or `#[write]` method each; every other register is plain storage.

```text
 SVD + overrides ──► svd2regs (sim-svd) ──► committed module ──┐
                                                               ├─► register_block! ──► RegisterBlock
 hand-written register list (core SCS) ────────────────────────┘   (sim-regs-macro)    + RegDesc
                                                                                            │
 model impl: #[read(REG)], #[write(REG)] ──► #[register_hooks] ──► RegisterMapped ◄─────────┘
                                             (sim-regs-macro)          │
                                                                       ▼
                               MappedMemory::REGISTERS, the model's Peripheral::MAPPED
                               (locate, check, read, read_pure, write, peek)
```

## Concepts
- `RegDesc`: one register: `name`, `offset`, `width`, `reset`, `implemented` (the mask of existing bits),
  `modes`, and `plain`.
- `FieldModes`: per-bit masks `ro`, `wo`, `w1c`, `w0c`, `w1s`, `w1t`, `rc` (read clears), `rs` (read sets),
  and `wonce`.
- `RegisterBlock`: the storage of a peripheral's registers with its descriptor table; `RegMut` is the handle of
  one register, and `Written` is the old and new value of a store.
- `RegId` and `RegArray`: the constants that name a register or a register array of a block.
- `register_block!`: the one generator of register blocks.
- `svd2regs`: the binary of `sim-svd` that turns an SVD and its overrides into a register module.
- `#[register_hooks]`: the attribute that turns a model's register methods into `RegisterMapped` and the
  model's register table, `MappedMemory::REGISTERS`.
- **Plain register**: a register without methods whose bits are only read-write, read-only, or reserved.

## How it works
### Generators
- `register_block!` takes a register list (`NAME @ offset = desc;`, `NAME[count] @ offset, stride s = desc;`)
  and generates the storage struct (serde), the `RegId` and `RegArray` constants, the descriptor table,
  `index_of`, `COUNT`, `EXTENT`, `new()`, and `Default` with the reset values. A block shared by several
  instances names its instance type and variants (`pub struct UsartRegs(UsartInstance: Usart1, Usart2,
  Uart4);`), stores its instance, and has one descriptor table per instance; it gets `new(instance)`,
  `instance()`, and `DESCS` instead of `Default`.
- `svd2regs` emits only what is SVD-specific: the instance enum with names and base addresses, a
  `register_block!` invocation with the descriptors from the SVD and the overrides, typed field accessors and
  enums, and self-tests. The output is committed; `./x regs` regenerates it, and the build never needs the SVD.
- SVD `dim` registers become register arrays; a `dim` cluster becomes one array per register of the group,
  named `<GROUP>_<REG>`, all with the group's stride. Nested arrays, clusters without `dim`, and register or
  cluster `derivedFrom` are rejected; a peripheral `derivedFrom` is resolved.
- `svd2regs --map <device.svd> <out.rs>` emits one `sim_types::Window` constant per peripheral instance,
  committed as `sim_periph_stm32::u585`.
- The details of both macros, their arguments, and their checks are in the `sim-regs-macro` rustdoc.

### Access semantics
- A write of a size at a byte lane changes only the addressed lanes. Per bit: read-write takes the new value,
  read-only keeps the old one, `w1c` clears the bits written as 1, `w0c` clears the bits written as 0, `w1s`
  sets, `w1t` toggles, and `wo` stores a bit that reads as 0.
- A read returns the stored value masked to the implemented, readable bits; then `rc` bits are cleared and
  `rs` bits set. `peek` never applies read side effects.
- Bits outside `implemented` are reserved: they read 0 and ignore writes.
- The model's policy decides the rest: `unmapped` is `RazWi` (default, with a trace warning) or `Fault`
  (`BusError::Unmapped`); `size` is `Lanes` (default, with a trace warning), `LanesSilent`, or `WordOnly`
  (`BusError::BadAccess` for other accesses).

### Register methods
| Method | Signature | Meaning |
|---|---|---|
| none | | plain storage: bus writes through the field modes, model updates through masked setters |
| `#[read(REG)]` | `fn(&self, req: &Request) -> Response` | pure: the read cannot change the model |
| `#[read(REG)]` | `fn(&mut self, req: &Request) -> Response` | mutating: the read's effects, such as a FIFO pop, are in the method |
| `#[write(REG)]` | `fn(&mut self, req: &Request) -> Response` | stores with `self.regs.<reg>_mut().store(req)` when and if it decides to |

- A read method returns the register value or a bus error; the framework keeps the readable bits of the
  addressed lanes and then applies the read actions. A time-dependent value comes from `req.at`.
- Purity comes from the receiver. A register with `rc` or `rs` bits mutates even with a `&self` method.
- `store(req)` writes the request's byte lanes through the field modes and write-once locks and returns
  `Written { old, new }` with typed values. A request outside the register's word is a bug of the model's
  write method, and `store` panics naming the register. The written bits come from `req.data_word()` and
  `req.lane_mask()`. A write method answers `Ok(0)` or a bus error.
- A register array takes one method for the whole array, `#[read(ISER[n])]`, with the element number as the
  first argument after the receiver.
- Register methods have no bus port: a register access starts bus traffic at the earliest in a later event, a
  timer it arms or the reaction of an input field it restored.

### Typed accessors
Per register the generated module has `cr1() -> Cr1` (a copy) and `cr1_mut() -> Cr1Mut<'_>` (the handle), and
per array element, for example, `gpdma_cxcr(n)` and `gpdma_cxcr_mut(n)`, which panic if `n` is not an element. Field getters return `bool`, `u32`, or a generated enum.
Setters exist only for writable fields; model code uses them for internal state changes, which bypass the bus
field modes. `set_bits` and every setter mask with the instance's implemented bits. Hand-written lists without
typed values store through `RegisterBlock::reg_mut(index)`.

### Access check
`#[register_hooks(.., check = Self::method)]` names an optional `fn(&self, reg: Option<RegId>, attrs: Attrs,
write: bool) -> Result<(), BusError>`, called before any effect of an access to a register (`None` for an
offset without one); the register-policy layer asks it too before it answers an offset without a register or
raises a policy warning. An `Err` ends the access, and the machine raises a BusFault for the CPU. A model with a
check has no plain registers. `Attrs` carries the privilege level, the security domain, the debug flag, the
master, and the access kind.

## Details and edge cases
- Pure reads: `MappedMemory::read_pure` answers a read that cannot change the model (a `&self` method, or
  storage without read actions). The instance then skips its reconciliation and the machine its bookkeeping
  after the handler; every other access is reconciled.
- `peek` (tools, tests, dashboards) uses `&self` read methods and storage only, without read actions or the
  access check, and returns `None` for a register whose read method takes `&mut self`.
- Debugger reads are faithful: they take the bus path with the read method and its effects, as a debug probe
  does on silicon.
- A register array is a `RegArray { first, len, offset, stride, writable }`: element `n` is stored at index
  `first + n` and addressed at `offset + n * stride`. `RegisterMapped::HOOKED` and `RegisterMapped::READS`
  have one entry per storage index.
- A register block has `new()` with the reset values only; what survives a reset is model code.
- SVD `readAction` `modify` and `modifyExternal` are rejected by the generator.

### Overrides
`crates/sim-periph-stm32/regs/<ip>.overrides.toml` fixes and extends the SVD; every entry cites its source:

```toml
[[override]]
reg = "ICR"; field = "TCCF"; mode = "w1c"; source = "RM0456 r7 66.8.11 p.2852"
[[override]]
reg = "ISR"; field = "UDR"; add = { lsb = 13, width = 1, access = "ro" }
source = "RM0456 r7 66.8.9 p.2846"
[[override]]
peripheral = "UART4"; reg = "ISR"; reset = 0x0080_00C0; source = "RM0456 r7 66.8.9 p.2846"
```

- Supported: a mode change, an added or removed field, a reset value, an added or removed register, and
  per-instance differences. The generator fails on unknown registers, fields, and keys.
- `[[fold]]` entries turn flat per-channel registers into arrays (GPDMA `GPDMA_C0CR` to `GPDMA_C15CR` become
  `GPDMA_CxCR`). The registers must have equal fields and reset values at a constant stride; registers whose
  layout differs between channels fold into one array per layout.

## Guarantees
- Storage of a plain register always equals its bus-visible value: every setter masks with the implemented
  bits.
- The macros reject at compile time: an unknown register or array, a method on one array element, a
  `#[write]` on a register without bus-writable bits, a second `#[read]` or `#[write]` per register, wrong
  signatures, and a bus port on a register method.
- Tests: every field mode, size, and lane in the runtime; golden tests of `svd2regs` on small SVD and override
  fixtures (`demo`, `arrays`) and the real U585 USART block; expansion and compile-fail tests in
  `sim-regs-macro`.

## Limits
- Every register access takes the slow path and the engine cache. The plain marking (`RegDesc::plain`) is kept,
  but no register is accessed inline by generated code.

## Decisions
- Only behavior is hand-written; storage and decoding are generated. Why: the register mechanics are the same
  for every peripheral.
- Generated register modules are committed. Why: diffs are reviewable, and the build never needs the SVD.
- One generator, `register_block!`, for SVD blocks and hand-written lists. Why: the core's registers and the
  peripherals share one mechanism.
- One `#[read]` and one `#[write]` method per register, handed the bus request. Why: a register method works
  like a bus layer, with the time and attributes in the request.
- Purity comes from the receiver. Why: the compiler checks it, and pure reads skip reconciliation.
- Register methods have no bus port. Why: no nested bus accesses; bus traffic starts in a later event, as in
  hardware.
- Debugger reads are faithful; tools use `peek`. Why: a debugger sees what a probe sees, and tools never cause
  effects.
- An access check method instead of per-register attributes. Why: one place decides privilege and debug
  rules, with the access attributes at hand.
