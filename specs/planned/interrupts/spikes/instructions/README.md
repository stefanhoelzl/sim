# The instructions of a window, per simulator

Status: the measurement scripts of [sigbench's time base](../../sigbench-time-base.md), from those of
[irqbench's interrupt kernels](../../irqbench-interrupts-report.md#how-the-numbers-were-taken). Study code, run by hand;
nothing in `tools/` calls it. The numbers are in [the report](../../sigbench-time-base-report.md).

- `count.py` runs benchmarks of the competitor build on sim, QEMU `-icount`, and Renode, and prints a line per run: the
  benchmark, the simulator, the instructions between the triggers, and the trigger handler's instructions, or sim's
  cycles. QEMU and Renode run through their adapters with `common.verdict`'s check, so a line is also a passed run.
- `marks.c` is the TCG plugin that counts the instructions on QEMU and writes the count at given addresses. On Renode a
  hook at the same addresses reads the CPU's `ExecutedInstructions`.

```sh
uv run --no-project python -I specs/planned/interrupts/spikes/instructions/count.py \
    sim,qemu-icount,renode sigbench-periodic coremark
```

It needs the host's `cc`, `pkg-config`, and glib's headers, and writes to `target/scratch/instructions/`.
