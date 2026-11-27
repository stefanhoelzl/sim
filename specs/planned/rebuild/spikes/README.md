# Rebuild: spike reports

Measurements of mechanisms before the design is agreed. The code of each spike is on its study branch; each line names
the branch and its tip commit.

## Files
- [e2-slowpath.md](e2-slowpath.md): the cost of a call from generated code into model code (`study/rebuild-e2-slowpath`, tip `690566231`)
- [backend.md](backend.md): our own x86-64 backend against Cranelift, with loop regions (`study/rebuild-backend`, tip `82ec68799`)
- [pinned.md](pinned.md): guest state traffic, the budget register, pinned guest registers (`study/rebuild-pinned`, tip `8adac8823`)
- [stencil.md](stencil.md): a copy-and-patch backend against our own (`study/rebuild-cnp`, tip `077c3ed57`)
- [startup.md](startup.md): start-up, the interpreter as first tier (`study/rebuild-startup`, tip `dee7a2131`)
- [mmio.md](mmio.md): the MMIO read path, direct-call writes, memoization, interest (`study/rebuild-mmio`, tip `c6f09d535`)
- [irq.md](irq.md): where a timer interrupt's instructions go, and stops taken inside the run (`study/rebuild-irq`, tip `10434280d`)
- [flags.md](flags.md): flag representation, dead flag stores across units, conditions from operands (`study/rebuild-flags`, tip `8bd8825a4`)
- [dma.md](dma.md): DMA as declared transfers against the RAM fast path, beats to peripherals, arbitration (`study/rebuild-dma`, tip `9c8b48276`)
- [core.md](core.md): the framework core on the bench board: operation record, timelines, triggers, delivery, agenda, transfers (`study/rebuild-core`, tip `dc9ea92fb`)
- [wasm.md](wasm.md): guest units as wasm on Wasmtime (Winch, Cranelift, Pulley), a Rust model inlined into guest code (`study/rebuild-wasm`, tip `c62a43ef6`)
- [handlers.md](handlers.md): one evaluator of the IR: handlers per instruction form (threaded) and blocks on one x86-64 backend (`study/rebuild-handlers`, tip `6eed38243`)
- [descriptions.md](descriptions.md): instruction descriptions on sixteen Armv8-M instructions: `instruction!`, `#[derive(CoreState)]`, a const IR with if/else, compile-time decode tables (`study/rebuild-descriptions`, tip `ad6d845f7`)
- [direct.md](direct.md): Armv8-M translated directly to x86-64 with a static register map and flags in EFLAGS, compiled at first execution (`study/rebuild-direct`, tip `8e76f13d7`)
