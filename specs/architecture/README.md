# Architecture guidelines

The guidelines that every crate of the workspace follows: how to design, write, and test code.
They hold the rules that apply to every part of the simulator, whatever its design.

Read them in this order: the coding guidelines first, since the testing guidelines build on them.

- [coding-guidelines.md](coding-guidelines.md): the coding guidelines: architecture, types, design quality, errors,
  `unsafe`, determinism, runtime hygiene, and the Public API checklist
- [correctness.md](correctness.md): what "correct" means: each thing that firmware, the host, and a debugger can
  observe, and what's exact about it
- [testing.md](testing.md): the test concept and testing guidelines: the five test layers, their oracles, coverage,
  and mutation testing
- [benchmarks.md](benchmarks.md): the benchmark firmware and its tests, the stop protocol of the simulators,
  `./x bench` and the gate's speed check, and `./x bench-reference` on its cloud machine
- [bench-board.md](bench-board.md): the board of the bench machine, shared by the C model of the competitors and the
  Rust models: the window, the guest's time, the order at one instant, the lines, and the connections
- [bench-peripherals.md](bench-peripherals.md): the bench peripherals on that board, a section each with its registers,
  its rules, and its hand-worked cases
- [bench-dma.md](bench-dma.md): the bench DMA on that board, its channels, its lists, and its 2D unit, with their
  hand-worked cases
- [bench-competitors.md](bench-competitors.md): the board on QEMU and Renode: the C model, its interface for a host,
  the two hosts, and the probe that tests them
- [isa-vectors.md](isa-vectors.md): the ISA vectors across crates: what the ISA gives the generator, the files
  between the steps, a run on the board, and the rows of UNPREDICTABLE words
- [translator.md](translator.md): the translator across crates: descriptions to blocks, the code's registers, the
  budget, the exits and chaining, exactness, and the invariants that span crates
- [signals.md](signals.md): signals and the wiring across crates: the digital signal, the connections, boards, the
  delivery in waves, a reaction's stores, host code's changes, and the core's clock as an input
- [pads.md](pads.md): pads and nets across crates: what a pad does to a net and reads from it, a voltage on a net, the
  net on a board, a pad with no net, and the input register of a port
- [agenda.md](agenda.md): the agenda and timed events across crates: one slot per model and per master, the run loop, a
  sleeping core, the check on the callback path, the early end at an instruction boundary, and the timed filters
- [masters.md](masters.md): the masters beside the core, such as a DMA: their transfers, the order at one instant, the
  one loop of wake-ups, and requests by lines
- [interrupts.md](interrupts.md): interrupts across crates: the exception taken where the engine asks, the core's
  own registers of the SCB, the NVIC, and SysTick, the interrupt lines as the core's inputs, SysTick on the core's
  cycles, and waking
- [floating-point.md](floating-point.md): the FPU across crates: the check before an FP instruction, the native paths
  and the soft float behind them, the context across exceptions with the lazy save, and MXCSR
- [board-programs.md](board-programs.md): the board's programs across crates: a program and its rules, the debugger
  alone on the board, the outcome, what the plan covers, and the replay
- [route.md](route.md): the bus's route across crates: the page table per chip type, the helpers' tables of
  functions, the bus's own routes, and the tree of the pages a window edge splits
- [memory.md](memory.md): memory across crates: the chip as a type, the bus and its targets' views, a transfer at its
  target, the core's side of an access, execute-never, and the code tracking
- [interceptors.md](interceptors.md): interceptors and lazy transfers across crates: the ranges set at run time, when
  the bus catches a master up and how far, the description of a transfer, and code in its output
- [access-site.md](access-site.md): the access site in generated code: the memory map, the inline test, the routines,
  the write limits, the helper's call, the instant, and the patched exit
- [exceptions.md](exceptions.md): exceptions and the run across crates: the budget and the progress, the stepping
  version, the exception and return blocks, derived exceptions, and the stack limits
