# Rebuild: spike reports

Measurements of mechanisms before the design is agreed. The code of each spike is on its study branch.

## Files
- [e2-slowpath.md](e2-slowpath.md): the cost of a call from generated code into model code (`study/rebuild-e2-slowpath`)
- [backend.md](backend.md): our own x86-64 backend against Cranelift, with loop regions (`study/rebuild-backend`)
- [pinned.md](pinned.md): guest state traffic, the budget register, pinned guest registers (`study/rebuild-pinned`)
- [stencil.md](stencil.md): a copy-and-patch backend against our own (`study/rebuild-cnp`)
- [startup.md](startup.md): start-up, the interpreter as first tier (`study/rebuild-startup`)
- [mmio.md](mmio.md): the MMIO read path, direct-call writes, memoization, interest (`study/rebuild-mmio`)
- [irq.md](irq.md): where a timer interrupt's instructions go, and stops taken inside the run (`study/rebuild-irq`)
- [flags.md](flags.md): flag representation, dead flag stores across units, conditions from operands (`study/rebuild-flags`)
- [dma.md](dma.md): DMA as declared transfers against the RAM fast path, beats to peripherals, arbitration (`study/rebuild-dma`)
- [core.md](core.md): the framework core on the bench board: operation record, timelines, triggers, delivery, agenda, transfers (`study/rebuild-core`)
