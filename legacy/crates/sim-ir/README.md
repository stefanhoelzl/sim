# sim-ir

Read first: [Engine](../../specs/architecture/engine.md)

The architecture-neutral block IR between the ISA front-ends (`sim-isa-thumb`, later `sim-isa-rv`) and the
Cranelift JIT in `sim-engine`. A front-end translates guest code into a [`Block`] through the [`Builder`], which
checks every IR rule; the JIT compiles the block, and a test-only evaluator runs it as the reference.
Architecture specifics live in the front-ends and core models only.

```text
 front-end ── ops ──► Builder ── finish ──► Block ── optimize ──► Block ─┬─► JIT lowering
 (sim-isa-thumb)      checks each rule                                   ├─► interpreter
                                                                         └─► evaluator (tests)
```

## Concepts
- [`Block`]: a list of [`Op`]s in SSA form over typed [`Val`]s, with forward-only branches, ending in one
  [`Terminator`] (`Jump`, `Branch`, `Indirect`, `Trap`, or `Wait`).
- Types: `I1`, `I8`, `I16`, `I32`, and `I64`; values are zero-extended in a `u64`. `F32` and `F64` are reserved,
  and the builder rejects them.
- Identifiers: `RegId`, `HelperId`, `TrapId`, `WaitKind`, and `LabelId`. The front-end or core model defines
  them; the IR gives them no meaning.
- [`Translation`]: a well-formed block, the guest bytes it covers and whether it leaves the default entry state
  (the JIT chains it only then), the front-end output the JIT compiles.
- [`semantics`]: the exact meaning of the pure ops, the reference for the JIT lowering.

## How it works
The [`Builder`] checks each op as it is appended, and `finish` returns the first violation as a [`VerifyError`]:
- The first op is `InstrStart` at the entry PC, and no `InstrStart` is inside a conditional region.
- Values are in SSA form with dominance: a value defined after a `BranchIf` is invisible from its label on.
- Each op is typed, and each register has one type per block.
- Labels are allocated by the builder, forward-only, and defined once, and every target is defined.
- Value and label indices are below [`MAX_INDEX`].

`Block::replay` rebuilds a block from stored ops through the same checks. The [`passes`] change a block and keep
it well-formed: [`passes::optimize`] folds constants and removes unused pure ops, unused flag outputs, and
register writes overwritten before any read. [`passes::optimize_reading`] also replaces a data load at a constant
address with a constant when the caller supplies the value.

## Details and edge cases
- `BinOp` operands and result share one type; `I1` allows only `And`, `Or`, and `Xor`. Shift amounts are not
  masked: a shift by the width or more gives 0 or the sign fill. Rotates are modulo the width.
- Division takes its edge cases as parameters: `DivByZero` is `Zero` (Arm), `AllOnes` (RISC-V DIV), or
  `Dividend` (RISC-V REM); `DivOverflow` is `Wrap` or `Saturate`.
- `AddCarry` and `SubBorrow` return their flags as `Option<Val>`, so the dead-flag pass can drop them.
- A `Helper` may read and write any state and may fault.
- `Load` and `Store` carry the access's `AccessKind` (from `sim-types`, as the bus sees it) and an
  `unprivileged` flag: an Arm `LDRT` or `STRT` is a `Data` access with the flag set, made unprivileged whatever
  the core's privilege. The machine turns the flag into the bus attribute `Attrs::privilege`. Only a privileged
  `Data` load is folded by [`passes::optimize_reading`].

## Guarantees
- A block is well-formed by construction: only the builder creates one, and only the passes change one.
- An optimized block stops early only at a memory access, a helper call, the end of an instruction with a memory
  access or helper call, and the terminator; never at an arbitrary `InstrStart`.
- RV32IMAC with Zicsr and Zifencei maps onto the IR without additions; ops only Arm needs cost RISC-V nothing.

| RV32 group | IR |
|---|---|
| LUI, AUIPC | `Const` (AUIPC: a PC-relative constant computed by the front-end) and `SetReg` |
| ADD, SUB, AND, OR, XOR, SLL, SRL, SRA (and immediate forms) | `Bin` (the front-end masks the shift amount to 5 bits) |
| SLT, SLTU (and immediate forms) | `Cmp`, signed or unsigned |
| x0 reads and writes | the front-end emits `Const 0` or drops the `SetReg` |
| JAL, JALR | `SetReg(rd, pc+4)` and `Jump` or `Indirect` (JALR clears bit 0 with `Bin And`) |
| BEQ, BNE, BLT, BGE, BLTU, BGEU | `Cmp` and `Terminator::Branch` |
| LB, LH, LW, LBU, LHU, SB, SH, SW | `Load` (signed flag) or `Store`, `AccessKind::Data`, not unprivileged |
| MUL, MULH, MULHSU, MULHU | `Bin Mul`, `MulHiSigned`, `MulHiUnsigned`, `MulHiSignedUnsigned` |
| DIV, DIVU, REM, REMU | `Bin` with `DivByZero::AllOnes` (DIV, DIVU) or `Dividend` (REM, REMU) and `DivOverflow::Wrap` |
| LR.W, SC.W | `Load` and `SetReg` of a reservation state field; `GetReg` and a conditional `Store` |
| AMO*.W | `Load`, `Bin`, and `Store`, atomic because one host thread runs the machine |
| FENCE, FENCE.I | `Helper` (FENCE.I invalidates translated code) |
| ECALL, EBREAK | `Terminator::Trap` |
| WFI | `Terminator::Wait` |
| CSRRW, CSRRS, CSRRC (and immediate forms) | `Helper` into the core model |
| MRET | `Helper` and `Indirect` |
| C extension | the front-end expands it to the base forms |

## Limits
- Branches inside a block go forward only; loops exist only between blocks.
- Floating point runs in helper calls; the IR has no floating-point types yet.

## Decisions
- Flags are separate values and separate state fields (N, Z, C, V, Q, and GE); xPSR is assembled only on MRS and
  exception entry. Why: a pass removes the flag computations no instruction reads.
- Branches inside a block go forward only. Why: conditional execution (IT blocks, conditional stores) needs no
  more.
- Floating point first runs in helpers with an exact software implementation; inline host FP comes later as a
  guarded fast path, only after a measurement shows the need. Why: FPSCR flags, denormals, and NaN handling must
  be exact.
- The evaluator is test-only, never an engine; the engine's interpreter is tested against it like the lowering.
  Why: the evaluator stays an independent oracle.
- Each guest instruction starts with `InstrStart`, which carries its cycles. Why: constant block cost, exact MMIO
  time, single-step and breakpoint positions, and IRQ check points.
- `HelperId`, `TrapId`, and `WaitKind` belong to the front-end or core model. Why: the IR stays
  architecture-neutral.
