# Register DSL

Crates: `sim-periph`, `sim-regs-macro`, `sim-svd`, `sim-periph-stm32`, `sim-cortex-m`
Read first: [peripheral model](peripheral-model.md)

A peripheral model hand-writes only its behavior. Register storage, field cells, field modes, byte lanes,
reserved bits, and the decoding of register accesses have a generator: from an SVD file and an override file for
STM32 peripherals, and from a hand-written register list for the core's registers. A model then names the fields and
registers that need code with one `#[read]` or `#[write]` method each; every other field is plain storage. The page
for model authors is [model](../../docs/reference/model/model.md#register-fields).

```text
 SVD + overrides ──► svd2regs (sim-svd) ──► committed <x>_regs! ──┐
                                                                  ├─► #[model(regs = <x>_regs)]
 hand-written register list (core SCS: ppb_regs!) ────────────────┘   (sim-regs-macro)
                                                                            │
 model: #[read(REG.FIELD)], #[write(REG)] ─────────────────────────────────►│
                                                                            ▼
                     field cells and accessors, the hidden trait of the methods,
                     the register image and its layout, the model's register table
                     (locate, check, read, read_pure, write, peek)
```

## Concepts
- **Register list** (`<x>_regs!`): a `macro_rules!` macro that hands `#[model]` the registers of a peripheral: per
  register its offset, reset values, and fields; per field its bits, access type, values, the parameters it
  `requires`, the reset kinds it `survives`, and the index type of an array.
- `FieldModes`: per-bit masks `ro`, `wo`, `w1c`, `w0c`, `w1s`, `w1t`, `rc` (read clears), `rs` (read sets),
  and `wonce`.
- **Field cell**: the cell of one register field without a read method, `self.cr1.ue`; a field array gives an
  indexed cell, `self.rtsr1.rt[n]`, and a register array an indexed group, `self.cxcr[c].en`.
- **Read and write methods**: `#[read(REG.FIELD)]`, `#[write(REG.FIELD)]`, `#[read(REG)]`, and `#[write(REG)]` on
  methods of `Model`; the macro moves them into a hidden trait, so model code can't call them.
- **Register accessor**: `self.isr()`, for a register whose fields are all cells or read methods without a request;
  it reads the fields with read methods, `self.isr().txe()`.
- **Register image**: where a model keeps its register words, laid out by register offset, with a static layout
  that says which kinds of the engine each register allows ([Register image](#register-image)).
- `svd2regs`: the binary of `sim-svd` that turns an SVD and its overrides into a register list.
- **Plain register**: a register without methods whose bits are only read-write, read-only, or reserved.

## How it works
### Generators
- `svd2regs` emits only what's SVD-specific: the instance enum with names and base addresses, and the register
  list `<x>_regs!` with the descriptors and the enumerated field values from the SVD and the overrides. The
  repository holds the output; `./x regs` regenerates it, and the build never needs the SVD.
- `#[model(regs = <x>_regs)]` hands its module to the list's macro, which calls the attribute macro again with the list
  appended. The expansion holds the model's register storage (`RegStorage`, hidden), its field cells and their
  accessors, the register accessors, the hidden trait of the read and write methods, the register image's layout,
  and the model's register table. A field whose `requires` condition the parameters don't meet doesn't exist; a
  `survives(kind)` mark keeps the field over a reset of that kind.
- The expansion gives each field whose values cover every bit pattern its enum, and each 1-bit enum field
  `From<Enum> for bool` and `From<bool> for Enum`. A model gives a register a reset value that differs from the
  list's through the register's reset method, `#[reset(REG)] fn ..(&self) -> u32`, which reads only the parameters:
  the build and every reset that doesn't keep the register take its value, masked to the implemented bits. A
  register array and a register with reset values by parameter (`reset(p = V)`) have none, and a register has at
  most one.
- SVD `dim` registers become register arrays; a `dim` cluster becomes one array per register of the group,
  named `<GROUP>_<REG>`, all with the group's stride. Nested arrays, clusters without `dim`, and register or
  cluster `derivedFrom` fail; a peripheral `derivedFrom` resolves.
- `svd2regs --map <device.svd> <out.rs>` emits one `sim_types::Window` constant per peripheral instance,
  committed as `sim_periph_stm32::u585`.
- The details of the list's syntax, the attribute's keys, and their checks are in the `sim-regs-macro` rustdoc.

### Access semantics
- A write of a size at a byte lane changes only the addressed lanes. Per bit: read-write takes the new value,
  read-only keeps the old one, `w1c` clears the bits written as 1, `w0c` clears the bits written as 0, `w1s`
  sets, `w1t` toggles, and `wo` stores a bit that reads as 0.
- A read returns the stored value masked to the implemented, readable bits; then `rc` bits go to 0 and
  `rs` bits set. `peek` never applies read side effects.
- Bits outside `implemented` stay reserved: they read 0 and ignore writes.
- A byte, halfword, or unaligned access inside a word acts on its byte lanes, without a warning, as the hardware
  does; an access across a word ends with `BusError::BadAccess`.
- The model's policy decides an offset without a register: `unmapped` is `RazWi` (default, with a trace warning) or
  `Fault` (`BusError::Unmapped`), a key of `#[model]`.
- The window is the register list's: `svd2regs` writes `window <bytes>;` from the SVD's address block, which the
  instances of a block share; the window of a Default Stub is its slot in `regs/stubs.toml` where the reference
  manual's memory map differs. A list without one ends its window with its last register.

### Register methods
| Method | Signature | Meaning |
|---|---|---|
| none | | plain storage: bus writes through the field modes, model updates through the field cells |
| `#[read(REG.FIELD)]` | `fn(&self[, fx][, req: FieldRead<R>]) -> V`, or `-> impl Timeline<Value = V>` | a view: the field has no cell, the method is its one source of truth |
| `#[read(REG)]` | `fn(&mut self[, fx][, req: <Desc><Reg>Request]) -> u32` | a read action: its effects, such as a FIFO pop, are in the method |
| `#[write(REG.FIELD)]` | `fn(&mut self[, fx][, req: FieldWrite<R, V>])` | stores into the field's cell when and if it decides to |
| `#[write(REG)]` | `fn(&mut self[, fx][, req: <Desc><Reg>Write])` | decides the whole register's write |

- A read method returns the field's or the register's value, or a timeline of it; the framework keeps the readable
  bits of the addressed lanes and then applies the read actions. A time-dependent value comes from a timeline:
  the method returns it, or an action asks `fx.value(&timeline)`, which keeps the memo until the timeline's next
  change ([timelines](timelines.md#read-methods-that-return-timelines)).
- A read method's request, `<Desc><Reg>Request`, is the bus request behind accessors that record what the method
  reads: the offset is the same for every read of the register, while the attributes, the size, and the lanes
  (`req.lanes()`, the bit mask of the addressed byte lanes in register position) differ from read to read, so a
  call of one makes the method's memo direct.
- A write method's request, `<Desc><Reg>Write`, has `req.written()`: the value written to the whole register, typed,
  with the generated field getters (`req.written().dir()`), and `req.lanes()`. The dispatch builds it for the
  register the access addresses, so a write method can't store into another register: no run-time check. Its
  written value and a field request's are the written lanes over the register's stored word, merged once per
  register write; a whole-word write reads no stored word.
- Its read methods serve a register that has a register read method or whose fields all have read methods. Such
  a register has no word in the block, no write-once locks, no field cells, no snapshot entry, and no reset. The
  macro refuses `wonce`, `rc`, and `rs` bits and a reset method on it. Its write methods see the written lanes over
  its reset value from the register list, and a bus write without a write method changes nothing.
- A field's methods take the field requests, typed by the register's marker `<Desc><Reg>`: `FieldRead<R>` with the
  same recorded accessors, and `FieldWrite<R, V>`, whose `req.written()` is the field's value and `req.register()`
  the whole written register.
- The field write methods of one register write see the register's values from before the write, their own
  field's included, and the changes of the write take effect together, at the end of the register write: a field
  method's store goes into a pending word, which one tracked store writes when the register write ends. A register
  write method (`#[write(REG)]`) sees its own stores. An error leaves the register and its write-once locks as
  before the write.
- A view (`&self`) may take `fx` only to warn; a read with a side effect takes `&mut self` and is a read action.
  A register with `rc` or `rs` bits mutates even with a view.
- A method on a register or field array takes the element's index after the request: the `PortIndex` type the list
  names for the array, or `usize` where it names none.
- Register methods have no bus port: a register access starts bus traffic at the earliest in a later event, a
  timer it arms or the reaction of an input it changes.
- `#[alias(REG, offset = <expr>)]` on the model forwards an access of one register to another register of the same
  model at a computed offset, whose own method runs as for a bus access (TIM's `DMAR`).

### Access check
An access rule, `#[access(REG.FIELD, ..)] fn ..(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError>`, decides
from the access's attributes and the model's state how the fields it names behave for an access
([model.md](../../docs/reference/model/model.md)): a change of a cell it reads decides the next access again. A
target `REG` names all of a register's fields, a field array `FIELD` all its elements, and a
rule that takes a third parameter gets the element of the register array the access goes to, typed by the array's
index type. A rule over some
fields of a register with a register read or write method doesn't compile. Before any effect of an access to a
register, and to the target of an alias register, the generated `RegisterMethods::RULES` runs each rule over the
register's fields in source order: the first `Refuse(e)` ends the access with `e`, and the machine raises a BusFault
for the CPU; a `Hide` hides the rule's fields. A hidden bit is no addressed bit (`Access::lanes`): it reads 0, a
write leaves it, and the read and write methods of a hidden field don't run; a view of a register with a hidden
field runs for its memo, and the hidden bits of its value read 0. A register with every addressed bit hidden
runs none of its methods. A register under a rule has no plain image kinds: every access reaches its rules or their
verdict. A model
without rules has no hidden bits, and the register table compiles the steps of hiding out (`RegisterMethods::RULED`).
On a chain, the walk runs the rules in front of the window's fields (`ModelDef::RULES`, through `Instance::rules`):
the place keeps a refusal or a hide per attribute value and the cells the rules read, a change of one of those cells
decides the next access again, and a window access whose verdict hides bits runs no rule again. A verdict that hides
nothing leaves the rules to the window, as on a path without a walk.
`NeutralAttrs` carries the privilege level, the security domain, the debug flag, and why the master makes the
access (a data access, a fetch, stacking, or a vector fetch), not whether it reads or writes.

An offset without a register answers by the framework's rule: read 0, write ignored, `Warning::Unmapped`. Two keys
of `#[model]` serve the register-policy layer: `check = Model::check`, an optional `fn(&self, reg: Option<RegId>,
attrs: Attrs, dir: AccessDir) -> Result<(), BusError>`, which runs before the rules (`None` for an offset without a
register, which the register-policy layer asks it for), and `unmapped = Fault`, which answers such an offset with
`BusError::Unmapped`. A model with a check has no plain registers. The core's check decides only its offsets without
a register.

### Register image
A model keeps its register words in its [register image](../glossary.md), `RegisterImage<P>`: `P` pages of 1 024
words (from the extent of the register list and the register count, at least 1). Slot `offset / 4` holds the stored
word of the register at `offset`; slot `extent / 4 + index` is the view slot of register `index`, used only by a
register with a read method. Both are constants of the model type, so a model access is the image pointer plus a constant, and a register
read is one relaxed load; `RegMut` writes its word back when it drops, only if the word changed. The storage, the
instance (which keeps the image across a restore: [peripheral model](peripheral-model.md#registers)), and the
engine's mappings share the image.

The layout of the image is static, a generated constant of the model: per word of the extent its register, and per
register its store mask, the implemented bits less the read-only ones; and per register its allowance:
`ALLOW_LOAD` (no read method, no read-clear or read-set field, no write-only bit, no access check or rule),
`ALLOW_STORE` (plain, no register method, no write-once bits, no access check or rule), `ALLOW_VIEW` (a view read
method, no read-clear or read-set field), `ALLOW_FORMULA` (a view read method that returns `Anchored<Counter>`, which gets no `ALLOW_VIEW`),
and `ALLOW_APART` (a read method: the bus sees its view slot, not its stored word). The layout reaches the machine
through `sim_periph::__private`. The allowance says which kinds the machine may give a register's word
([MMIO](mmio.md#register-image)): a load from the stored word, a load from the view slot, which holds a green read
memo's result, a counter computed from its formula record, and a store masked by the store mask, so the stored word
keeps its read-only and reserved bits, as a write through the model does.

## Details and edge cases
- Field cells: each field of a register is one cell, at its lowest bit; a register without a field list is one
  field, and the list refuses an empty field list and a field mask that isn't one run of bits. A model with a
  register of several fields gives each storage word a lane of 32 cells in one word of the dirty buffer;
  otherwise each word is one cell. A read of one field records its field's cell, a read of the whole word the cells of
  all its fields, and a store writes the cells of the fields whose bits it changed (the store compares the old and
  the new word). The field stores of a register write with field write methods fold into the write, which stores
  the word once at its end. A store to a word with no watched field writes nothing and skips the lookup of the
  changed fields. A reset writes and marks per register word, never per field. Model code writes any field cell,
  whatever its access type: the store puts the field's bits without the field modes, which rule only the bus (a bus
  write leaves read-only bits and clears write-1-to-clear bits on a written 1).
- Private words: a model's words are in a hidden `RegStorage`, whose fields only `sim-periph` reaches, so model code
  reads a word only through the recording accessors the macro generates, and writes it only through its field cells
  and a `RegMut`; no read or write of a word goes unrecorded.
- Memoized reads: the framework keeps a memo per field or register with a read method, its answer and the cells it
  read. A green memo answers without calling the method. A red one calls it in a frame and keeps the result:
  always for a view, and for a read action only if it wrote no cell.
- Pure reads: the register table's `read_pure` answers a read that can't change the model (a view, a read action
  whose memo is green and kept no warning, or storage without read actions). The instance then skips its
  reconciliation and the machine its bookkeeping after the handler (`Book::after`), but still counts the handler
  in the instant (`touch`: the handler time); every other access runs the Reconcile step.
- A register read by a value output is never plain. The JIT may load and store plain registers directly,
  which runs no handler, so a value output computed from the register wouldn't get a new evaluation. No check
  enforces the rule, and today it needs none: every register store goes through the model, outside a handler an
  owner reaches a model only as `&M` (compile test `sim-machine` `tests/compile/harness/fail_inspect_write.rs`), and a store in a
  handler writes the field cells, which turns the output's memo red. The rule binds the JIT's direct
  plain-register stores once they're built.
- `peek` (tools, tests, dashboards) uses views and storage only, without read actions, the access check, or the
  access rules, and returns `None` for a register whose read method is a read action.
- Debugger reads are faithful: they take the bus path with the read method and its effects, as a debug probe
  does on silicon.
- A register array has its element `n` at `offset + n * stride`; a field array its element `n` at bit
  `lsb + n * width`.
- What survives a reset is the list's `survives` marks and the model's `#[survives]` attributes.
- SVD `readAction` `modify` and `modifyExternal` make the generator fail.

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

- Supported: a mode change, an added or removed field, a reset value, an added or removed register, a rename, and
  per-instance differences. The generator fails on unknown registers, fields, and keys.
- `requires = "PARAM = VARIANT"` on a field makes it exist only with that parameter variant, or with any one of a
  list of them ([model](../../docs/reference/model/model.md#parameters)); an instance whose parameters rule the
  field out reads it as 0.
- `survives = ["System"]` on a register or a field names the reset kinds it keeps its value through.
- `unmodeled = true` on a register marks a register the model has no behavior for: `#[model]` serves it as
  storage through its field modes and warns `Unmodeled { offset }` at its first access.
- `[[fold]]` entries turn flat per-channel registers into arrays (GPDMA `GPDMA_C0CR` to `GPDMA_C15CR` become
  `GPDMA_CxCR`), with `index = "<Type>"` naming the array's index type (`Channel`). The registers must have equal
  fields, reset values, and unmodeled marks at a constant stride; registers whose layout differs between channels
  fold into one array per layout.
- `[[field_fold]]` entries turn numbered fields of one register into a field array (GPIO `MODE0` to `MODE15`
  become `MODE`), with `index = "<Type>"` naming its index type (`PinNumber`). The fields lie side by side and
  agree in width, access, values, and the reset kinds they survive. A field fold shapes the register list.
- `parameter = { name, values }` in `[block]` names the parameter whose value chooses the instance, one value per
  instance. Where the instances differ in a register's reset value, the list carries each other value with the
  parameter values that choose it; without `parameter`, such a register is an error.
- The full key reference is the rustdoc of `sim-svd`'s `overrides` and `list` modules.

## Guarantees
- Storage of a plain register always equals its bus-visible value: every field cell masks with the implemented
  bits.
- The macros reject at compile time: an unknown register, field, or array, a method on one array element, a
  `#[write]` on a register without bus-writable bits, a second `#[read]` or `#[write]` per field or register, wrong
  signatures, a call of a read or write method from model code, and a bus port on a register method.
- Tests: every field mode, size, and lane in the runtime; golden tests of `svd2regs` on small SVD and override
  fixtures (`demo`, `arrays`) and the real U585 USART block; expansion and compile-fail tests in
  `sim-regs-macro`.

## Limits
- The register image serves only aligned word accesses: a byte, halfword, or unaligned register access is a call
  of the model.
- GPDMA's registers get no kind: every access to them is a call, because GPDMA is a deferred writer, whose catch-up
  must run before a read (`light-catch-up`, [instants](instants.md#invariants-not-enforced-by-types)).
- The core's window gets no image mapping and no kind: its storage reads and its counters, SysTick `CVR` and
  `DWT_CYCCNT`, are calls of the core, because the core's accesses depend on attributes and on state the core
  changes inside a run (the [decisions](../planned/reactive-state/decisions.md) on the core's window).
- A counter on a fractional-picosecond grid (a 48 MHz kernel clock, edges 62 500/3 ps apart) gets no formula
  record and reads through its model: the record is 64-bit integer arithmetic over whole-picosecond grids. A
  128-bit form or a reduction to processor cycles would cover it.

## Decisions
- Only behavior is hand-written; storage and decoding come from the generator. Why: the register mechanics are the same
  for every peripheral.
- The repository holds generated register lists. Why: diffs are reviewable, and the build never needs the SVD.
- One attribute macro, `#[model]`, for SVD lists and hand-written lists. Why: the core's registers and the peripherals
  share one mechanism.
- At most one `#[read]` and one `#[write]` method per field or register, with a request only where the access
  matters. Why: a method takes what it uses, and a request it reads makes its memo direct.
- The field write methods of one register write see the values from before the write, and its changes take effect
  together; a register write method (`#[write(REG)]`) sees its own stores. Why: the hardware samples a register's
  flip-flops before the edge, and all its bits change at once (RM0456 r7 §11.8.49 `LSEBYP`).
- Purity comes from the receiver, and from a green memo. Why: the compiler checks the receiver, a green memo
  proves that nothing the method read changed, and pure reads skip reconciliation.
- A read method takes its read request (a field's `FieldRead<R>`, a register's `<Desc><Reg>Request`), not the bus
  `Request`. Why: its accessors record what differs between the reads one memo answers.
- Register methods have no bus port. Why: no nested bus accesses; bus traffic starts in a later event, as in
  hardware.
- Debugger reads are faithful; tools use `peek`. Why: a debugger sees what a probe sees, and tools never cause
  effects.
- Access rules per field, over the access's attributes and the model's state. Why: a rule names the fields it
  decides, and the framework applies it in front of the field's storage and methods, so a privilege bit per channel
  hides its fields and keeps their storage.
