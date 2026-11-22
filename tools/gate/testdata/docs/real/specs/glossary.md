# Glossary

The project's terms, one line each, with the doc that explains them.

- **Block**: guest instructions translated as one unit: IR ops ending in one terminator. Loops exist only between
  blocks. See [the IR](../crates/sim-ir/README.md).
- **Clock line**: one framework clock object per produced clock; it counts the cycles of its current epoch. See
  [time model](architecture/time-model.md).
- **Composite**: a struct whose private fields are its parts (`#[derive(Composite)]`); its constructor wires the
  parts, and its public port methods are its outer ports. See [machine description](architecture/machine-description.md).
- **Description**: what a machine is made of and how it is connected; `Machine::build` uses it once to create the
  instances. See [machine description](architecture/machine-description.md).
- **Epoch**: the time base of a clock line, `(t0, tick0, freq)`; a frequency change starts a new epoch. See
  [time model](architecture/time-model.md).
- **Front-end**: the translator from one instruction set to the IR, such as `sim-isa-thumb`. See
  [the IR](../crates/sim-ir/README.md).
- **Gate**: the checks that decide what counts as done: the fast gate (`./x gate fast`) while working, the merge
  gate inside `./x merge`. See [gates](process/gates.md).
- **Instance**: what runs: models in slots, memories as machine-owned buffers, and the core as executor. See
  [machine description](architecture/machine-description.md).
- **Item**: one unit of work that one implementer builds and a reviewer checks, named by an ID such as
  `A-docs-cleanup`. See [roles and flow](process/roles-and-flow.md).
- **Laziness**: the design rule that nothing is computed or scheduled unless something can observe it at that
  time. See [laziness](architecture/laziness.md).
- **Oracle**: another implementation the simulator is compared with: Unicorn and QEMU for instructions and test
  firmware; when they disagree, a hardware capture decides. See [testing](architecture/testing.md).
- **Port**: a connection point of a component: bus or signal input or output, or the warning output. Ports are
  handles that the machine resolves, not pointers. See [machine description](architecture/machine-description.md).
- **Protected file**: a file that only named roles may change, such as accepted specs, L3 tests, and golden
  outputs. See [gates](process/gates.md).
- **Requirement ID**: `<P>-<nnn>-<slug>`, such as `USART-001-register-windows`; the slug never changes. See
  [writing style](process/writing-style.md).
- **Route cache**: the keyed view of the engine cache: for an address, width, and direction, the answer of the
  MMIO path. See [MMIO route cache](architecture/mmio.md#the-route-cache).
- **Slot**: the machine-owned place of one peripheral model; models refer to each other only through ports. See
  [peripheral model](architecture/peripheral-model.md).
- **Test layers**: L0 unit, L1 instructions, L2 core and exceptions, L3 peripherals, L4 firmware, and L5 system
  properties. See [testing](architecture/testing.md).
- **`Trigger`**: a model field armed on a clock line or on simulated time; a match runs the model's
  `#[on(..)]` reaction. See [peripheral model](architecture/peripheral-model.md).
