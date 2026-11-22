# Peripheral library migration (later)

## Pipeline
- Same role pipeline as Phase B: planning → review → implementation → review → report.
- Skill: `migrate-peripheral`.
- Planning uses the usual sources (see specs.md) plus the Renode C# model. Every difference
  between the RM and the C# model is listed explicitly.

## Renode as an extra oracle
- Language-neutral stimulus scripts (writes and reads, time steps, external inputs) run on
  both Renode and our simulator.
- Compared: registers, IRQ edges, DMA, bus bytes.
- Corpus:
  - transcribed Renode robot tests;
  - random register sequences derived from the SVD, run on Renode;
  - slices of firmware traces.
- Timing tolerance rules are fixed up front, because Renode uses quantum time and our
  simulator uses lazy time. Tolerance rules need human approval.

## Incremental port order
1. Register map.
2. Reset values.
3. Simple read/write effects.
4. Timing and IRQs.
5. DMA and cross-peripheral behavior.

## Conflicts and divergences
- The RM wins on conflicts.
- A deviation from Renode is allowed only through the divergence allowlist, with an RM
  citation. The allowlist is reviewed, and it needs human approval.
- Where Renode has stubs, we write requirements based on the RM. We do not copy the stubs.

## Licensing and other libraries
- Only permissively licensed sources, with attribution.
- The same approach applies to rp2040js, esp32sim and Styx.
- Expect a tail of 3–25% of the work to need a human.
