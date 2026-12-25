# Feature 3b: `dmabench`'s kernels

Status: design note, drafted by the lead (2026-12-25). Milestone: [dma](README.md). No public API. Nothing of sim. It
builds on feature 3a's device ([dmabench-device.md](dmabench-device.md)) and on the study's kernels
([the kernels](dmabench-competitors.md#the-kernels), [the rates](dma-report.md#benchmarks-and-phases)).

## Goal
`dmabench` as firmware: the study's ten kernels, each an ELF of its own, and their mix, running on QEMU with `-icount`
and on Renode with the same output. Done when:
- `bench/firmware/dmabench/` holds `copy`, `message-irq`, `message-poll`, `ring-in`, `ring-out`, `periph`, `list`,
  `2d-poll`, `2d-irq`, and `head`, each as [the study](dmabench-competitors.md#the-kernels) has it and at
  [its rates](dma-report.md#benchmarks-and-phases), each source opening with the patterns it compiles and their
  citations, as `membench`'s kernels do;
- the mix runs them in the study's proportions, each within half a point of its share, measured as `sigbench`'s mix
  was;
- each kernel keeps the rules of [`irqbench`'s interrupt kernels](../../architecture/benchmarks.md#irqbenchs-interrupt-kernels):
  a call is whole, it takes an exact count of events, and it prints only what counts and data fix; and Renode's
  rules of [the spike](spikes/renode-interrupts.md): it sleeps with PRIMASK set, acknowledges first, and checks no
  SysTick state;
- each kernel checks itself against values it computes without the DMA, and `expected.txt` holds its lines; QEMU and
  Renode print them, 5 of 5 runs each;
- the platform layers have the ten vectors, and the bench clock's rate leaves out sleep and exception entries and
  returns (`tools/bench/rates.py`);
- the kernels are in `common.BENCHMARKS` for the competitors, and `./x bench-reference` runs them on QEMU with
  `-icount` and on Renode; sim's entries wait for feature 5;
- a report, `dmabench-report.md`, has each kernel's share in the mix, its events and units per call, and where a rate
  had to differ from the study's, with the reason;
- `./x gate` passes.

Out: sim's model and `./x bench` (feature 5); the correctness tests of the cases no firmware has (features 6 and 7).

## Risks
- A kernel whose rate the competitors can't hold: the 64-unit table at 1 M units/s leaves 160 bench cycles per unit,
  and Renode's guard and block ends add up to 19 cycles and, once per start, up to 512 instructions
  ([the spike](spikes/renode-interrupts.md)). The kernel prints nothing of that table; where a ring would overrun, the
  author lowers the rate and says so in the report.
- The same work per platform: a competitor counts instructions where sim counts cycles, so a kernel's work per event
  differs, as `irqbench`'s ticks did (`build.IRQBENCH_TICKS`). The report gives each kernel's instructions per event
  on each platform; sim's side follows in feature 5.
- Proportions drift as kernels get their real lengths: the mix's calls per kernel are set from measured windows.
- `list`'s empty entry and `ring-out`'s margin depend on each platform's interrupt latency; both are counted out of
  what the kernels print, and the report says what each platform took.

## Tests that decide "done"
The expected lines on both competitors, 5 of 5; the tools' tests of the benchmark list and of the rates
(`./x test-tools tools/bench`); `./x gate`.
